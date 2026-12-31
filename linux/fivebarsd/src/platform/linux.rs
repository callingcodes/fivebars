use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader};
use std::mem;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Duration;
use std::{fs, thread};

use super::{SystemEvent, parse};

/// logind's sleep signal, from whichever tool works here. `gdbus` subscribes like any client;
/// `busctl monitor` on the system bus usually requires root and stays as a fallback.
const SLEEP_MONITORS: [&[&str]; 2] = [
    &[
        "gdbus",
        "monitor",
        "--system",
        "--dest",
        "org.freedesktop.login1",
        "--object-path",
        "/org/freedesktop/login1",
    ],
    &[
        "busctl",
        "monitor",
        "--system",
        "--match",
        "type='signal',interface='org.freedesktop.login1.Manager',member='PrepareForSleep'",
    ],
];

/// The kernel announces an interface going down before it drops its routes, and says nothing more:
/// reading the routes at once would still find them.
const ROUTE_SETTLE_TIME: Duration = Duration::from_millis(250);

/// Reports system events from background threads. Returns whether a network path is there now.
/// Where a watcher cannot run (a container, no logind) the daemon goes on without its events.
pub fn watch(on_event: impl Fn(SystemEvent) + Clone + Send + 'static) -> bool {
    let on_sleep_event = on_event.clone();
    thread::spawn(move || watch_sleep(on_sleep_event));

    let (socket, routes) = subscribe_and_read_routes();
    let path_satisfied = is_satisfied(&routes);
    match socket {
        Ok(socket) => {
            thread::spawn(move || watch_routes(&socket, routes, on_event));
        }
        Err(error) => eprintln!("fivebarsd: network changes are not watched: {error}"),
    }
    path_satisfied
}

fn subscribe_and_read_routes() -> (io::Result<OwnedFd>, Option<BTreeSet<String>>) {
    let socket = open_route_socket();
    let routes = default_routes();
    (socket, routes)
}

fn watch_sleep(on_event: impl Fn(SystemEvent)) {
    for monitor in SLEEP_MONITORS {
        let _ = follow_sleep_monitor(monitor, &on_event);
    }
    eprintln!("fivebarsd: sleep and wake are not watched: busctl and gdbus cannot monitor logind");
}

fn follow_sleep_monitor(monitor: &[&str], on_event: impl Fn(SystemEvent)) -> io::Result<()> {
    let mut command = Command::new(monitor[0]);
    command.args(&monitor[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    // The monitor must not outlive the daemon, however it ends. SIGTERM would not do: the monitor
    // inherits it blocked.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let mut child = command.spawn()?;
    let output = child.stdout.take().expect("stdout is piped");
    let mut is_asleep = false;
    for line in BufReader::new(output).lines().map_while(Result::ok) {
        if let Some(will_sleep) = parse::prepare_for_sleep(&line) {
            is_asleep = will_sleep;
            on_event(if will_sleep { SystemEvent::WillSleep } else { SystemEvent::DidWake });
        }
    }
    if is_asleep {
        on_event(SystemEvent::DidWake);
    }
    child.wait().map(drop)
}

fn open_route_socket() -> io::Result<OwnedFd> {
    let fd =
        unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_ROUTE) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let socket = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut address: libc::sockaddr_nl = unsafe { mem::zeroed() };
    address.nl_family = libc::AF_NETLINK as libc::sa_family_t;
    address.nl_groups = (libc::RTMGRP_LINK | libc::RTMGRP_IPV4_ROUTE | libc::RTMGRP_IPV6_ROUTE) as u32;
    let bound = unsafe {
        libc::bind(
            socket.as_raw_fd(),
            (&raw const address).cast(),
            mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if bound < 0 { Err(io::Error::last_os_error()) } else { Ok(socket) }
}

fn watch_routes(socket: &OwnedFd, mut routes: Option<BTreeSet<String>>, on_event: impl Fn(SystemEvent)) {
    while wait_for_message(socket).is_ok() {
        thread::sleep(ROUTE_SETTLE_TIME);
        while receive(socket, libc::MSG_DONTWAIT).is_ok() {}
        let current = default_routes();
        if current != routes {
            on_event(SystemEvent::NetworkChanged { path_satisfied: is_satisfied(&current) });
            routes = current;
        }
    }
}

fn wait_for_message(socket: &OwnedFd) -> io::Result<()> {
    match receive(socket, 0) {
        // Messages were dropped, so there were some.
        Err(error) if error.raw_os_error() == Some(libc::ENOBUFS) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(()),
        outcome => outcome,
    }
}

fn receive(socket: &OwnedFd, flags: libc::c_int) -> io::Result<()> {
    let mut buffer = [0u8; 8192];
    let received = unsafe { libc::recv(socket.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len(), flags) };
    if received < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn default_routes() -> Option<BTreeSet<String>> {
    let ipv4 = fs::read_to_string("/proc/net/route");
    let ipv6 = fs::read_to_string("/proc/net/ipv6_route");
    if ipv4.is_err() && ipv6.is_err() {
        return None;
    }
    Some(parse::default_routes(&ipv4.unwrap_or_default(), &ipv6.unwrap_or_default()))
}

fn is_satisfied(routes: &Option<BTreeSet<String>>) -> bool {
    routes.as_ref().is_none_or(|routes| !routes.is_empty())
}

pub struct Notifier;

impl Notifier {
    pub fn post(&self, title: &str, body: &str) {
        let spawned = Command::new("notify-send")
            .args(["--app-name=Fivebars", title, body])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(mut child) => {
                thread::spawn(move || child.wait());
            }
            Err(error) => eprintln!("fivebarsd: notify-send: {error}"),
        }
    }
}
