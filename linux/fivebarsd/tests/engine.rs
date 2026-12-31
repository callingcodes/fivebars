use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};

use fivebarsd::config::{Config, Hostname};
use fivebarsd::core::chart::QualityTone;
use fivebarsd::core::down_reason::PingError;
use fivebarsd::core::interval::PingInterval;
use fivebarsd::core::stats::StatCounter;
use fivebarsd::core::title::LossMode;
use fivebarsd::core::watchdog::WatchdogStatus::{Down, Starting, Up};
use fivebarsd::engine::{Engine, Io, Now, VERSION};
use fivebarsd::icmp::ResolvedAddress;
use fivebarsd::platform::SystemEvent;
use fivebarsd::protocol::{Command, SetConfig, Snapshot};

const RTT: f64 = 0.02;

#[derive(Clone, Copy, PartialEq)]
enum Network {
    Answers,
    Silent,
    NoDns,
    HangingDns,
}

struct FakeIo {
    lookups: Vec<(u64, String)>,
    is_open: bool,
    sent: Vec<(u64, String)>,
    saved: HashMap<String, StatCounter>,
    saves: usize,
    notifications: Vec<String>,
}

impl Io for FakeIo {
    fn resolve(&mut self, attempt: u64, host: &Hostname) {
        self.lookups.push((attempt, host.to_string()));
    }

    fn open(&mut self, addresses: Vec<ResolvedAddress>) -> Result<Vec<ResolvedAddress>, PingError> {
        self.is_open = true;
        Ok(addresses)
    }

    fn send(&mut self, id: u64, to: &ResolvedAddress) -> bool {
        assert!(self.is_open, "a ping needs an open socket");
        self.sent.push((id, to.to_string()));
        true
    }

    fn close(&mut self) {
        self.is_open = false;
    }

    fn load_stats(&mut self, host: &Hostname) -> StatCounter {
        self.saved.get(host.as_str()).cloned().unwrap_or_default()
    }

    fn merge_stats(&mut self, host: &Hostname, delta: &StatCounter) -> Option<StatCounter> {
        self.saves += 1;
        let entry = self.saved.entry(host.to_string()).or_default();
        entry.merge(delta);
        Some(entry.clone())
    }

    fn clear_stats(&mut self, host: &Hostname) {
        self.saves += 1;
        self.saved.remove(host.as_str());
    }

    fn notify(&mut self, title: &str, _body: &str) {
        self.notifications.push(title.to_owned());
    }
}

struct Bench {
    engine: Engine,
    io: FakeIo,
    network: Network,
    clock: f64,
}

impl Bench {
    fn start(config: Config, network: Network) -> Self {
        Self::start_with_stats(config, network, HashMap::new())
    }

    fn start_with_stats(config: Config, network: Network, saved: HashMap<String, StatCounter>) -> Self {
        let mut io = FakeIo {
            lookups: Vec::new(),
            is_open: false,
            sent: Vec::new(),
            saved,
            saves: 0,
            notifications: Vec::new(),
        };
        let engine = Engine::start(config, true, 100, moment(0.0), &mut io);
        Bench { engine, io, network, clock: 0.0 }
    }

    fn run(&mut self, until: f64) {
        loop {
            self.play_network();
            let next = self.engine.next_deadline().unwrap_or(f64::INFINITY);
            if next > until {
                break;
            }
            self.clock = next;
            self.engine.advance(moment(self.clock), &mut self.io);
        }
        self.clock = until;
        self.engine.advance(moment(self.clock), &mut self.io);
    }

    fn play_network(&mut self) {
        while self.network != Network::HangingDns && !self.io.lookups.is_empty() {
            let (attempt, _) = self.io.lookups.remove(0);
            let outcome = match self.network {
                Network::NoDns => Err(PingError::Resolution("no such host".into())),
                _ => Ok(vec![address(1)]),
            };
            self.engine.resolved(attempt, outcome, moment(self.clock), &mut self.io);
        }
        for (id, _) in std::mem::take(&mut self.io.sent) {
            if self.network == Network::Answers {
                self.engine.replied(id, self.clock + RTT, &mut self.io);
            }
        }
    }

    fn command(&mut self, json: &str) {
        let Ok(Command::SetConfig(change)) = serde_json::from_str(json) else { panic!("{json}") };
        self.set_config(change);
    }

    fn set_config(&mut self, change: SetConfig) {
        self.engine.set_config(change, moment(self.clock), &mut self.io);
        self.engine.advance(moment(self.clock), &mut self.io);
    }

