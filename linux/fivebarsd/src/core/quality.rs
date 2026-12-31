use super::Seconds;
use super::interval::PingInterval;

#[derive(Debug, Clone, PartialEq)]
pub struct PendingPing {
    pub id: u64,
    pub sent: Seconds,
    pub reply: Option<Seconds>,
    pub lost: bool,
}

impl PendingPing {
    pub fn new(id: u64, sent: Seconds) -> Self {
        PendingPing { id, sent, reply: None, lost: false }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScoringConfig {
    /// Round-trip time at or below which a ping scores a perfect 1.
    pub low_threshold: Seconds,
    /// Round-trip time at which a ping scores 0.
    pub high_threshold: Seconds,
    /// A ping slower than this (or never answered) counts as lost.
    pub timeout: Seconds,
    /// Pings older than this drop out of the window.
    pub average_over: Seconds,
}

impl ScoringConfig {
    pub const MINIMUM_WINDOW: Seconds = 30.0;
    pub const MINIMUM_PINGS_IN_WINDOW: f64 = 10.0;
    pub const THRESHOLD_SPAN_MS: f64 = 900.0;

    pub fn original(slow_ping_threshold_ms: f64, timeout: Seconds, interval: PingInterval) -> Self {
        ScoringConfig {
            low_threshold: slow_ping_threshold_ms / 1000.0,
            high_threshold: (slow_ping_threshold_ms + Self::THRESHOLD_SPAN_MS) / 1000.0,
            timeout,
            average_over: Self::averaging_window(interval),
        }
    }

    pub fn averaging_window(interval: PingInterval) -> Seconds {
        Self::MINIMUM_WINDOW.max(Self::MINIMUM_PINGS_IN_WINDOW * interval.seconds())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    /// Recency-weighted quality, or `None` when no ping in the window can be scored yet.
    pub score: Option<f64>,
    /// Lost pings as a percentage of the pings in the window.
    pub loss_percent: f64,
    pub newly_lost: Vec<u64>,
}

pub enum QualityScorer {}

impl QualityScorer {
    pub const LOST_SCORE: f64 = -2.5;
    pub const RECENCY_WEIGHT: f64 = 1.2;
    pub const LEVELS: u8 = 5;

    /// Drops the pings that left the window, marks the ones that timed out and scores the rest.
    pub fn evaluate(pending: &mut Vec<PendingPing>, now: Seconds, config: &ScoringConfig) -> Evaluation {
        pending.retain(|ping| now - ping.sent <= config.average_over);

        let range = config.high_threshold - config.low_threshold;
        let mut scores = Vec::with_capacity(pending.len());
        let mut lost_count = 0;
        let mut newly_lost = Vec::new();

        for ping in pending.iter_mut() {
            let age = now - ping.sent;
            let rtt = match ping.reply {
                Some(reply) => reply - ping.sent,
                None if age < config.high_threshold => continue,
                None => age,
            };

            if rtt > config.timeout {
                lost_count += 1;
                if !ping.lost {
                    ping.lost = true;
                    newly_lost.push(ping.id);
                }
                scores.push(Self::LOST_SCORE);
            } else if rtt <= config.low_threshold {
                scores.push(1.0);
            } else {
                scores.push((1.0 - (rtt - config.low_threshold) / range).max(Self::LOST_SCORE));
            }
        }

        let loss_percent =
            if pending.is_empty() { 0.0 } else { f64::from(lost_count) / pending.len() as f64 * 100.0 };
        Evaluation { score: Self::weighted_average(&scores), loss_percent, newly_lost }
    }

    fn weighted_average(scores: &[f64]) -> Option<f64> {
        if scores.is_empty() {
            return None;
        }
        let mut weight = 1.0;
        let mut total = 0.0;
        let mut total_weight = 0.0;
        for score in scores {
            total += score * weight;
            total_weight += weight;
            weight *= Self::RECENCY_WEIGHT;
        }
        Some((total / total_weight).clamp(Self::LOST_SCORE, 1.0))
    }

    pub fn bars(score: f64) -> u8 {
        let level = (score.clamp(0.0, 1.0) * f64::from(Self::LEVELS)).floor() as u8;
        level.min(Self::LEVELS - 1) + 1
    }
}
