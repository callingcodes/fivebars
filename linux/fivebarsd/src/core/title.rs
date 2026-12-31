use serde::{Deserialize, Serialize};

use super::Seconds;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LossMode {
    Off,
    #[default]
    WhenLossy,
    Always,
}

/// Opens as soon as its condition holds and closes only once the condition has been false for
/// `hold_seconds`, so a brief change doesn't make the title and its neighbours flap.
#[derive(Debug, Clone, PartialEq)]
pub struct HoldGate {
    hold_seconds: Seconds,
    last_active_at: Option<Seconds>,
}

impl HoldGate {
    pub fn loss_suffix() -> Self {
        HoldGate { hold_seconds: 10.0, last_active_at: None }
    }

    pub fn two_digit_loss() -> Self {
        HoldGate { hold_seconds: 30.0, last_active_at: None }
    }

    pub fn hold_seconds(&self) -> Seconds {
        self.hold_seconds
    }

    pub fn update(&mut self, active: bool, now: Seconds) -> bool {
        if active {
            self.last_active_at = Some(now);
        } else {
            self.last_active_at = self.last_active_at.filter(|at| now - at < self.hold_seconds);
        }
        self.last_active_at.is_some()
    }
}

/// The bar text, kept to one fixed width: the ping is always 4 characters, "48ms" below 100 ms and
/// "0.1s" to "9.9s" from there up.
pub enum MenuBarTitle {}

impl MenuBarTitle {
    pub const FAILED: &str = "Failed";
    pub const WAITING: &str = "…";

    pub fn format_ping(milliseconds: f64) -> String {
        let ms = milliseconds.max(0.0);
        if ms.round() < 100.0 {
            return format!("{}ms", ms.round());
        }
        let tenths = (ms / 100.0).round().clamp(1.0, 99.0) as u8;
        format!("{}.{}s", tenths / 10, tenths % 10)
    }

    pub fn format_title(ping_ms: f64, loss_percent: Option<f64>) -> String {
        let suffix = loss_percent.map(|loss| format!(" ({}%)", Self::displayed_loss(loss)));
        Self::format_ping(ping_ms) + &suffix.unwrap_or_default()
    }

    /// The loss as the suffix shows it. It tops out at 99 %: a whole window without a reply has
    /// already declared the connection down, which shows "Failed" instead.
    pub fn displayed_loss(percent: f64) -> u8 {
        percent.clamp(0.0, 99.0).round() as u8
    }

    pub fn shows_loss(mode: LossMode, gate_open: bool) -> bool {
        match mode {
            LossMode::Off => false,
            LossMode::WhenLossy => gate_open,
            LossMode::Always => true,
        }
    }

    /// Every shape the title can take at its widest, for measuring the width to reserve.
    /// `loss_digits` is `None` without the suffix, else the digits to make room for (1 or 2).
    pub fn widest_candidates(loss_digits: Option<u8>) -> Vec<String> {
        let suffix = loss_digits.map(|digits| format!(" ({}%)", "8".repeat(digits.clamp(1, 2).into())));
        let suffix = suffix.unwrap_or_default();
        vec![format!("88ms{suffix}"), format!("8.8s{suffix}"), Self::FAILED.into(), Self::WAITING.into()]
    }
}
