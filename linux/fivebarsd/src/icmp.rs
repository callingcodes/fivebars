use std::ffi::{CStr, CString};
use std::fmt;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, UdpSocket};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::ptr;

use crate::core::Seconds;
use crate::core::down_reason::PingError;

const MAGIC: [u8; 8] = *b"FIVEBARS";
const HEADER_LEN: usize = 8;
const PACKET_LEN: usize = HEADER_LEN + MAGIC.len() + 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    V4,
    V6,
}

/// How the kernel hands echo replies to an ICMP datagram socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IcmpReplyMode {
    /// Every ICMP socket on the machine sees every echo reply, IPv4 ones with their IP header: only
    /// those sent with our identifier are ours.
    Darwin { expected_identifier: u16 },
    /// The kernel replaces the identifier with the socket's own and only delivers the replies to it.
    Linux,
}

impl IcmpReplyMode {
    pub fn native(identifier: u16) -> Self {
        if cfg!(target_os = "linux") {
            IcmpReplyMode::Linux
        } else {
            IcmpReplyMode::Darwin { expected_identifier: identifier }
        }
    }
}

pub fn echo_request(id: u64, identifier: u16, family: Family) -> [u8; PACKET_LEN] {
    let mut packet = [0; PACKET_LEN];
    packet[0] = match family {
        Family::V4 => 8,
        Family::V6 => 128,
    };
    packet[4..6].copy_from_slice(&identifier.to_be_bytes());
    packet[6..8].copy_from_slice(&(id as u16).to_be_bytes());
    packet[8..16].copy_from_slice(&MAGIC);
    packet[16..].copy_from_slice(&id.to_be_bytes());
    // The kernel fills in the ICMPv6 checksum. ICMPv4 is ours to compute.
    if family == Family::V4 {
        let sum = checksum(&packet);
        packet[2..4].copy_from_slice(&sum.to_be_bytes());
    }
    packet
}

pub fn checksum(bytes: &[u8]) -> u16 {
    let mut sum: u32 = bytes
        .chunks(2)
        .map(|pair| u32::from(u16::from_be_bytes([pair[0], pair.get(1).copied().unwrap_or(0)])))
        .sum();
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// Returns the ping id carried by one of our echo replies, or `None` for anything else.
pub fn parse_reply(packet: &[u8], family: Family, mode: IcmpReplyMode) -> Option<u64> {
    let ip_header_len = match (family, packet.first()?) {
        (Family::V4, first) if first >> 4 == 4 => usize::from(first & 0x0f) * 4,
        _ => 0,
    };
    let (header, payload) = packet.get(ip_header_len..)?.split_at_checked(HEADER_LEN)?;
    let echo_reply = match family {
        Family::V4 => [0, 0],
        Family::V6 => [129, 0],
    };
    if header[..2] != echo_reply {
        return None;
    }
    if let IcmpReplyMode::Darwin { expected_identifier } = mode
        && header[4..6] != expected_identifier.to_be_bytes()
    {
        return None;
    }
    let id = u64::from_be_bytes(*payload.strip_prefix(&MAGIC)?.first_chunk()?);
    (header[6..8] == (id as u16).to_be_bytes()).then_some(id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedAddress(SocketAddr);

impl ResolvedAddress {
    pub fn family(&self) -> Family {
        if self.0.is_ipv4() { Family::V4 } else { Family::V6 }
    }

    /// # Safety
    /// `info.ai_addr` must point to a socket address of the family `info.ai_family`.
    unsafe fn from_addrinfo(info: &libc::addrinfo) -> Option<Self> {
        match info.ai_family {
            libc::AF_INET => {
                let addr = unsafe { &*info.ai_addr.cast::<libc::sockaddr_in>() };
                let ip = Ipv4Addr::from_bits(u32::from_be(addr.sin_addr.s_addr));
                Some(SocketAddrV4::new(ip, 0).into())
            }
            libc::AF_INET6 => {
                let addr = unsafe { &*info.ai_addr.cast::<libc::sockaddr_in6>() };
                let ip = Ipv6Addr::from(addr.sin6_addr.s6_addr);
                Some(SocketAddrV6::new(ip, 0, 0, addr.sin6_scope_id).into())
            }
            _ => None,
        }
        .map(ResolvedAddress)
    }
}

impl From<std::net::IpAddr> for ResolvedAddress {
    fn from(ip: std::net::IpAddr) -> Self {
        ResolvedAddress(SocketAddr::new(ip, 0))
    }
}

impl fmt::Display for ResolvedAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            SocketAddr::V6(addr) if addr.scope_id() != 0 => match scope_name(addr.scope_id()) {
                Some(name) => write!(f, "{}%{name}", addr.ip()),
                None => write!(f, "{}%{}", addr.ip(), addr.scope_id()),
            },
            addr => write!(f, "{}", addr.ip()),
        }
    }
}

fn scope_name(scope_id: u32) -> Option<String> {
    let mut buffer = [0 as libc::c_char; libc::IF_NAMESIZE];
    let name = unsafe { libc::if_indextoname(scope_id, buffer.as_mut_ptr()) };
    if name.is_null() {
        return None;
    }
    let text = unsafe { CStr::from_ptr(name) };
    Some(text.to_string_lossy().into_owned())
}

