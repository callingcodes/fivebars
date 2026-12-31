//! Turns timers, replies and system events into the state the UIs draw.
//!
//! The engine is the only owner of that state. It never reads a clock or touches the system: the
//! event loop passes the time in, calls `advance` by `next_deadline`, and performs what the engine
//! asks of its `Io`.

use std::collections::{BTreeMap, VecDeque};

use crate::config::{Config, Hostname};
use crate::core::Seconds;
use crate::core::address::AddressSelector;
use crate::core::chart::{self, QualityTone, Sample};
use crate::core::down_reason::{DownReason, PingError};
use crate::core::quality::{PendingPing, QualityScorer};
use crate::core::stats::{PingLedger, StatCounter};
use crate::core::title::{HoldGate, MenuBarTitle};
use crate::core::watchdog::{ConnectionWatchdog, WatchdogAction, WatchdogStatus};
use crate::icmp::ResolvedAddress;
use crate::platform::SystemEvent;
use crate::protocol::{ChartBucket, ChartSnapshot, PROTOCOL_VERSION, SetConfig, Snapshot};

pub const VERSION: &str = include_str!("../../../VERSION").trim_ascii();

const TICK: Seconds = 1.0;
const SAVE_EVERY_TICKS: u32 = 20;
/// Wi-Fi usually needs a few seconds after wake.
const WAKE_RESTART_DELAY: Seconds = 2.0;
const NETWORK_DEBOUNCE: Seconds = 1.0;
const TRACKED_SENDS: usize = 64;

#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub mono: Seconds,
    pub wall: Seconds,
}

pub trait Io {
    /// Looks `host` up without blocking. The outcome comes back through `Engine::resolved`.
    fn resolve(&mut self, attempt: u64, host: &Hostname);
    /// Opens the sockets for `addresses` and returns the usable ones, never none.
    fn open(&mut self, addresses: Vec<ResolvedAddress>) -> Result<Vec<ResolvedAddress>, PingError>;
    /// Sends a ping. Returns false when it could not leave.
    fn send(&mut self, id: u64, to: &ResolvedAddress) -> bool;
    fn close(&mut self);
    /// The host's saved all-time counter, or an empty one.
    fn load_stats(&mut self, host: &Hostname) -> StatCounter;
    /// Merges `delta` into `host`'s saved counter and returns the new saved total on success.
    fn merge_stats(&mut self, host: &Hostname, delta: &StatCounter) -> Option<StatCounter>;
    fn clear_stats(&mut self, host: &Hostname);
    fn notify(&mut self, title: &str, body: &str);
}

enum Pinger {
    Stopped,
    Resolving { attempt: u64 },
    Running(Target),
}

struct Target {
    addresses: Vec<ResolvedAddress>,
    selector: AddressSelector,
    sent_to: BTreeMap<u64, usize>,
    last_sent: Seconds,
}

impl Target {
    fn current(&self) -> &ResolvedAddress {
        &self.addresses[self.selector.index()]
    }

    fn send(&mut self, id: u64, now: Seconds, io: &mut impl Io) {
        self.last_sent = now;
        self.sent_to.insert(id, self.selector.index());
        if self.sent_to.len() > TRACKED_SENDS {
            self.sent_to.pop_first();
        }
        if io.send(id, self.current()) {
            self.selector.sent(now);
        } else {
            self.selector.send_failed();
        }
    }

    fn replied(&mut self, id: u64) {
        if let Some(answered) = self.sent_to.remove(&id) {
            self.selector.replied(answered);
        }
    }
}

#[derive(Default)]
struct Readings {
    pending: Vec<PendingPing>,
    samples: VecDeque<Sample>,
    score: Option<f64>,
    latest_ping_ms: Option<f64>,
    loss_percent: Option<f64>,
    resolved_address: Option<String>,
    start_error: Option<PingError>,
}

pub struct Engine {
    config: Config,
    watchdog: ConnectionWatchdog,
    pinger: Pinger,
    ledger: PingLedger,
    readings: Readings,
    loss_gate: HoldGate,
    two_digit_gate: HoldGate,
    loss_digits: Option<u8>,
    path_satisfied: bool,
    is_asleep: bool,
    last_attempt: u64,
    next_ping_id: u64,
    next_tick: Seconds,
    network_settles_at: Option<Seconds>,
    ticks_since_save: u32,
}