    fn system_event(&mut self, event: SystemEvent) {
        self.engine.system_event(event, moment(self.clock), &mut self.io);
        self.engine.advance(moment(self.clock), &mut self.io);
    }

    fn snapshot(&self) -> Snapshot {
        self.engine.snapshot(moment(self.clock))
    }
}

fn moment(mono: f64) -> Now {
    Now { mono, wall: 1_800_000_000.0 + mono }
}

fn address(last: u8) -> ResolvedAddress {
    IpAddr::from(Ipv4Addr::new(192, 0, 2, last)).into()
}

fn with_alerts() -> Config {
    Config { notifications: true, ..Config::default() }
}

#[test]
fn it_starts_connecting_and_settles_on_five_bars() {
    let mut bench = Bench::start(Config::default(), Network::HangingDns);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.status, snapshot.bars, snapshot.score), (Starting, 0, None));
    assert_eq!((snapshot.quality_title, snapshot.quality_tone), ("Connecting…", QualityTone::Neutral));
    assert_eq!((snapshot.title.as_str(), snapshot.loss_is_known), ("…", false));
    assert_eq!(snapshot.tooltip, "Latest Ping Time: –\nRecent Packet Loss: –");
    assert_eq!((snapshot.version, snapshot.version.contains(char::is_whitespace)), (VERSION, false));

    bench.network = Network::Answers;
    bench.run(3.0);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.status, snapshot.bars, snapshot.score), (Up, 5, Some(1.0)));
    assert_eq!((snapshot.quality_title, snapshot.quality_tone), ("Excellent", QualityTone::Good));
    assert_eq!((snapshot.title.as_str(), snapshot.loss_digits), ("20ms", None));
    assert_eq!(snapshot.tooltip, "Latest Ping Time: 20ms\nRecent Packet Loss: 0%");
    assert_eq!(snapshot.resolved_address.as_deref(), Some("192.0.2.1"));
    assert_eq!((snapshot.session.sent, snapshot.session.replied), (4, 4));
}

#[test]
fn the_first_reply_does_not_flash_a_bad_quality() {
    let mut bench = Bench::start(Config::default(), Network::Answers);
    bench.run(0.5);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.status, snapshot.title.as_str()), (Up, "20ms"));
    assert_eq!((snapshot.quality_title, snapshot.quality_tone), ("Connecting…", QualityTone::Neutral));
}

#[test]
fn silence_is_an_outage_announced_once_until_the_recovery() {
    let mut bench = Bench::start(with_alerts(), Network::Answers);
    bench.run(10.0);
    bench.network = Network::Silent;
    bench.run(60.0);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.status, snapshot.title.as_str()), (Down, "Failed"));
    assert_eq!((snapshot.quality_title, snapshot.quality_tone), ("Connection down", QualityTone::Bad));
    assert_eq!(snapshot.down_reason, Some("no_replies"));
    assert_eq!(snapshot.down_reason_text.as_deref(), Some("No replies for 8 s"));
    assert_eq!(snapshot.tooltip, "No replies for 8 s");
    assert_eq!(bench.io.notifications, ["Fivebars — Connection down"]);

    bench.network = Network::Answers;
    bench.run(80.0);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.status, snapshot.down_reason, snapshot.down_reason_text), (Up, None, None));
    assert_eq!(bench.io.notifications.len(), 2);
    assert_eq!(bench.io.notifications[1], "Fivebars — Connection restored");
}

#[test]
fn an_unknown_host_is_down_after_the_grace_period() {
    let mut bench = Bench::start(Config::default(), Network::NoDns);
    bench.run(5.0);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.status, snapshot.down_reason), (Starting, None));
    assert_eq!(snapshot.last_error.as_deref(), Some("Could not resolve host: no such host"));

    bench.run(15.0);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.status, snapshot.down_reason), (Down, Some("host_not_found")));
    assert_eq!(snapshot.tooltip, "Can’t find host “1.1.1.1”\nCould not resolve host: no such host");
}

#[test]
fn a_hanging_lookup_is_dropped_and_its_late_answer_ignored() {
    let mut bench = Bench::start(Config::default(), Network::HangingDns);
    bench.run(10.5);
    assert_eq!(bench.snapshot().last_error.as_deref(), Some("Could not resolve host: lookup timed out"));
    let (stale, _) = bench.io.lookups[0];
    bench.engine.resolved(stale, Ok(vec![address(9)]), moment(10.5), &mut bench.io);
    assert_eq!(bench.snapshot().resolved_address, None);
    assert!(bench.io.sent.is_empty());
}

