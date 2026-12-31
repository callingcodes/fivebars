use serde::Serialize;

use super::Seconds;
use super::interval::PingInterval;

pub const WINDOW: Seconds = 300.0;
pub const BAR_COUNT: usize = 36;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum QualityTone {
    Neutral,
    Good,
    Warn,
    Bad,
}

pub enum LatencyPalette {}

impl LatencyPalette {
    pub fn tone(rtt_ms: f64, low_threshold_ms: f64, high_threshold_ms: f64) -> QualityTone {
        if rtt_ms <= low_threshold_ms {
            QualityTone::Good
        } else if rtt_ms <= (low_threshold_ms + high_threshold_ms) / 2.0 {
            QualityTone::Warn
        } else {
            QualityTone::Bad
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub id: u64,
    pub sent_unix_secs: Seconds,
    pub rtt_ms: Option<f64>,
    pub lost: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bucket {
    pub worst_rtt_ms: Option<f64>,
    pub lost: bool,
}

impl Bucket {
    pub fn tone(&self, low_threshold_ms: f64, high_threshold_ms: f64) -> QualityTone {
        match self.worst_rtt_ms {
            _ if self.lost => QualityTone::Bad,
            Some(rtt) => LatencyPalette::tone(rtt, low_threshold_ms, high_threshold_ms),
            None => QualityTone::Neutral,
        }
    }
}

/// Groups the samples in equal time buckets, oldest first. Buckets are aligned to the clock, not to
/// the last ping, so bars don't shuffle every second: only the newest one grows. Pings sparser than
/// a bucket get one bucket each.
pub fn buckets<'a>(
    samples: impl IntoIterator<Item = &'a Sample>,
    now_unix_secs: Seconds,
    interval: PingInterval,
) -> Vec<Bucket> {
    let span = (WINDOW / BAR_COUNT as f64).max(interval.seconds());
    let count = ((WINDOW / span).round() as usize).clamp(1, BAR_COUNT);
    let slot = |at: Seconds| (at / span).floor() as i64;
    let oldest = slot(now_unix_secs) - (count as i64 - 1);

    let mut buckets = vec![Bucket::default(); count];
    for sample in samples {
        let position = usize::try_from(slot(sample.sent_unix_secs) - oldest).ok();
        let Some(bucket) = position.and_then(|index| buckets.get_mut(index)) else { continue };
        if let Some(rtt) = sample.rtt_ms {
            bucket.worst_rtt_ms = Some(bucket.worst_rtt_ms.map_or(rtt, |worst| worst.max(rtt)));
        } else if sample.lost {
            bucket.lost = true;
        }
    }
    buckets
}

/// The top of the y-axis follows typical latency, not the worst spike, so a few slow pings don't
/// flatten normal traffic into a sliver. The threshold line is kept in view while it is within
/// reach of the data.
pub fn scale_max(buckets: &[Bucket], low_threshold_ms: f64) -> f64 {
    let mut rtts: Vec<f64> = buckets.iter().filter_map(|bucket| bucket.worst_rtt_ms).collect();
    if rtts.is_empty() {
        return nice_ceil(low_threshold_ms * 1.5);
    }
    rtts.sort_by(f64::total_cmp);
    let p95 = rtts[((rtts.len() as f64 * 0.95) as usize).min(rtts.len() - 1)];
    let mut top = (p95 * 1.25).max(20.0);
    if low_threshold_ms <= p95 * 3.0 {
        top = top.max(low_threshold_ms * 1.25);
    }
    nice_ceil(top)
}

fn nice_ceil(value: f64) -> f64 {
    let step = [10.0, 25.0, 50.0, 100.0, 250.0, 500.0]
        .into_iter()
        .find(|step| value <= step * 10.0)
        .unwrap_or(1000.0);
    (value / step).ceil() * step
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(sent_unix_secs: Seconds, rtt_ms: Option<f64>, lost: bool) -> Sample {
        Sample { id: 0, sent_unix_secs, rtt_ms, lost }
    }

    fn bars(rtts: &[f64]) -> Vec<Bucket> {
        rtts.iter().map(|rtt| Bucket { worst_rtt_ms: Some(*rtt), lost: false }).collect()
    }

    #[test]
    fn five_minutes_fill_36_buckets_oldest_first() {
        let samples = [sample(0.0, Some(11.0), false), sample(299.0, Some(22.0), false)];
        let buckets = buckets(&samples, 299.0, PingInterval::MIN);
        assert_eq!(buckets.len(), 36);
        assert_eq!(buckets[0].worst_rtt_ms, Some(11.0));
        assert_eq!(buckets[35].worst_rtt_ms, Some(22.0));
        assert!(buckets[1..35].iter().all(|bucket| *bucket == Bucket::default()));
    }

    #[test]
    fn a_bucket_keeps_its_slowest_reply_and_any_loss() {
        let samples = [
            sample(1001.0, Some(20.0), false),
            sample(1002.0, Some(80.0), false),
            sample(1003.0, Some(30.0), false),
            sample(1004.0, None, true),
            sample(1005.0, None, false),
        ];
        let newest = buckets(&samples, 1006.0, PingInterval::MIN).pop().unwrap();
        assert_eq!(newest, Bucket { worst_rtt_ms: Some(80.0), lost: true });
    }

    #[test]
    fn a_late_reply_is_shown_as_slow_rather_than_lost() {
        let samples = [sample(1001.0, Some(5000.0), true)];
        let newest = buckets(&samples, 1006.0, PingInterval::MIN).pop().unwrap();
        assert_eq!(newest, Bucket { worst_rtt_ms: Some(5000.0), lost: false });
    }

    #[test]
    fn bars_stay_put_until_the_clock_reaches_the_next_bucket() {
        let samples = [sample(1001.0, Some(20.0), false)];
        let at = |now| buckets(&samples, now, PingInterval::MIN);
        assert_eq!(at(1001.0), at(1008.0));
        assert_eq!(at(1008.0)[35].worst_rtt_ms, Some(20.0));
        assert_eq!(at(1009.0)[34].worst_rtt_ms, Some(20.0));
    }

    #[test]
    fn samples_outside_the_window_are_left_out() {
        let samples = [sample(600.0, Some(20.0), false), sample(1100.0, Some(20.0), false)];
        let buckets = buckets(&samples, 1000.0, PingInterval::MIN);
        assert!(buckets.iter().all(|bucket| *bucket == Bucket::default()));
    }

    #[test]
    fn pings_sparser_than_a_bucket_get_one_each() {
        for (interval, expected) in [(8.0, 36), (10.0, 30), (30.0, 10), (60.0, 5)] {
            assert_eq!(buckets(&[], 1000.0, PingInterval::clamped(interval)).len(), expected, "{interval} s");
        }
    }

    #[test]
    fn the_axis_covers_the_threshold_until_replies_arrive() {
        assert_eq!(scale_max(&[], 100.0), 150.0);
        assert_eq!(scale_max(&[Bucket { worst_rtt_ms: None, lost: true }], 100.0), 150.0);
    }

    #[test]
    fn the_axis_drops_a_threshold_out_of_reach_of_the_data() {
        assert_eq!(scale_max(&bars(&[5.0]), 100.0), 20.0);
        assert_eq!(scale_max(&bars(&[40.0]), 100.0), 125.0);
    }

    #[test]
    fn the_axis_ignores_a_lone_spike() {
        let mut rtts = vec![40.0; 35];
        rtts.push(3000.0);
        assert_eq!(scale_max(&bars(&rtts), 100.0), 125.0);
    }

    #[test]
    fn the_axis_tops_out_on_round_numbers() {
        for (rtt, expected) in
            [(100.0, 125.0), (300.0, 400.0), (1000.0, 1250.0), (3000.0, 4000.0), (5000.0, 7000.0)]
        {
            assert_eq!(scale_max(&bars(&[rtt]), 1.0), expected, "{rtt} ms");
        }
    }

    #[test]
    fn tones_follow_the_scoring_bands() {
        let tone = |rtt| Bucket { worst_rtt_ms: rtt, lost: false }.tone(100.0, 1000.0);
        assert_eq!(tone(Some(100.0)), QualityTone::Good);
        assert_eq!(tone(Some(100.1)), QualityTone::Warn);
        assert_eq!(tone(Some(550.0)), QualityTone::Warn);
        assert_eq!(tone(Some(550.1)), QualityTone::Bad);
        assert_eq!(tone(None), QualityTone::Neutral);
        assert_eq!(Bucket { worst_rtt_ms: Some(5.0), lost: true }.tone(100.0, 1000.0), QualityTone::Bad);
    }
}
