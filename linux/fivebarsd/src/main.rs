use std::io::{self, BufRead, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};
use std::{env, ptr, thread};

use fivebarsd::cli::{self, Format, Invocation, Options, StatsLocation};
use fivebarsd::config::Hostname;
use fivebarsd::core::Seconds;
use fivebarsd::core::down_reason::PingError;
use fivebarsd::core::stats::StatCounter;
use fivebarsd::engine::{Engine, Io, Now, VERSION};
use fivebarsd::icmp::{IcmpSockets, ResolvedAddress, resolve_host};
use fivebarsd::platform::{self, Notifier, SystemEvent};
use fivebarsd::protocol::{Command, Snapshot, WaybarOutput};
use fivebarsd::stats_store::{self, StatsStore};

fn main() -> ExitCode {
    match cli::parse(env::args_os().skip(1)) {
        Ok(Invocation::Run(options)) => match run(options) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("fivebarsd: {error}");
                ExitCode::FAILURE
            }
        },
        Ok(Invocation::PrintVersion) => {
            println!("fivebarsd {VERSION}");
            ExitCode::SUCCESS
        }
        Ok(Invocation::PrintHelp) => {
            print!("{}", cli::USAGE);
            ExitCode::SUCCESS
        }
        Err(mistake) => {
            eprintln!("fivebarsd: {mistake}\nTry fivebarsd --help.");
            ExitCode::from(2)
        }
    }
}

enum LoopEvent {
    Resolved { attempt: u64, outcome: Result<Vec<ResolvedAddress>, PingError> },
    Command(Command),
    System(SystemEvent),
    Quit,
}

fn run(options: Options) -> io::Result<()> {
    let (mut wake_reader, wake_writer) = UnixStream::pair()?;
    wake_reader.set_nonblocking(true)?;
    wake_writer.set_nonblocking(true)?;
    let (events, inbox) = mpsc::channel();
    let events = EventSender { events, wake: Arc::new(wake_writer) };

    // First, so that every other thread inherits the blocked signals.
    quit_on_signals(events.clone())?;
    read_commands(events.clone(), options.format);
    let mut output = Output::start(events.clone());
    let system_events = events.clone();
    let path_satisfied = platform::watch(move |event| system_events.send(LoopEvent::System(event)));

    let clock = Clock::start();
    let identifier = random() as u16;
    let mut io = SystemIo {
        sockets: IcmpSockets::new(identifier),
        store: open_store(options.stats),
        last_store_error: None,
        events,
    };
    let first_ping_id = u64::from(random() as u32);
    let mut engine = Engine::start(options.config, path_satisfied, first_ping_id, clock.now(), &mut io);

    'running: loop {
        output.offer(render(&engine.snapshot(clock.now()), options.format)?);

        let timeout = engine.next_deadline().map(|deadline| deadline - clock.now().mono);
        wait_readable(io.sockets.fds().chain([wake_reader.as_raw_fd()]), timeout)?;

        for (id, at) in io.sockets.drain_replies(|| clock.now().mono) {
            engine.replied(id, at, &mut io);
        }
        while wake_reader.read(&mut [0; 64]).is_ok_and(|len| len > 0) {}
        for event in inbox.try_iter() {
            let now = clock.now();
            match event {
                LoopEvent::Resolved { attempt, outcome } => engine.resolved(attempt, outcome, now, &mut io),
                LoopEvent::System(event) => engine.system_event(event, now, &mut io),
                LoopEvent::Command(Command::SetConfig(change)) => engine.set_config(change, now, &mut io),
                LoopEvent::Command(Command::ResetSession) => engine.reset_session(),
                LoopEvent::Command(Command::ResetAllTime) => engine.reset_all_time(&mut io),
                LoopEvent::Command(Command::Quit) | LoopEvent::Quit => break 'running,
            }
        }
        engine.advance(clock.now(), &mut io);
    }

    engine.save_stats(&mut io);
    output.offer(render(&engine.snapshot(clock.now()), options.format)?);
    output.finish();
    Ok(())
}

fn render(snapshot: &Snapshot, format: Format) -> io::Result<String> {
    Ok(match format {
        Format::Ndjson => serde_json::to_string(snapshot)?,
        Format::Waybar => serde_json::to_string(&WaybarOutput::from(snapshot))?,
    })
}

fn wait_readable(fds: impl Iterator<Item = RawFd>, timeout: Option<Seconds>) -> io::Result<()> {
    let mut fds: Vec<_> = fds.map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
    let timeout_ms = timeout
        .map_or(-1, |secs| (secs.max(0.0) * 1000.0).ceil().min(f64::from(libc::c_int::MAX)) as libc::c_int);
    if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) } < 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(())
}

struct Clock(Instant);

impl Clock {
    fn start() -> Self {
        Clock(Instant::now())
    }

    fn now(&self) -> Now {
        let wall = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        Now { mono: self.0.elapsed().as_secs_f64(), wall: wall.as_secs_f64() }
    }
}

fn random() -> u64 {
    let mut bytes = [0u8; 8];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut urandom| urandom.read_exact(&mut bytes))
        .expect("reading /dev/urandom");
    u64::from_ne_bytes(bytes)
}

#[derive(Clone)]
struct EventSender {
    events: Sender<LoopEvent>,
    wake: Arc<UnixStream>,
}

impl EventSender {
    fn send(&self, event: LoopEvent) {
        if self.events.send(event).is_ok()
            && let Err(error) = (&*self.wake).write(&[0])
            && !matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted)
        {
            eprintln!("fivebarsd: wake pipe: {error}");
        }
    }
}