impl Engine {
    /// Starts pinging. `first_ping_id` should be random, so that a relaunch never reuses the ids of
    /// the previous run's pings in flight.
    pub fn start(
        config: Config,
        path_satisfied: bool,
        first_ping_id: u64,
        now: Now,
        io: &mut impl Io,
    ) -> Self {
        let mut engine = Engine {
            watchdog: ConnectionWatchdog::new(config.watchdog(), now.mono),
            pinger: Pinger::Stopped,
            ledger: PingLedger::new(io.load_stats(&config.hostname)),
            readings: Readings::default(),
            loss_gate: HoldGate::loss_suffix(),
            two_digit_gate: HoldGate::two_digit_loss(),
            loss_digits: None,
            path_satisfied,
            is_asleep: false,
            last_attempt: 0,
            next_ping_id: first_ping_id,
            next_tick: now.mono + TICK,
            network_settles_at: None,
            ticks_since_save: 0,
            config,
        };
        engine.watchdog.alerts_enabled = engine.config.notifications;
        engine.begin_episode(now, 0.0, true, io);
        engine.update_loss_digits(now.mono);
        engine
    }

    /// When `advance` is due next, or `None` while asleep.
    pub fn next_deadline(&self) -> Option<Seconds> {
        if self.is_asleep {
            return None;
        }
        let timers = [Some(self.next_tick), self.next_ping_at(), self.network_settles_at];
        timers.into_iter().flatten().reduce(f64::min)
    }

    /// Runs every timer that is due. Call it after feeding events too, before `snapshot`.
    pub fn advance(&mut self, now: Now, io: &mut impl Io) {
        if !self.is_asleep {
            if self.network_settles_at.is_some_and(|at| now.mono >= at) {
                self.network_settles_at = None;
                let actions = self.watchdog.network_changed(now.mono);
                self.perform(actions, io);
            }
            if now.mono >= self.next_tick {
                self.next_tick += TICK;
                if self.next_tick <= now.mono {
                    self.next_tick = now.mono + TICK;
                }
                self.tick(now, io);
            }
            if self.next_ping_at().is_some_and(|at| now.mono >= at) {
                self.send_ping(now, io);
            }
        }
        self.update_loss_digits(now.mono);
    }

    pub fn resolved(
        &mut self,
        attempt: u64,
        outcome: Result<Vec<ResolvedAddress>, PingError>,
        now: Now,
        io: &mut impl Io,
    ) {
        if !matches!(self.pinger, Pinger::Resolving { attempt: current } if current == attempt) {
            return;
        }
        match outcome.and_then(|addresses| io.open(addresses)) {
            Ok(addresses) => {
                self.readings.start_error = None;
                self.pinger = Pinger::Running(Target {
                    selector: AddressSelector::new(addresses.len(), self.config.timeout()),
                    addresses,
                    sent_to: BTreeMap::new(),
                    last_sent: now.mono,
                });
                self.watchdog.pinging_started(now.mono);
                self.send_ping(now, io);
            }
            Err(error) => {
                self.pinger = Pinger::Stopped;
                self.readings.start_error = Some(error);
                let actions = self.watchdog.start_failed(now.mono);
                self.perform(actions, io);
            }
        }
    }

    /// A reply to ping `id`, read at monotonic time `at`.
    pub fn replied(&mut self, id: u64, at: Seconds, io: &mut impl Io) {
        if let Pinger::Running(target) = &mut self.pinger {
            target.replied(id);
        }
        self.update_resolved_address();

        let readings = &mut self.readings;
        let Some(ping) = readings.pending.iter_mut().find(|ping| ping.id == id && ping.reply.is_none())
        else {
            return;
        };
        ping.reply = Some(at);
        let rtt = at - ping.sent;
        let rtt_ms = rtt * 1000.0;
        if let Some(sample) = readings.samples.iter_mut().rfind(|sample| sample.id == id) {
            sample.rtt_ms = Some(rtt_ms);
        }
        readings.latest_ping_ms = Some(rtt_ms);
        self.ledger.replied(id, rtt_ms, rtt <= self.config.timeout());
        let actions = self.watchdog.reply_received(at);
        self.perform(actions, io);
    }

    pub fn system_event(&mut self, event: SystemEvent, now: Now, io: &mut impl Io) {
        match event {
            SystemEvent::WillSleep => {
                self.is_asleep = true;
                self.network_settles_at = None;
                self.stop_pinging(io);
                self.readings.pending.clear();
            }
            SystemEvent::DidWake => {
                self.is_asleep = false;
                self.next_tick = now.mono + TICK;
                self.begin_episode(now, WAKE_RESTART_DELAY, false, io);
            }
            SystemEvent::NetworkChanged { path_satisfied } => {
                self.path_satisfied = path_satisfied;
                if !self.is_asleep {
                    self.network_settles_at = Some(now.mono + NETWORK_DEBOUNCE);
                }
            }
        }
    }

