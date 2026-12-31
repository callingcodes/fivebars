use std::collections::BTreeSet;

const RTF_UP: u32 = 0x1;
const RTF_REJECT: u32 = 0x200;

/// The default routes, one "interface gateway" per entry, of `/proc/net/route` and
/// `/proc/net/ipv6_route`. Other routes don't count: container bridges keep theirs while offline.
pub fn default_routes(ipv4: &str, ipv6: &str) -> BTreeSet<String> {
    let ipv4 = ipv4.lines().filter_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [interface, destination, gateway, flags, _, _, _, mask, ..] = fields[..] else { return None };
        default_route(interface, gateway, flags, destination, mask)
    });
    let ipv6 = ipv6.lines().filter_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [destination, prefix_len, _, _, gateway, _, _, _, flags, interface] = fields[..] else {
            return None;
        };
        default_route(interface, gateway, flags, destination, prefix_len)
    });
    ipv4.chain(ipv6).collect()
}

fn default_route(
    interface: &str,
    gateway: &str,
    flags: &str,
    destination: &str,
    mask: &str,
) -> Option<String> {
    let flags = u32::from_str_radix(flags, 16).ok()?;
    let is_usable = interface != "lo" && flags & RTF_UP != 0 && flags & RTF_REJECT == 0;
    let is_zero = |field: &str| field.bytes().all(|digit| digit == b'0');
    (is_usable && is_zero(destination) && is_zero(mask)).then(|| format!("{interface} {gateway}"))
}

/// Reads logind's `PrepareForSleep` signal in a line of `busctl monitor` or `gdbus monitor`: true
/// before sleep, false after wake, `None` for any other line.
pub fn prepare_for_sleep(line: &str) -> Option<bool> {
    let argument = match line.split_once(".PrepareForSleep (") {
        Some((_, arguments)) => arguments.strip_suffix(",)")?,
        // busctl prints the argument on its own line. Its match rule lets no other signal through.
        None => line.trim().strip_prefix("BOOLEAN ")?.strip_suffix(';')?,
    };
    argument.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const IPV4: &str = "\
Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT
wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0
docker0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0
wlan0\t0001A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0
";
    const IPV6: &str = "\
00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000001 00000258 00000001 00000000 00000003    wlan0
fe800000000000000000000000000000 40 00000000000000000000000000000000 00 00000000000000000000000000000000 00000400 00000001 00000000 00000001    wlan0
00000000000000000000000000000000 00 00000000000000000000000000000000 00 00000000000000000000000000000000 ffffffff 00000001 00000000 00200200       lo
";

    #[test]
    fn default_routes_are_found_in_both_families() {
        let expected = ["wlan0 0101A8C0", "wlan0 fe800000000000000000000000000001"].map(String::from);
        assert_eq!(default_routes(IPV4, IPV6), BTreeSet::from(expected));
    }

    #[test]
    fn local_routes_are_no_way_out() {
        let offline: String =
            IPV4.lines().filter(|line| !line.contains("0101A8C0")).map(|line| format!("{line}\n")).collect();
        assert!(offline.contains("docker0"));
        assert_eq!(default_routes(&offline, ""), BTreeSet::new());
    }

    #[test]
    fn unreachable_default_routes_do_not_count() {
        assert_eq!(default_routes(&IPV4.replace("0003", "0203"), ""), BTreeSet::new());
        assert_eq!(default_routes(&IPV4.replace("0003", "0002"), ""), BTreeSet::new());
    }

    #[test]
    fn sleep_signals_are_read_from_gdbus() {
        let line = |arguments| format!("/org/freedesktop/login1: org.freedesktop.login1.Manager.{arguments}");
        assert_eq!(prepare_for_sleep(&line("PrepareForSleep (true,)")), Some(true));
        assert_eq!(prepare_for_sleep(&line("PrepareForSleep (false,)")), Some(false));
        assert_eq!(prepare_for_sleep(&line("PrepareForShutdown (true,)")), None);
        assert_eq!(prepare_for_sleep("The name org.freedesktop.login1 is owned by :1.4"), None);
    }

    #[test]
    fn sleep_signals_are_read_from_busctl() {
        let message = "\
‣ Type=signal  Endian=l  Flags=1  Version=1 Cookie=1337
  Sender=:1.4  Path=/org/freedesktop/login1  Interface=org.freedesktop.login1.Manager  Member=PrepareForSleep
  MESSAGE \"b\" {
          BOOLEAN true;
  };
";
        let read = |message: &str| message.lines().filter_map(prepare_for_sleep).collect::<Vec<_>>();
        assert_eq!(read(message), [true]);
        assert_eq!(read(&message.replace("true", "false")), [false]);
    }
}
