use serde::{Deserialize, Deserializer, Serialize};

use crate::config::{Config, Hostname, Positive};
pub use crate::core::chart::QualityTone as Tone;
use crate::core::interval::PingInterval;
use crate::core::stats::StatCounter;
use crate::core::title::LossMode;
use crate::core::watchdog::WatchdogStatus;

pub const PROTOCOL_VERSION: u32 = 1;

/// The complete state to draw. Fields are documented in the schema.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    pub protocol_version: u32,
    pub version: &'static str,
    pub status: WatchdogStatus,
    pub quality_title: &'static str,
    pub quality_tone: Tone,
    pub bars: u8,
    pub score: Option<f64>,
    pub latest_ping_ms: Option<f64>,
    pub loss_percent: f64,
    pub loss_is_known: bool,
    pub title: String,
    pub loss_digits: Option<u8>,
    pub tooltip: String,
    pub hostname: String,
    pub resolved_address: Option<String>,
    pub down_reason: Option<&'static str>,
    pub down_reason_text: Option<String>,
    pub last_error: Option<String>,
    pub config: ConfigSnapshot,
    pub chart: ChartSnapshot,
    pub session: StatCounterSnapshot,
    pub all_time: StatCounterSnapshot,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConfigSnapshot {
    pub hostname: Hostname,
    pub ping_interval_secs: PingInterval,
    pub slow_ping_threshold_ms: Positive,
    pub ping_timeout_secs: Positive,
    pub loss_mode: LossMode,
    pub notifications: bool,
}