    pub fn set_config(&mut self, change: SetConfig, now: Now, io: &mut impl Io) {
        let previous_host = self.config.hostname.clone();
        change.apply_to(&mut self.config);
        self.watchdog.config = self.config.watchdog();
        self.watchdog.alerts_enabled = self.config.notifications;
        if let Pinger::Running(target) = &mut self.pinger {
            target.selector.deadline = self.config.timeout();
        }
        if self.config.hostname != previous_host {
            if !self.ledger.unsaved().is_empty() {
                let _ = io.merge_stats(&previous_host, self.ledger.unsaved());
            }
            self.ledger.reset_site(io.load_stats(&self.config.hostname));
            self.ledger.reset_session();
            self.readings = Readings::default();
            self.stop_pinging(io);
            if self.is_asleep {
                self.watchdog = ConnectionWatchdog::new(self.config.watchdog(), now.mono);
                self.watchdog.alerts_enabled = self.config.notifications;
            } else {
                self.begin_episode(now, 0.0, true, io);
            }
        }
    }

    pub fn reset_session(&mut self) {
        self.ledger.reset_session();
    }

    pub fn reset_all_time(&mut self, io: &mut impl Io) {
        self.ledger.reset_site(StatCounter::default());
        io.clear_stats(&self.config.hostname);
    }

    pub fn save_stats(&mut self, io: &mut impl Io) {
        if self.ledger.unsaved().is_empty() {
            return;
        }
        if let Some(merged) = io.merge_stats(&self.config.hostname, self.ledger.unsaved()) {
            self.ledger.mark_saved(merged);
        }
    }

    fn begin_episode(&mut self, now: Now, restart_after: Seconds, new_host: bool, io: &mut impl Io) {
        let actions = self.watchdog.reset(now.mono, restart_after, new_host);
        self.perform(actions, io);
    }

    fn perform(&mut self, actions: Vec<WatchdogAction>, io: &mut impl Io) {
        for action in actions {
            match action {
                WatchdogAction::RestartPinger => {
                    self.stop_pinging(io);
                    self.last_attempt += 1;
                    self.pinger = Pinger::Resolving { attempt: self.last_attempt };
                    io.resolve(self.last_attempt, &self.config.hostname);
                }
                WatchdogAction::StartTimedOut => {
                    self.stop_pinging(io);
                    self.readings.start_error = Some(PingError::Resolution("lookup timed out".into()));
                }
                WatchdogAction::AnnounceDown => {
                    io.notify("Fivebars — Connection down", "Your internet connection seems to be down.");
                }
                WatchdogAction::AnnounceUp => {
                    io.notify(
                        "Fivebars — Connection restored",
                        "Your internet connection has been restored.",
                    );
                }
            }
        }
    }

    fn stop_pinging(&mut self, io: &mut impl Io) {
        self.pinger = Pinger::Stopped;
        io.close();
    }

    fn next_ping_at(&self) -> Option<Seconds> {
        match &self.pinger {
            Pinger::Running(target) => Some(target.last_sent + self.config.ping_interval.seconds()),
            _ => None,
        }
    }

    fn send_ping(&mut self, now: Now, io: &mut impl Io) {
        let Pinger::Running(target) = &mut self.pinger else { return };
        let id = self.next_ping_id;
        self.next_ping_id = id.wrapping_add(1);
        target.send(id, now.mono, io);
        self.update_resolved_address();

        let readings = &mut self.readings;
        readings.pending.push(PendingPing::new(id, now.mono));
        readings.samples.push_back(Sample { id, sent_unix_secs: now.wall, rtt_ms: None, lost: false });
        readings.samples.retain(|sample| now.wall - sample.sent_unix_secs <= chart::WINDOW);
        self.ledger.sent(id, self.watchdog.status() != WatchdogStatus::Down);
    }

    fn update_resolved_address(&mut self) {
        if let Pinger::Running(target) = &self.pinger {
            self.readings.resolved_address = Some(target.current().to_string());
        }
    }

    fn tick(&mut self, now: Now, io: &mut impl Io) {
        let actions = self.watchdog.tick(now.mono);
        self.perform(actions, io);

        let readings = &mut self.readings;
        let evaluation = QualityScorer::evaluate(&mut readings.pending, now.mono, &self.config.scoring());
        for id in evaluation.newly_lost {
            self.ledger.lost(id);
            if let Some(sample) = readings.samples.iter_mut().rfind(|sample| sample.id == id) {
                sample.lost = true;
            }
        }
        self.ledger.retain(|id| readings.pending.iter().any(|ping| ping.id == id));
        readings.loss_percent = (!readings.pending.is_empty()).then_some(evaluation.loss_percent);
        readings.score = evaluation.score.or(readings.score);

        self.ticks_since_save += 1;
        if self.ticks_since_save >= SAVE_EVERY_TICKS {
            self.ticks_since_save = 0;
            self.save_stats(io);
        }
    }