/// Resolves every IPv4 and IPv6 address of `host`, in the resolver's preferred order, without
/// duplicates. Blocks for as long as the resolver does.
pub fn resolve_host(host: &str) -> Result<Vec<ResolvedAddress>, PingError> {
    let name = CString::new(host).map_err(|_| PingError::Resolution("invalid host name".into()))?;
    let mut hints: libc::addrinfo = unsafe { std::mem::zeroed() };
    hints.ai_family = libc::AF_UNSPEC;
    hints.ai_socktype = libc::SOCK_DGRAM;
    let mut list = ptr::null_mut();
    let status = unsafe { libc::getaddrinfo(name.as_ptr(), ptr::null(), &hints, &mut list) };
    if status != 0 {
        let detail = unsafe { CStr::from_ptr(libc::gai_strerror(status)) };
        return Err(PingError::Resolution(detail.to_string_lossy().into_owned()));
    }

    let mut addresses = Vec::new();
    let mut cursor = list;
    while let Some(info) = unsafe { cursor.as_ref() } {
        if let Some(address) = unsafe { ResolvedAddress::from_addrinfo(info) }
            && !addresses.contains(&address)
        {
            addresses.push(address);
        }
        cursor = info.ai_next;
    }
    unsafe { libc::freeaddrinfo(list) };
    if addresses.is_empty() {
        return Err(PingError::Resolution("no IPv4 or IPv6 address".into()));
    }
    Ok(addresses)
}

struct IcmpSocket(UdpSocket);

impl IcmpSocket {
    fn as_raw_fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }

    fn send_to(&self, packet: &[u8], to: SocketAddr) -> io::Result<usize> {
        self.0.send_to(packet, to)
    }

    fn recv(&self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.recv(buffer)
    }
}

/// The non-blocking ICMP sockets of the host being pinged, at most one per address family.
pub struct IcmpSockets {
    identifier: u16,
    sockets: Vec<(Family, IcmpSocket)>,
}

impl IcmpSockets {
    pub fn new(identifier: u16) -> Self {
        IcmpSockets { identifier, sockets: Vec::new() }
    }

    /// Replaces the open sockets with one per family of `resolved`. Returns the addresses whose
    /// family has a socket, never none.
    pub fn open(&mut self, resolved: Vec<ResolvedAddress>) -> Result<Vec<ResolvedAddress>, PingError> {
        self.close();
        let mut last_error = "no usable address".to_owned();
        for family in [Family::V4, Family::V6] {
            if !resolved.iter().any(|address| address.family() == family) {
                continue;
            }
            match open_socket(family) {
                Ok(socket) => self.sockets.push((family, socket)),
                Err(error) => last_error = error.to_string(),
            }
        }
        let mut usable = resolved;
        usable.retain(|address| self.socket(address.family()).is_some());
        if usable.is_empty() { Err(PingError::Socket(last_error)) } else { Ok(usable) }
    }

    pub fn close(&mut self) {
        self.sockets.clear();
    }

    pub fn fds(&self) -> impl Iterator<Item = RawFd> {
        self.sockets.iter().map(|(_, socket)| socket.as_raw_fd())
    }

    /// Returns false when the ping could not leave (no route, address family unusable...).
    pub fn send(&self, id: u64, to: &ResolvedAddress) -> bool {
        let packet = echo_request(id, self.identifier, to.family());
        self.socket(to.family())
            .is_some_and(|socket| socket.send_to(&packet, to.0).is_ok_and(|sent| sent == packet.len()))
    }

    /// Reads every waiting reply to our pings, with the time `clock` gave when it was read.
    pub fn drain_replies(&self, clock: impl Fn() -> Seconds) -> Vec<(u64, Seconds)> {
        let mode = IcmpReplyMode::native(self.identifier);
        let mut buffer = [0; 2048];
        let mut replies = Vec::new();
        for (family, socket) in &self.sockets {
            while let Ok(len) = socket.recv(&mut buffer) {
                let at = clock();
                replies.extend(parse_reply(&buffer[..len], *family, mode).map(|id| (id, at)));
            }
        }
        replies
    }

    fn socket(&self, family: Family) -> Option<&IcmpSocket> {
        self.sockets.iter().find(|(open, _)| *open == family).map(|(_, socket)| socket)
    }
}