impl From<&Config> for ConfigSnapshot {
    fn from(config: &Config) -> Self {
        ConfigSnapshot {
            hostname: config.hostname.clone(),
            ping_interval_secs: config.ping_interval,
            slow_ping_threshold_ms: config.slow_ping_threshold_ms,
            ping_timeout_secs: config.ping_timeout,
            loss_mode: config.loss_mode,
            notifications: config.notifications,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartSnapshot {
    pub window_secs: u32,
    pub y_max_ms: f64,
    pub low_threshold_ms: f64,
    pub high_threshold_ms: f64,
    pub buckets: Vec<ChartBucket>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartBucket {
    pub worst_rtt_ms: Option<f64>,
    pub lost: bool,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatCounterSnapshot {
    pub sent: u64,
    pub replied: u64,
    pub lost: u64,
    pub loss_percent: f64,
    pub average_ms: f64,
    pub fastest_ms: f64,
    pub slowest_ms: f64,
}

impl From<&StatCounter> for StatCounterSnapshot {
    fn from(counter: &StatCounter) -> Self {
        StatCounterSnapshot {
            sent: counter.sent,
            replied: counter.replied,
            lost: counter.lost,
            loss_percent: counter.loss_percent(),
            average_ms: counter.average_ms,
            fastest_ms: counter.fastest_ms,
            slowest_ms: counter.slowest_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "RawCommand")]
pub enum Command {
    SetConfig(SetConfig),
    ResetSession,
    ResetAllTime,
    Quit,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum RawCommand {
    SetConfig(SetConfig),
    ResetSession(NoFields),
    ResetAllTime(NoFields),
    Quit(NoFields),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoFields {}

impl From<RawCommand> for Command {
    fn from(raw: RawCommand) -> Self {
        match raw {
            RawCommand::SetConfig(config) => Command::SetConfig(config),
            RawCommand::ResetSession(NoFields {}) => Command::ResetSession,
            RawCommand::ResetAllTime(NoFields {}) => Command::ResetAllTime,
            RawCommand::Quit(NoFields {}) => Command::Quit,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SetConfig {
    #[serde(deserialize_with = "hostname_unless_blank")]
    pub hostname: Option<Hostname>,
    pub ping_interval_secs: Option<PingInterval>,
    pub slow_ping_threshold_ms: Option<Positive>,
    pub ping_timeout_secs: Option<Positive>,
    pub loss_mode: Option<LossMode>,
    pub notifications: Option<bool>,
}

impl SetConfig {
    pub fn apply_to(self, config: &mut Config) {
        fn set<T>(setting: &mut T, change: Option<T>) {
            if let Some(value) = change {
                *setting = value;
            }
        }
        set(&mut config.hostname, self.hostname);
        set(&mut config.ping_interval, self.ping_interval_secs);
        set(&mut config.slow_ping_threshold_ms, self.slow_ping_threshold_ms);
        set(&mut config.ping_timeout, self.ping_timeout_secs);
        set(&mut config.loss_mode, self.loss_mode);
        set(&mut config.notifications, self.notifications);
    }
}

fn hostname_unless_blank<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Hostname>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?;
    Ok(text.as_deref().and_then(Hostname::parse))
}

/// One line of a Waybar custom module with `"return-type": "json"`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaybarOutput {
    pub text: String,
    pub tooltip: String,
    /// The tone, for CSS colours.
    pub class: Tone,
    /// The status, for `format-icons` keyed by name.
    pub alt: WatchdogStatus,
    /// The score, for a `format-icons` list: five icons land on the 1 to 5 bars. 0 while down.
    pub percentage: u8,
}

impl From<&Snapshot> for WaybarOutput {
    fn from(snapshot: &Snapshot) -> Self {
        let score = match snapshot.status {
            WatchdogStatus::Down => 0.0,
            _ => snapshot.score.unwrap_or(0.0),
        };
        WaybarOutput {
            text: escape_pango(&snapshot.title),
            tooltip: escape_pango(&snapshot.tooltip),
            class: snapshot.quality_tone,
            alt: snapshot.status,
            percentage: (score.clamp(0.0, 1.0) * 100.0) as u8,
        }
    }
}

/// Waybar reads both texts as Pango markup.
fn escape_pango(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn snapshot() -> Snapshot {
        let counter = StatCounter {
            sent: 4,
            replied: 3,
            lost: 1,
            average_ms: 30.0,
            fastest_ms: 20.0,
            slowest_ms: 40.0,
        };
        Snapshot {
            protocol_version: PROTOCOL_VERSION,
            version: "1.2.3",
            status: WatchdogStatus::Up,
            quality_title: "Good",
            quality_tone: Tone::Good,
            bars: 4,
            score: Some(0.75),
            latest_ping_ms: Some(48.2),
            loss_percent: 4.0,
            loss_is_known: true,
            title: "48ms (4%)".into(),
            loss_digits: Some(1),
            tooltip: "Latest Ping Time: 48ms\nRecent Packet Loss: 4%".into(),
            hostname: "1.1.1.1".into(),
            resolved_address: None,
            down_reason: None,
            down_reason_text: None,
            last_error: None,
            config: (&Config::default()).into(),
            chart: ChartSnapshot {
                window_secs: 300,
                y_max_ms: 125.0,
                low_threshold_ms: 100.0,
                high_threshold_ms: 1000.0,
                buckets: vec![ChartBucket { worst_rtt_ms: None, lost: true, tone: Tone::Bad }],
            },
            session: (&counter).into(),
            all_time: (&StatCounter::default()).into(),
        }
    }

    #[test]
    fn snapshots_use_the_names_of_the_schema() {
        let zeros = json!({
            "sent": 0, "replied": 0, "lost": 0,
            "loss_percent": 0.0, "average_ms": 0.0, "fastest_ms": 0.0, "slowest_ms": 0.0,
        });
        let expected = json!({
            "protocol_version": 1,
            "version": "1.2.3",
            "status": "up",
            "quality_title": "Good",
            "quality_tone": "good",
            "bars": 4,
            "score": 0.75,
            "latest_ping_ms": 48.2,
            "loss_percent": 4.0,
            "loss_is_known": true,
            "title": "48ms (4%)",
            "loss_digits": 1,
            "tooltip": "Latest Ping Time: 48ms\nRecent Packet Loss: 4%",
            "hostname": "1.1.1.1",
            "resolved_address": null,
            "down_reason": null,
            "down_reason_text": null,
            "last_error": null,
            "config": {
                "hostname": "1.1.1.1",
                "ping_interval_secs": 1,
                "slow_ping_threshold_ms": 100.0,
                "ping_timeout_secs": 4.0,
                "loss_mode": "whenLossy",
                "notifications": false,
            },
            "chart": {
                "window_secs": 300,
                "y_max_ms": 125.0,
                "low_threshold_ms": 100.0,
                "high_threshold_ms": 1000.0,
                "buckets": [{ "worst_rtt_ms": null, "lost": true, "tone": "bad" }],
            },
            "session": {
                "sent": 4, "replied": 3, "lost": 1,
                "loss_percent": 25.0, "average_ms": 30.0, "fastest_ms": 20.0, "slowest_ms": 40.0,
            },
            "all_time": zeros,
        });
        assert_eq!(serde_json::to_value(snapshot()).unwrap(), expected);
    }

    fn command(text: &str) -> Result<Command, serde_json::Error> {
        serde_json::from_str(text)
    }

    #[test]
    fn commands_are_read() {
        assert_eq!(command(r#"{"type":"reset_session"}"#).unwrap(), Command::ResetSession);
        assert_eq!(command(r#"{"type":"reset_all_time"}"#).unwrap(), Command::ResetAllTime);
        assert_eq!(command(r#"{"type":"quit"}"#).unwrap(), Command::Quit);
    }

    #[test]
    fn set_config_changes_only_what_it_names() {
        let apply = |text: &str| {
            let Ok(Command::SetConfig(change)) = command(text) else { panic!("{text}") };
            let mut config = Config::default();
            change.apply_to(&mut config);
            config
        };
        assert_eq!(apply(r#"{"type":"set_config"}"#), Config::default());
        assert_eq!(
            apply(r#"{"type":"set_config","hostname":" ::1 ","ping_interval_secs":90}"#),
            Config {
                hostname: Hostname::parse("::1").unwrap(),
                ping_interval: PingInterval::MAX,
                ..Config::default()
            }
        );
        assert_eq!(
            apply(
                r#"{"type":"set_config","slow_ping_threshold_ms":250,"ping_timeout_secs":2.5,
                    "loss_mode":"off","notifications":true}"#
            ),
            Config {
                slow_ping_threshold_ms: 250.0.try_into().unwrap(),
                ping_timeout: 2.5.try_into().unwrap(),
                loss_mode: LossMode::Off,
                notifications: true,
                ..Config::default()
            }
        );
        assert_eq!(apply(r#"{"type":"set_config","hostname":"  "}"#), Config::default());
    }

    #[test]
    fn commands_outside_the_schema_are_refused() {
        for text in [
            r#"{"type":"restart"}"#,
            r#"{"hostname":"::1"}"#,
            r#"{"type":"set_config","host":"::1"}"#,
            r#"{"type":"set_config","ping_timeout_secs":0}"#,
            r#"{"type":"set_config","slow_ping_threshold_ms":-5}"#,
            r#"{"type":"set_config","slow_ping_threshold_ms":1.5e308}"#,
            r#"{"type":"set_config","ping_timeout_secs":1e9}"#,
            r#"{"type":"set_config","loss_mode":"sometimes"}"#,
            r#"{"type":"set_config","ping_interval_secs":"5"}"#,
            r#"{"type":"reset_all_time","hostname":"example.org"}"#,
            r#"{"type":"reset_session","extra":1}"#,
            r#"{"type":"quit","force":true}"#,
            "quit",
        ] {
            assert!(command(text).is_err(), "{text}");
        }
    }

    #[test]
    fn waybar_gets_the_title_tone_and_status() {
        let output = serde_json::to_value(WaybarOutput::from(&snapshot())).unwrap();
        let expected = json!({
            "text": "48ms (4%)",
            "tooltip": "Latest Ping Time: 48ms\nRecent Packet Loss: 4%",
            "class": "good",
            "alt": "up",
            "percentage": 75,
        });
        assert_eq!(output, expected);
    }

    #[test]
    fn waybar_shows_no_quality_while_down_or_connecting() {
        let down = Snapshot { status: WatchdogStatus::Down, score: Some(0.75), ..snapshot() };
        assert_eq!(WaybarOutput::from(&down).percentage, 0);
        let connecting = Snapshot { status: WatchdogStatus::Starting, score: None, ..snapshot() };
        assert_eq!(WaybarOutput::from(&connecting).percentage, 0);
        let lossy = Snapshot { score: Some(-2.5), ..snapshot() };
        assert_eq!(WaybarOutput::from(&lossy).percentage, 0);
    }

    #[test]
    fn waybar_texts_are_escaped_markup() {
        let down = Snapshot { tooltip: "Can’t find host “<a&b>”".into(), ..snapshot() };
        assert_eq!(WaybarOutput::from(&down).tooltip, "Can’t find host “&lt;a&amp;b&gt;”");
    }
}