#[test]
fn losing_the_network_path_explains_the_outage() {
    let mut bench = Bench::start(Config::default(), Network::Answers);
    bench.run(10.0);
    bench.network = Network::Silent;
    bench.system_event(SystemEvent::NetworkChanged { path_satisfied: false });
    bench.run(30.0);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.status, snapshot.down_reason), (Down, Some("no_network")));
    assert_eq!(snapshot.down_reason_text.as_deref(), Some("No network connection"));
}

#[test]
fn a_burst_of_network_changes_restarts_the_pinger_once() {
    let mut bench = Bench::start(Config::default(), Network::HangingDns);
    let (attempt, _) = bench.io.lookups.remove(0);
    bench.engine.resolved(attempt, Ok(vec![address(1)]), moment(0.0), &mut bench.io);
    bench.run(5.0);
    for _ in 0..5 {
        bench.system_event(SystemEvent::NetworkChanged { path_satisfied: true });
        bench.run(bench.clock + 0.5);
    }
    assert_eq!(bench.io.lookups.len(), 0);
    bench.run(bench.clock + 1.0);
    assert_eq!(bench.io.lookups.len(), 1);
}

#[test]
fn sleep_stops_the_timers_and_wake_starts_a_new_episode() {
    let mut bench = Bench::start(with_alerts(), Network::Answers);
    bench.run(10.0);
    bench.system_event(SystemEvent::WillSleep);
    assert_eq!(bench.engine.next_deadline(), None);
    assert!(!bench.io.is_open);

    bench.clock = 30_000.0;
    bench.network = Network::Answers;
    bench.system_event(SystemEvent::DidWake);
    assert_eq!(bench.snapshot().status, Starting);
    bench.run(30_001.5);
    assert!(bench.io.lookups.is_empty() && !bench.io.is_open, "the link gets 2 s to come back");
    bench.run(30_005.0);
    assert_eq!(bench.snapshot().status, Up);
    assert_eq!(bench.io.notifications, [""; 0]);
}

#[test]
fn a_dead_address_gives_way_to_the_next_and_its_late_reply_wins_back() {
    let mut bench = Bench::start(Config::default(), Network::HangingDns);
    let (attempt, _) = bench.io.lookups.remove(0);
    let addresses = vec![address(1), address(2)];
    bench.engine.resolved(attempt, Ok(addresses), moment(0.0), &mut bench.io);
    assert_eq!(bench.snapshot().resolved_address.as_deref(), Some("192.0.2.1"));

    for second in 1..=5 {
        bench.engine.advance(moment(f64::from(second)), &mut bench.io);
    }
    let targets: Vec<_> = bench.io.sent.iter().map(|(_, to)| to.as_str()).collect();
    assert_eq!(targets, [["192.0.2.1"; 5].as_slice(), &["192.0.2.2"]].concat());
    assert_eq!(bench.snapshot().resolved_address.as_deref(), Some("192.0.2.2"));

    let (first, _) = bench.io.sent[0];
    bench.engine.replied(first, 5.1, &mut bench.io);
    assert_eq!(bench.snapshot().resolved_address.as_deref(), Some("192.0.2.1"));
}

