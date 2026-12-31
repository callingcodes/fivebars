use std::collections::HashSet;
use std::sync::LazyLock;

use fivebarsd::core::address::AddressSelector;
use fivebarsd::core::down_reason::{DownReason, PingError};
use fivebarsd::core::interval::PingInterval;
use fivebarsd::core::quality::{PendingPing, QualityScorer, ScoringConfig};
use fivebarsd::core::stats::{PingLedger, StatCounter};
use fivebarsd::core::title::{HoldGate, LossMode, MenuBarTitle};
use fivebarsd::core::watchdog::{ConnectionWatchdog, WatchdogAction, WatchdogConfig, WatchdogStatus};
use serde::Deserialize;
use serde_json::Value;

const VECTORS: &str = include_str!("../../../spec/vectors.json");

static SPEC: LazyLock<Spec> = LazyLock::new(|| serde_json::from_str(VECTORS).expect("spec/vectors.json"));

fn assert_close(actual: f64, expected: f64, context: &str) {
    assert!((actual - expected).abs() <= 1e-9, "{context}: {actual} is not {expected}");
}

fn interval(seconds: f64) -> PingInterval {
    let interval = PingInterval::clamped(seconds);
    assert_eq!(interval.seconds(), seconds);
    interval
}

#[test]
fn every_vector_in_the_file_is_replayed() {
    let spec = &*SPEC;
    let replayed = [
        spec.quality_scorer.evaluate.len(),
        spec.quality_scorer.bars.len(),
        spec.ping_interval.averaging_window.len(),
        spec.ping_interval.clamped.len(),
        spec.ping_interval.parse.len(),
        spec.ping_interval.watchdog_config.len(),
        spec.menu_bar_title.format_ping.len(),
        spec.menu_bar_title.format_title.len(),
        spec.menu_bar_title.displayed_loss.len(),
        spec.menu_bar_title.widest_candidates.len(),
        spec.menu_bar_title.shows_loss.len(),
        spec.menu_bar_title.hold_gate.len(),
        spec.address_selector.len(),
        spec.ping_ledger.len(),
        spec.down_reason.len(),
        spec.watchdog.len(),
    ];
    assert!(!replayed.contains(&0), "{replayed:?}");

    let file: Value = serde_json::from_str(VECTORS).unwrap();
    let sections = file.as_object().unwrap().iter().filter(|(name, _)| *name != "conventions");
    let in_file: usize = sections
        .map(|(_, section)| match section {
            Value::Array(vectors) => vectors.len(),
            Value::Object(groups) => groups.values().map(|group| group.as_array().unwrap().len()).sum(),
            _ => 0,
        })
        .sum();
    assert_eq!(replayed.iter().sum::<usize>(), in_file);
    println!("{in_file} vectors");
}

#[test]
fn quality_scorer_evaluate() {
    for vector in &SPEC.quality_scorer.evaluate {
        let config = ScoringConfig::original(
            vector.slow_ping_threshold_ms,
            vector.timeout_secs,
            interval(vector.ping_interval_secs),
        );
        let mut pending: Vec<PendingPing> = vector
            .pings
            .iter()
            .map(|ping| PendingPing { reply: ping.reply, ..PendingPing::new(ping.id, ping.sent) })
            .collect();
        for expected in &vector.evaluations {
            let context = format!("{} at {}", vector.name, expected.now);
            let result = QualityScorer::evaluate(&mut pending, expected.now, &config);
            assert_eq!(result.score.is_some(), expected.score.is_some(), "{context}");
            assert_close(result.score.unwrap_or(0.0), expected.score.unwrap_or(0.0), &context);
            assert_close(result.loss_percent, expected.loss_percent, &context);
            assert_eq!(result.newly_lost, expected.newly_lost, "{context}");
            let left: Vec<_> = pending.iter().map(|ping| (ping.id, ping.lost)).collect();
            let expected_left: Vec<_> = expected.pending.iter().map(|ping| (ping.id, ping.lost)).collect();
            assert_eq!(left, expected_left, "{context}");
        }
    }
}

#[test]
fn quality_scorer_bars() {
    for vector in &SPEC.quality_scorer.bars {
        assert_eq!(QualityScorer::bars(vector.score), vector.expected, "{}", vector.score);
    }
}

