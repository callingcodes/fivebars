use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Ping statistics for one host. Serialized with the keys of the macOS app's stats.json.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatCounter {
    pub sent: u64,
    pub replied: u64,
    pub lost: u64,
    pub average_ms: f64,
    pub fastest_ms: f64,
    pub slowest_ms: f64,
}

impl StatCounter {
    pub fn is_empty(&self) -> bool {
        self.sent == 0 && self.replied == 0 && self.lost == 0
    }

    pub fn loss_percent(&self) -> f64 {
        if self.sent == 0 {
            return 0.0;
        }
        (self.lost as f64 / self.sent as f64 * 100.0).min(100.0)
    }

    pub fn merge(&mut self, delta: &StatCounter) {
        self.sent = self.sent.saturating_add(delta.sent);
        self.lost = self.lost.saturating_add(delta.lost);
        if delta.replied > 0 {
            let previous = self.replied;
            let total = previous.saturating_add(delta.replied);
            self.average_ms =
                (self.average_ms * previous as f64 + delta.average_ms * delta.replied as f64) / total as f64;
            self.fastest_ms =
                if previous == 0 { delta.fastest_ms } else { self.fastest_ms.min(delta.fastest_ms) };
            self.slowest_ms = self.slowest_ms.max(delta.slowest_ms);
            self.replied = total;
        }
    }

    fn add_response(&mut self, ms: f64) {
        self.replied += 1;
        self.slowest_ms = self.slowest_ms.max(ms);
        if self.fastest_ms == 0.0 || ms < self.fastest_ms {
            self.fastest_ms = ms;
        }
        self.average_ms += (ms - self.average_ms) / self.replied as f64;
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Booking {
    session_epoch: u64,
    site_epoch: u64,
}

/// Session and all-time counters for one host.
///
/// A reply or a loss only counts when its send counted, and only in a counter that has not been
/// reset since: resetting with pings in flight cannot push losses above 100 %.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PingLedger {
    session: StatCounter,
    site: StatCounter,
    unsaved: StatCounter,
    session_epoch: u64,
    site_epoch: u64,
    bookings: HashMap<u64, Booking>,
}

impl PingLedger {
    pub fn new(site: StatCounter) -> Self {
        PingLedger { site, ..Default::default() }
    }

    pub fn session(&self) -> &StatCounter {
        &self.session
    }

    pub fn site(&self) -> &StatCounter {
        &self.site
    }

    pub fn unsaved(&self) -> &StatCounter {
        &self.unsaved
    }

    pub fn sent(&mut self, id: u64, counted: bool) {
        if !counted {
            return;
        }
        self.session.sent += 1;
        self.site.sent += 1;
        self.unsaved.sent += 1;
        let booking = Booking { session_epoch: self.session_epoch, site_epoch: self.site_epoch };
        self.bookings.insert(id, booking);
    }

    /// A reply slower than the timeout counts as a loss: it may arrive before the ping is marked lost.
    pub fn replied(&mut self, id: u64, ms: f64, within_timeout: bool) {
        if within_timeout {
            self.settle(id, |counter| counter.add_response(ms));
        } else {
            self.lost(id);
        }
    }

    pub fn lost(&mut self, id: u64) {
        self.settle(id, |counter| counter.lost += 1);
    }

    pub fn reset_session(&mut self) {
        self.session = StatCounter::default();
        self.session_epoch += 1;
    }

    pub fn reset_site(&mut self, counter: StatCounter) {
        self.site = counter;
        self.unsaved = StatCounter::default();
        self.site_epoch += 1;
    }

    pub fn mark_saved(&mut self, merged: StatCounter) {
        self.site = merged;
        self.unsaved = StatCounter::default();
    }

    pub fn retain(&mut self, is_tracked: impl Fn(u64) -> bool) {
        self.bookings.retain(|id, _| is_tracked(*id));
    }

    fn settle(&mut self, id: u64, book: impl Fn(&mut StatCounter)) {
        let Some(booking) = self.bookings.remove(&id) else { return };
        if booking.session_epoch == self.session_epoch {
            book(&mut self.session);
        }
        if booking.site_epoch == self.site_epoch {
            book(&mut self.site);
            book(&mut self.unsaved);
        }
    }
}
