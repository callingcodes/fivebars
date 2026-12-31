use std::fmt;

use serde::{Deserialize, Serialize};

use crate::core::Seconds;
use crate::core::interval::PingInterval;
use crate::core::quality::ScoringConfig;
use crate::core::title::LossMode;
use crate::core::watchdog::WatchdogConfig;

/// The host to ping: trimmed and never blank.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hostname(String);

impl Hostname {
    pub fn parse(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| Hostname(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Hostname {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A finite number above 0 and within safe chart and timer bounds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "f64")]
pub struct Positive(f64);

impl Positive {
    pub const MAX: f64 = 1_000_000.0;

    pub fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Positive {
    type Error = &'static str;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        if value.is_finite() && value > 0.0 && value <= Self::MAX {
            Ok(Positive(value))
        } else {
            Err("must be a number above 0 and at most 1000000")
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub hostname: Hostname,
    pub ping_interval: PingInterval,
    pub slow_ping_threshold_ms: Positive,
    pub ping_timeout: Positive,
    pub loss_mode: LossMode,
    pub notifications: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            hostname: Hostname("1.1.1.1".into()),
            ping_interval: PingInterval::default(),
            slow_ping_threshold_ms: Positive(100.0),
            ping_timeout: Positive(4.0),
            loss_mode: LossMode::default(),
            notifications: false,
        }
    }
}

impl Config {
    pub fn scoring(&self) -> ScoringConfig {
        ScoringConfig::original(self.slow_ping_threshold_ms.get(), self.timeout(), self.ping_interval)
    }

    pub fn watchdog(&self) -> WatchdogConfig {
        WatchdogConfig::original(self.timeout(), self.ping_interval)
    }

    pub fn timeout(&self) -> Seconds {
        self.ping_timeout.get()
    }

    pub fn high_threshold_ms(&self) -> f64 {
        self.slow_ping_threshold_ms.get() + ScoringConfig::THRESHOLD_SPAN_MS
    }
}