#[test]
fn ping_interval() {
    let section = &SPEC.ping_interval;
    for vector in &section.averaging_window {
        let window = ScoringConfig::averaging_window(interval(vector.ping_interval_secs));
        assert_eq!(window, vector.expected, "{} s", vector.ping_interval_secs);
    }
    for vector in &section.clamped {
        assert_eq!(PingInterval::clamped(vector.input).get(), vector.expected, "{}", vector.input);
    }
    for vector in &section.parse {
        let parsed = PingInterval::parse(&vector.input).map(PingInterval::get);
        assert_eq!(parsed, vector.expected, "{:?}", vector.input);
    }
    for vector in &section.watchdog_config {
        let config = WatchdogConfig::original(vector.timeout_secs, interval(vector.ping_interval_secs));
        let expected = &vector.expected;
        let expected = WatchdogConfig {
            reply_timeout: expected.reply_timeout,
            max_silence: expected.max_silence,
            grace: expected.grace,
            retry_delay: expected.retry_delay,
            min_restart_interval: expected.min_restart_interval,
            max_restart_interval: expected.max_restart_interval,
            resolution_timeout: expected.resolution_timeout,
        };
        assert_eq!(config, expected, "{} s", vector.ping_interval_secs);
    }
}

#[test]
fn menu_bar_title() {
    let section = &SPEC.menu_bar_title;
    for vector in &section.format_ping {
        assert_eq!(MenuBarTitle::format_ping(vector.ping_ms), vector.expected, "{} ms", vector.ping_ms);
    }
    for vector in &section.format_title {
        let title = MenuBarTitle::format_title(vector.ping_ms, vector.loss_percent);
        assert_eq!(title, vector.expected);
    }
    for vector in &section.displayed_loss {
        let shown = MenuBarTitle::displayed_loss(vector.loss_percent);
        assert_eq!(shown, vector.expected, "{} %", vector.loss_percent);
    }
    for vector in &section.widest_candidates {
        assert_eq!(MenuBarTitle::widest_candidates(vector.loss_digits), vector.expected);
    }
    for vector in &section.shows_loss {
        let shows = MenuBarTitle::shows_loss(vector.loss_mode, vector.gate_open);
        assert_eq!(shows, vector.expected, "{:?}, gate open: {}", vector.loss_mode, vector.gate_open);
    }
    for vector in &section.hold_gate {
        let mut gate = match vector.gate {
            Gate::LossSuffix => HoldGate::loss_suffix(),
            Gate::TwoDigitLoss => HoldGate::two_digit_loss(),
        };
        assert_eq!(gate.hold_seconds(), vector.hold_secs, "{}", vector.name);
        for step in &vector.steps {
            let open = gate.update(step.active, step.now);
            assert_eq!(open, step.open, "{} at {}", vector.name, step.now);
        }
    }
}

#[test]
fn address_selector() {
    for vector in &SPEC.address_selector {
        let mut selector = AddressSelector::new(vector.count, vector.deadline_secs);
        for (position, step) in vector.steps.iter().enumerate() {
            let (switched, expected, index) = match *step {
                SelectorStep::Sent { at, switched, index } => (selector.sent(at), switched, index),
                SelectorStep::SendFailed { switched, index } => (selector.send_failed(), switched, index),
                SelectorStep::Replied { from, switched, index } => (selector.replied(from), switched, index),
            };
            assert_eq!(switched, expected, "{}, step {position}", vector.name);
            assert_eq!(selector.index(), index, "{}, step {position}", vector.name);
        }
    }
}

#[test]
fn ping_ledger() {
    for vector in &SPEC.ping_ledger {
        let mut ledger = PingLedger::default();
        for step in &vector.steps {
            match step {
                LedgerStep::Sent { id, counted } => ledger.sent(*id, *counted),
                LedgerStep::Replied { id, ms, within_timeout } => ledger.replied(*id, *ms, *within_timeout),
                LedgerStep::Lost { id } => ledger.lost(*id),
                LedgerStep::Retain { ids } => ledger.retain(|id| ids.contains(&id)),
                LedgerStep::ResetSession => ledger.reset_session(),
                LedgerStep::ResetAllTime { to } => {
                    ledger.reset_site(to.as_ref().map(SavedCounter::counter).unwrap_or_default());
                }
            }
        }
        vector.session.assert_matches(ledger.session(), &format!("{}, session", vector.name));
        vector.all_time.assert_matches(ledger.site(), &format!("{}, all time", vector.name));
    }
}

#[test]
fn down_reason() {
    for vector in &SPEC.down_reason {
        let error = vector.start_error.as_ref().map(|error| match error.kind {
            StartErrorKind::Resolution => PingError::Resolution(error.detail.clone()),
            StartErrorKind::Socket => PingError::Socket(error.detail.clone()),
        });
        let reason = DownReason::new(error.as_ref(), vector.path_satisfied);
        assert_eq!(reason.code(), vector.reason);
        let detail = match &reason {
            DownReason::SocketError(detail) => Some(detail),
            _ => None,
        };
        assert_eq!(detail, vector.detail.as_ref(), "{}", vector.reason);
        assert_eq!(error.map(|error| error.to_string()), vector.last_error);
    }
}