#[test]
fn changing_the_host_starts_over_and_keeps_each_hosts_all_time_stats() {
    let known = StatCounter { sent: 50, replied: 50, average_ms: 9.0, ..StatCounter::default() };
    let saved = HashMap::from([("example.com".to_owned(), known)]);
    let mut bench = Bench::start_with_stats(Config::default(), Network::Answers, saved);
    bench.run(5.0);
    bench.network = Network::HangingDns;
    bench.command(r#"{"type":"set_config","hostname":"  example.com "}"#);

    let snapshot = bench.snapshot();
    assert_eq!((snapshot.hostname.as_str(), snapshot.status, snapshot.bars), ("example.com", Starting, 0));
    assert_eq!(
        (snapshot.latest_ping_ms, snapshot.resolved_address, snapshot.loss_is_known),
        (None, None, false)
    );
    assert!(snapshot.chart.buckets.iter().all(|bucket| bucket.worst_rtt_ms.is_none()));
    assert_eq!((snapshot.session.sent, snapshot.all_time.sent), (0, 50));
    assert_eq!(bench.io.saved["1.1.1.1"].sent, 6);
    assert_eq!(bench.io.lookups.last().unwrap().1, "example.com");
}

#[test]
fn a_blank_host_changes_nothing() {
    let mut bench = Bench::start(Config::default(), Network::Answers);
    bench.run(5.0);
    bench.command(r#"{"type":"set_config","hostname":"   ","notifications":true}"#);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.hostname.as_str(), snapshot.status), ("1.1.1.1", Up));
    assert_eq!(snapshot.session.sent, 6);
    assert!(snapshot.config.notifications);
}

#[test]
fn a_new_interval_keeps_the_rhythm() {
    let mut bench = Bench::start(Config::default(), Network::Answers);
    bench.run(10.5);
    assert_eq!(bench.snapshot().session.sent, 11);
    bench.command(r#"{"type":"set_config","ping_interval_secs":10}"#);
    bench.run(19.9);
    assert_eq!(bench.snapshot().session.sent, 11);
    bench.run(30.5);
    assert_eq!(bench.snapshot().session.sent, 13);
    bench.run(35.5);
    bench.command(r#"{"type":"set_config","ping_interval_secs":1}"#);
    assert_eq!(bench.snapshot().session.sent, 14);
    assert_eq!(bench.snapshot().status, Up);
}

#[test]
fn the_loss_suffix_follows_the_loss_and_its_holds() {
    let mut bench = Bench::start(Config::default(), Network::Answers);
    bench.run(30.5);
    bench.network = Network::Silent;
    bench.run(33.5);
    bench.network = Network::Answers;
    bench.run(38.5);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.title.as_str(), snapshot.loss_digits), ("20ms (10%)", Some(2)));
    assert_eq!(snapshot.session.lost, 3);

    bench.run(70.0);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.title.as_str(), snapshot.loss_digits), ("20ms (0%)", Some(2)));
    bench.run(75.0);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.title.as_str(), snapshot.loss_digits), ("20ms", None));

    bench.command(r#"{"type":"set_config","loss_mode":"always"}"#);
    bench.run(100.0);
    let snapshot = bench.snapshot();
    assert_eq!((snapshot.title.as_str(), snapshot.loss_digits), ("20ms (0%)", Some(1)));
    assert_eq!(snapshot.config.loss_mode, LossMode::Always);
}

#[test]
fn stats_are_saved_every_20_seconds_and_resets_stick() {
    let mut bench = Bench::start(Config::default(), Network::Answers);
    bench.run(19.5);
    assert_eq!(bench.io.saves, 0);
    bench.run(40.5);
    assert_eq!(bench.io.saves, 2);

    bench.engine.reset_session();
    assert_eq!((bench.snapshot().session.sent, bench.snapshot().all_time.sent), (0, 41));
    bench.engine.reset_all_time(&mut bench.io);
    assert_eq!(bench.snapshot().all_time.sent, 0);
    assert!(!bench.io.saved.contains_key("1.1.1.1"));
}

#[test]
fn changing_host_while_asleep_does_not_ping_before_wake() {
    let mut bench = Bench::start(Config::default(), Network::Answers);
    bench.run(5.0);
    bench.system_event(SystemEvent::WillSleep);
    bench.io.lookups.clear();
    bench.io.sent.clear();

    bench.command(r#"{"type":"set_config","hostname":"example.com"}"#);
    assert_eq!(bench.engine.next_deadline(), None);
    assert!(bench.io.lookups.is_empty());
    assert!(bench.io.sent.is_empty());
    assert!(!bench.io.is_open);
    assert_eq!(bench.snapshot().hostname.as_str(), "example.com");
    assert_eq!(bench.snapshot().status, Starting);

    bench.clock = 100.0;
    bench.system_event(SystemEvent::DidWake);
    bench.run(105.0);
    assert_eq!(bench.snapshot().status, Up);
    assert!(bench.snapshot().session.sent > 0);
}

#[test]
fn the_score_stays_on_its_scale_when_every_ping_is_lost() {
    let config = Config { ping_interval: PingInterval::clamped(10.0), ..Config::default() };
    let mut bench = Bench::start(config, Network::Silent);
    let mut lowest = 0.0_f64;
    for second in 1..=200 {
        bench.run(f64::from(second));
        lowest = lowest.min(bench.snapshot().score.unwrap_or(0.0));
    }
    assert_eq!(lowest, -2.5);
}