/// Blocks SIGTERM and SIGINT for the whole process and waits for them on a thread, where sending an
/// event is safe. In a signal handler it is not.
fn quit_on_signals(events: EventSender) -> io::Result<()> {
    let signals = unsafe {
        let mut signals = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        libc::sigaddset(&mut signals, libc::SIGTERM);
        libc::sigaddset(&mut signals, libc::SIGINT);
        signals
    };
    let status = unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, &signals, ptr::null_mut()) };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status));
    }
    thread::spawn(move || {
        let mut received = 0;
        unsafe { libc::sigwait(&signals, &mut received) };
        events.send(LoopEvent::Quit);
    });
    Ok(())
}

/// Reads one command per line. In the ndjson format the end of stdin means the UI is gone. Waybar
/// never writes to its modules and may start them on /dev/null, so there it means nothing.
fn read_commands(events: EventSender, format: Format) {
    thread::spawn(move || {
        for line in io::stdin().lock().split(b'\n').map_while(Result::ok) {
            if line.trim_ascii().is_empty() {
                continue;
            }
            match serde_json::from_slice(&line) {
                Ok(command) => events.send(LoopEvent::Command(command)),
                Err(error) => eprintln!("fivebarsd: ignored command: {error}"),
            }
        }
        if format == Format::Ndjson {
            events.send(LoopEvent::Quit);
        }
    });
}

struct OutputState {
    pending: Option<String>,
    closed: bool,
}

struct Output {
    shared: Arc<(Mutex<OutputState>, Condvar)>,
    finished: Receiver<()>,
    last_line: String,
}

impl Output {
    fn start(events: EventSender) -> Self {
        let shared = Arc::new((Mutex::new(OutputState { pending: None, closed: false }), Condvar::new()));
        let writer = Arc::clone(&shared);
        let (finish, finished) = mpsc::channel();
        thread::spawn(move || {
            let (lock, ready) = &*writer;
            loop {
                let line = {
                    let mut state = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    while state.pending.is_none() && !state.closed {
                        state = ready.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
                    }
                    match state.pending.take() {
                        Some(line) => line,
                        None => break,
                    }
                };
                let mut stdout = io::stdout().lock();
                if writeln!(stdout, "{line}").and_then(|()| stdout.flush()).is_err() {
                    events.send(LoopEvent::Quit);
                    break;
                }
            }
            let _ = finish.send(());
        });
        Output { shared, finished, last_line: String::new() }
    }

    fn offer(&mut self, line: String) {
        if line == self.last_line {
            return;
        }
        self.last_line = line.clone();
        let (lock, ready) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.pending = Some(line);
        ready.notify_one();
    }

    fn finish(self) {
        let (lock, ready) = &*self.shared;
        {
            let mut state = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            state.closed = true;
            ready.notify_one();
        }
        let _ = self.finished.recv_timeout(Duration::from_millis(500));
    }
}

fn open_store(location: StatsLocation) -> Option<StatsStore> {
    let path = match location {
        StatsLocation::Nowhere => return None,
        StatsLocation::At(path) => Some(path),
        StatsLocation::Default => {
            let folder = |name| env::var_os(name).map(PathBuf::from);
            stats_store::default_path(folder("XDG_STATE_HOME"), folder("HOME"))
        }
    };
    if path.is_none() {
        eprintln!("fivebarsd: statistics are not saved: HOME is not set");
    }
    path.map(StatsStore::new)
}

struct SystemIo {
    sockets: IcmpSockets,
    store: Option<StatsStore>,
    last_store_error: Option<String>,
    events: EventSender,
}

impl Io for SystemIo {
    fn resolve(&mut self, attempt: u64, host: &Hostname) {
        let events = self.events.clone();
        let host = host.clone();
        thread::spawn(move || {
            let outcome = resolve_host(host.as_str());
            events.send(LoopEvent::Resolved { attempt, outcome });
        });
    }

    fn open(&mut self, addresses: Vec<ResolvedAddress>) -> Result<Vec<ResolvedAddress>, PingError> {
        self.sockets.open(addresses)
    }

    fn send(&mut self, id: u64, to: &ResolvedAddress) -> bool {
        self.sockets.send(id, to)
    }

    fn close(&mut self) {
        self.sockets.close();
    }

    fn load_stats(&mut self, host: &Hostname) -> StatCounter {
        self.store.as_ref().map(|store| store.counter(host.as_str())).unwrap_or_default()
    }

    fn merge_stats(&mut self, host: &Hostname, delta: &StatCounter) -> Option<StatCounter> {
        let result = self.store.as_ref()?.merge(host.as_str(), delta);
        match result {
            Ok(merged) => {
                self.last_store_error = None;
                Some(merged)
            }
            Err(error) => {
                self.report_store_error(error);
                None
            }
        }
    }

    fn clear_stats(&mut self, host: &Hostname) {
        let Some(result) = self.store.as_ref().map(|store| store.clear(host.as_str())) else { return };
        match result {
            Ok(()) => self.last_store_error = None,
            Err(error) => self.report_store_error(error),
        }
    }

    fn notify(&mut self, title: &str, body: &str) {
        Notifier.post(title, body);
    }
}

impl SystemIo {
    fn report_store_error(&mut self, error: io::Error) {
        let Some(store) = self.store.as_ref() else { return };
        let message = error.to_string();
        if self.last_store_error.as_deref() != Some(message.as_str()) {
            eprintln!("fivebarsd: {} is not saved: {message}", store.path().display());
        }
        self.last_store_error = Some(message);
    }
}