#[test]
fn watchdog() {
    for vector in &SPEC.watchdog {
        let config = WatchdogConfig::original(vector.ping_timeout_secs, interval(vector.ping_interval_secs));
        let mut dog = ConnectionWatchdog::new(config, 0.0);
        dog.alerts_enabled = vector.alerts_enabled;
        let mut player = WatchdogPlayer { dog, now: 0.0, log: Vec::new() };
        for (position, step) in vector.steps.iter().enumerate() {
            let context = format!("{}, step {position}", vector.name);
            match step {
                WatchdogStep::Started => player.apply(WatchdogEvent::Started),
                WatchdogStep::StartFailed => player.apply(WatchdogEvent::StartFailed),
                WatchdogStep::Reply => player.apply(WatchdogEvent::Reply),
                WatchdogStep::NetworkChanged => player.apply(WatchdogEvent::NetworkChanged),
                WatchdogStep::Reset { restart_after, new_host } => {
                    let actions = player.dog.reset(player.now, *restart_after, *new_host);
                    player.record(actions);
                }
                WatchdogStep::SetAlerts { enabled } => player.dog.alerts_enabled = *enabled,
                WatchdogStep::Run { until, each } => player.run(*until, each),
                WatchdogStep::Expect { status, is_resolving, events } => {
                    let expected_status = match status {
                        Status::Starting => WatchdogStatus::Starting,
                        Status::Up => WatchdogStatus::Up,
                        Status::Down => WatchdogStatus::Down,
                    };
                    assert_eq!(player.dog.status(), expected_status, "{context}");
                    assert_eq!(player.dog.is_resolving(), *is_resolving, "{context}");
                    assert_eq!(std::mem::take(&mut player.log), *events, "{context}");
                }
            }
        }
        assert_eq!(player.log, [], "{} must end with an expect step", vector.name);
    }
}

struct WatchdogPlayer {
    dog: ConnectionWatchdog,
    now: f64,
    log: Vec<LogEntry>,
}

impl WatchdogPlayer {
    fn record(&mut self, actions: Vec<WatchdogAction>) {
        self.log.extend(actions.into_iter().map(|action| {
            LogEntry {
                at: self.now,
                action: match action {
                    WatchdogAction::RestartPinger => "restart_pinger",
                    WatchdogAction::StartTimedOut => "start_timed_out",
                    WatchdogAction::AnnounceDown => "announce_down",
                    WatchdogAction::AnnounceUp => "announce_up",
                }
                .to_owned(),
            }
        }));
    }

    fn apply(&mut self, event: WatchdogEvent) {
        let actions = match event {
            WatchdogEvent::Started => {
                self.dog.pinging_started(self.now);
                Vec::new()
            }
            WatchdogEvent::StartFailed => self.dog.start_failed(self.now),
            WatchdogEvent::Reply => self.dog.reply_received(self.now),
            WatchdogEvent::NetworkChanged => self.dog.network_changed(self.now),
        };
        self.record(actions);
    }