    fn update_loss_digits(&mut self, now: Seconds) {
        let loss = self.readings.loss_percent.unwrap_or(0.0);
        let suffix_open = self.loss_gate.update(loss > 0.0, now);
        let is_two_digits = self.two_digit_gate.update(MenuBarTitle::displayed_loss(loss) >= 10, now);
        self.loss_digits = MenuBarTitle::shows_loss(self.config.loss_mode, suffix_open)
            .then_some(if is_two_digits { 2 } else { 1 });
    }
}

impl Engine {
    pub fn snapshot(&self, now: Now) -> Snapshot {
        let readings = &self.readings;
        let status = self.watchdog.status();
        let bars = readings.score.map_or(0, QualityScorer::bars);
        let (quality_title, quality_tone) = match (status, readings.score) {
            (WatchdogStatus::Down, _) => ("Connection down", QualityTone::Bad),
            (_, None) => ("Connecting…", QualityTone::Neutral),
            (_, Some(_)) => match bars {
                5 => ("Excellent", QualityTone::Good),
                4 => ("Good", QualityTone::Good),
                3 => ("Fair", QualityTone::Warn),
                2 => ("Poor", QualityTone::Warn),
                _ => ("Very poor", QualityTone::Bad),
            },
        };
        let down_reason = (status == WatchdogStatus::Down)
            .then(|| DownReason::new(readings.start_error.as_ref(), self.path_satisfied));
        let down_reason_text = down_reason.as_ref().map(|reason| self.describe(reason));
        let last_error = readings.start_error.as_ref().map(PingError::to_string);

        Snapshot {
            protocol_version: PROTOCOL_VERSION,
            version: VERSION,
            status,
            quality_title,
            quality_tone,
            bars,
            score: readings.score,
            latest_ping_ms: readings.latest_ping_ms,
            loss_percent: readings.loss_percent.unwrap_or(0.0),
            loss_is_known: readings.loss_percent.is_some(),
            title: self.title(),
            loss_digits: self.loss_digits,
            tooltip: self.tooltip(down_reason_text.as_deref(), last_error.as_deref()),
            hostname: self.config.hostname.to_string(),
            resolved_address: readings.resolved_address.clone(),
            down_reason: down_reason.map(|reason| reason.code()),
            down_reason_text,
            last_error,
            config: (&self.config).into(),
            chart: self.chart(now),
            session: self.ledger.session().into(),
            all_time: self.ledger.site().into(),
        }
    }

    fn title(&self) -> String {
        if self.watchdog.status() == WatchdogStatus::Down {
            return MenuBarTitle::FAILED.into();
        }
        let Some(ping_ms) = self.readings.latest_ping_ms else { return MenuBarTitle::WAITING.into() };
        let loss = self.readings.loss_percent.filter(|_| self.loss_digits.is_some());
        MenuBarTitle::format_title(ping_ms, loss)
    }

    fn tooltip(&self, down_reason_text: Option<&str>, last_error: Option<&str>) -> String {
        if let Some(reason) = down_reason_text {
            return [Some(reason), last_error].into_iter().flatten().collect::<Vec<_>>().join("\n");
        }
        let or_dash =
            |value: Option<f64>, unit| value.map_or("–".into(), |value| format!("{}{unit}", value.round()));
        let ping = or_dash(self.readings.latest_ping_ms, "ms");
        let loss = or_dash(self.readings.loss_percent, "%");
        format!("Latest Ping Time: {ping}\nRecent Packet Loss: {loss}")
    }

    fn describe(&self, reason: &DownReason) -> String {
        match reason {
            DownReason::HostNotFound => format!("Can’t find host “{}”", self.config.hostname),
            DownReason::NoNetwork => "No network connection".into(),
            DownReason::NoReplies => {
                format!("No replies for {} s", self.watchdog.config.reply_timeout.trunc())
            }
            DownReason::SocketError(_) => "Can’t open a ping socket".into(),
        }
    }

    fn chart(&self, now: Now) -> ChartSnapshot {
        let low = self.config.slow_ping_threshold_ms.get();
        let high = self.config.high_threshold_ms();
        let buckets = chart::buckets(&self.readings.samples, now.wall, self.config.ping_interval);
        ChartSnapshot {
            window_secs: chart::WINDOW as u32,
            y_max_ms: chart::scale_max(&buckets, low),
            low_threshold_ms: low,
            high_threshold_ms: high,
            buckets: buckets
                .into_iter()
                .map(|bucket| ChartBucket {
                    worst_rtt_ms: bucket.worst_rtt_ms,
                    lost: bucket.lost,
                    tone: bucket.tone(low, high),
                })
                .collect(),
        }
    }
}
