use serde::{Deserialize, Serialize};

use super::Seconds;

/// Whole seconds between pings, always 1 to 60.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "f64")]
pub struct PingInterval(u8);

impl PingInterval {
    pub const MIN: PingInterval = PingInterval(1);
    pub const MAX: PingInterval = PingInterval(60);

    /// Rounds to whole seconds and clamps. NaN falls back to the default.
    pub fn clamped(seconds: f64) -> Self {
        if seconds.is_nan() {
            return Self::default();
        }
        PingInterval(seconds.round().clamp(f64::from(Self::MIN.0), f64::from(Self::MAX.0)) as u8)
    }

    /// Typed text, clamped, or `None` when it is not a number.
    pub fn parse(text: &str) -> Option<Self> {
        text.trim().parse().ok().map(Self::clamped)
    }

    pub fn get(self) -> u8 {
        self.0
    }

    pub fn seconds(self) -> Seconds {
        f64::from(self.0)
    }
}

impl Default for PingInterval {
    fn default() -> Self {
        Self::MIN
    }
}

impl From<f64> for PingInterval {
    fn from(seconds: f64) -> Self {
        Self::clamped(seconds)
    }
}