fn open_socket(family: Family) -> io::Result<IcmpSocket> {
    let (domain, protocol) = match family {
        Family::V4 => (libc::AF_INET, libc::IPPROTO_ICMP),
        Family::V6 => (libc::AF_INET6, libc::IPPROTO_ICMPV6),
    };
    let fd = unsafe { libc::socket(domain, libc::SOCK_DGRAM, protocol) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let socket = UdpSocket::from(fd);
    socket.set_nonblocking(true)?;
    Ok(IcmpSocket(socket))
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTIFIER: u16 = 0xbeef;
    const DARWIN: IcmpReplyMode = IcmpReplyMode::Darwin { expected_identifier: IDENTIFIER };
    const ID: u64 = 0x0123_4567_89ab_cdef;

    fn reply(id: u64, identifier: u16, family: Family) -> Vec<u8> {
        let mut packet = echo_request(id, identifier, family).to_vec();
        packet[0] = if family == Family::V4 { 0 } else { 129 };
        packet
    }

    fn with_ip_header(packet: &[u8], header_len: usize) -> Vec<u8> {
        let mut datagram = vec![0; header_len];
        datagram[0] = 0x40 | (header_len / 4) as u8;
        datagram.extend(packet);
        datagram
    }

    #[test]
    fn requests_carry_the_identifier_sequence_magic_and_id() {
        let packet = echo_request(ID, IDENTIFIER, Family::V6);
        assert_eq!(packet[..8], [128, 0, 0, 0, 0xbe, 0xef, 0xcd, 0xef]);
        assert_eq!(&packet[8..16], b"FIVEBARS");
        assert_eq!(packet[16..], [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]);
    }

    #[test]
    fn ipv4_requests_are_checksummed() {
        let packet = echo_request(ID, IDENTIFIER, Family::V4);
        assert_eq!(packet[..2], [8, 0]);
        assert_ne!(packet[2..4], [0, 0]);
        // A receiver sums the whole packet, checksum included, and expects 0.
        assert_eq!(checksum(&packet), 0);
    }

    #[test]
    fn checksum_matches_rfc_1071() {
        assert_eq!(checksum(&[0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7]), !0xddf2);
        assert_eq!(checksum(&[0xff]), !0xff00);
        assert_eq!(checksum(&[]), 0xffff);
    }

    #[test]
    fn replies_are_recognised_in_both_modes_and_families() {
        for mode in [DARWIN, IcmpReplyMode::Linux] {
            for family in [Family::V4, Family::V6] {
                assert_eq!(
                    parse_reply(&reply(ID, IDENTIFIER, family), family, mode),
                    Some(ID),
                    "{mode:?} {family:?}"
                );
            }
        }
    }

    #[test]
    fn darwin_ipv4_replies_come_with_their_ip_header() {
        let packet = reply(ID, IDENTIFIER, Family::V4);
        assert_eq!(parse_reply(&with_ip_header(&packet, 20), Family::V4, DARWIN), Some(ID));
        assert_eq!(parse_reply(&with_ip_header(&packet, 60), Family::V4, DARWIN), Some(ID));
    }

    #[test]
    fn only_linux_accepts_an_identifier_the_kernel_replaced() {
        for family in [Family::V4, Family::V6] {
            let packet = reply(ID, 0x1234, family);
            assert_eq!(parse_reply(&packet, family, DARWIN), None);
            assert_eq!(parse_reply(&packet, family, IcmpReplyMode::Linux), Some(ID));
        }
    }

    #[test]
    fn foreign_packets_are_ignored_in_both_modes() {
        let ours = reply(ID, IDENTIFIER, Family::V4);
        let changed = |index: usize| {
            let mut packet = ours.clone();
            packet[index] ^= 0x01;
            packet
        };
        for mode in [DARWIN, IcmpReplyMode::Linux] {
            let parse = |packet: &[u8]| parse_reply(packet, Family::V4, mode);
            assert_eq!(parse(&ours), Some(ID));
            assert_eq!(parse(&echo_request(ID, IDENTIFIER, Family::V4)), None, "our own request");
            assert_eq!(parse(&changed(1)), None, "code");
            assert_eq!(parse(&changed(7)), None, "sequence");
            assert_eq!(parse(&changed(8)), None, "magic");
            assert_eq!(parse(&changed(23)), None, "id that does not match the sequence");
            assert_eq!(parse_reply(&ours, Family::V6, mode), None, "ICMPv4 type on an IPv6 socket");
        }
    }

    #[test]
    fn truncated_packets_are_ignored() {
        let packet = reply(ID, IDENTIFIER, Family::V4);
        let datagram = with_ip_header(&packet, 20);
        for mode in [DARWIN, IcmpReplyMode::Linux] {
            for len in 0..packet.len() {
                assert_eq!(parse_reply(&packet[..len], Family::V4, mode), None, "{len} bytes");
            }
            for len in 0..datagram.len() {
                assert_eq!(parse_reply(&datagram[..len], Family::V4, mode), None, "{len} bytes");
            }
        }
    }

    #[test]
    fn numeric_hosts_resolve_to_themselves() {
        let v4 = resolve_host("127.0.0.1").unwrap();
        assert_eq!(v4, [ResolvedAddress::from(std::net::IpAddr::from(Ipv4Addr::LOCALHOST))]);
        assert_eq!(v4[0].to_string(), "127.0.0.1");
        let v6 = resolve_host("::1").unwrap();
        assert_eq!((v6[0].family(), v6[0].to_string()), (Family::V6, "::1".to_owned()));
    }

    #[test]
    fn unusable_names_are_resolution_errors() {
        // Neither reaches a DNS server: labels end at 63 characters.
        for host in ["with\0nul", &"a".repeat(300)] {
            assert!(matches!(resolve_host(host), Err(PingError::Resolution(_))), "{host:?}");
        }
    }
}