    fn run(&mut self, until: f64, rules: &[WatchdogRule]) {
        while self.now < until {
            self.now += 1.0;
            for rule in rules {
                let applies = match rule.when {
                    When::Always => true,
                    When::Resolving => self.dog.is_resolving(),
                    When::MultipleOf => self.now % rule.secs.expect("multiple_of needs secs") == 0.0,
                };
                if applies {
                    self.apply(rule.event);
                }
            }
            let actions = self.dog.tick(self.now);
            self.record(actions);
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    #[serde(rename = "spec_version")]
    _spec_version: u32,
    #[serde(rename = "conventions")]
    _conventions: Value,
    quality_scorer: QualityScorerSection,
    ping_interval: PingIntervalSection,
    menu_bar_title: MenuBarTitleSection,
    address_selector: Vec<SelectorCase>,
    ping_ledger: Vec<LedgerCase>,
    down_reason: Vec<DownReasonCase>,
    watchdog: Vec<WatchdogCase>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QualityScorerSection {
    evaluate: Vec<EvaluateCase>,
    bars: Vec<BarsCase>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvaluateCase {
    name: String,
    slow_ping_threshold_ms: f64,
    timeout_secs: f64,
    ping_interval_secs: f64,
    pings: Vec<SentPing>,
    evaluations: Vec<ExpectedEvaluation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SentPing {
    id: u64,
    sent: f64,
    reply: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedEvaluation {
    now: f64,
    score: Option<f64>,
    loss_percent: f64,
    newly_lost: Vec<u64>,
    pending: Vec<RemainingPing>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemainingPing {
    id: u64,
    lost: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BarsCase {
    score: f64,
    expected: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PingIntervalSection {
    averaging_window: Vec<WindowCase>,
    clamped: Vec<ClampCase>,
    parse: Vec<ParseCase>,
    watchdog_config: Vec<WatchdogConfigCase>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindowCase {
    ping_interval_secs: f64,
    expected: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClampCase {
    input: f64,
    expected: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ParseCase {
    input: String,
    expected: Option<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchdogConfigCase {
    timeout_secs: f64,
    ping_interval_secs: f64,
    expected: ExpectedWatchdogConfig,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedWatchdogConfig {
    reply_timeout: f64,
    max_silence: f64,
    grace: f64,
    retry_delay: f64,
    min_restart_interval: f64,
    max_restart_interval: f64,
    resolution_timeout: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MenuBarTitleSection {
    format_ping: Vec<FormatPingCase>,
    format_title: Vec<FormatTitleCase>,
    displayed_loss: Vec<DisplayedLossCase>,
    widest_candidates: Vec<WidestCandidatesCase>,
    shows_loss: Vec<ShowsLossCase>,
    hold_gate: Vec<HoldGateCase>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormatPingCase {
    ping_ms: f64,
    expected: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormatTitleCase {
    ping_ms: f64,
    loss_percent: Option<f64>,
    expected: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DisplayedLossCase {
    loss_percent: f64,
    expected: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WidestCandidatesCase {
    loss_digits: Option<u8>,
    expected: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShowsLossCase {
    loss_mode: LossMode,
    gate_open: bool,
    expected: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Gate {
    LossSuffix,
    TwoDigitLoss,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HoldGateCase {
    name: String,
    gate: Gate,
    hold_secs: f64,
    steps: Vec<HoldGateStep>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HoldGateStep {
    now: f64,
    active: bool,
    open: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectorCase {
    name: String,
    count: usize,
    deadline_secs: f64,
    steps: Vec<SelectorStep>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum SelectorStep {
    Sent { at: f64, switched: bool, index: usize },
    SendFailed { switched: bool, index: usize },
    Replied { from: usize, switched: bool, index: usize },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LedgerCase {
    name: String,
    steps: Vec<LedgerStep>,
    session: ExpectedCounter,
    all_time: ExpectedCounter,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum LedgerStep {
    Sent { id: u64, counted: bool },
    Replied { id: u64, ms: f64, within_timeout: bool },
    Lost { id: u64 },
    Retain { ids: HashSet<u64> },
    ResetSession,
    ResetAllTime { to: Option<SavedCounter> },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedCounter {
    sent: u64,
    replied: u64,
    lost: u64,
    average_ms: f64,
    fastest_ms: f64,
    slowest_ms: f64,
}

impl SavedCounter {
    fn counter(&self) -> StatCounter {
        StatCounter {
            sent: self.sent,
            replied: self.replied,
            lost: self.lost,
            average_ms: self.average_ms,
            fastest_ms: self.fastest_ms,
            slowest_ms: self.slowest_ms,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedCounter {
    sent: u64,
    replied: u64,
    lost: u64,
    loss_percent: f64,
    average_ms: f64,
    fastest_ms: f64,
    slowest_ms: f64,
}

impl ExpectedCounter {
    fn assert_matches(&self, counter: &StatCounter, context: &str) {
        let counts = (counter.sent, counter.replied, counter.lost);
        assert_eq!(counts, (self.sent, self.replied, self.lost), "{context}");
        assert_close(counter.loss_percent(), self.loss_percent, context);
        assert_close(counter.average_ms, self.average_ms, context);
        assert_eq!((counter.fastest_ms, counter.slowest_ms), (self.fastest_ms, self.slowest_ms), "{context}");
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DownReasonCase {
    path_satisfied: bool,
    start_error: Option<StartError>,
    reason: String,
    detail: Option<String>,
    last_error: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartError {
    kind: StartErrorKind,
    detail: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum StartErrorKind {
    Resolution,
    Socket,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchdogCase {
    name: String,
    ping_timeout_secs: f64,
    ping_interval_secs: f64,
    alerts_enabled: bool,
    steps: Vec<WatchdogStep>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum WatchdogStep {
    Started,
    StartFailed,
    Reply,
    NetworkChanged,
    Reset { restart_after: f64, new_host: bool },
    SetAlerts { enabled: bool },
    Run { until: f64, each: Vec<WatchdogRule> },
    Expect { status: Status, is_resolving: bool, events: Vec<LogEntry> },
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WatchdogEvent {
    Started,
    StartFailed,
    Reply,
    NetworkChanged,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchdogRule {
    when: When,
    secs: Option<f64>,
    #[serde(rename = "do")]
    event: WatchdogEvent,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum When {
    Always,
    Resolving,
    MultipleOf,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Starting,
    Up,
    Down,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct LogEntry {
    at: f64,
    action: String,
}
