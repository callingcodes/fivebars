use serde::Serialize;

use super::Seconds;
use super::interval::PingInterval;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WatchdogStatus {
    Starting,
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchdogAction {
    RestartPinger,
    /// The start has been resolving for too long: stop that pinger and forget its lookup.
    StartTimedOut,
    AnnounceDown,
    AnnounceUp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WatchdogConfig {
    pub reply_timeout: Seconds,
    pub max_silence: Seconds,
    pub grace: Seconds,
    pub retry_delay: Seconds,
    pub min_restart_interval: Seconds,
    pub max_restart_interval: Seconds,
    pub resolution_timeout: Seconds,
}

impl WatchdogConfig {
    pub fn original(timeout: Seconds, interval: PingInterval) -> Self {
        let interval = interval.seconds();
        let missed = (4.0 * interval).min(60.0).max(2.0 * interval);
        let reply_timeout = timeout + missed;
        WatchdogConfig {
            reply_timeout,
            max_silence: reply_timeout + 12.0,
            grace: 10.0,
            retry_delay: 2.0,
            min_restart_interval: 2.0,
            max_restart_interval: interval.max(15.0),
            resolution_timeout: 10.0,
        }
    }
}

/// Decides when the connection is up or down, when to restart the pinger, and which alerts to post.
///
/// Pure state machine: the caller feeds it timestamped events and performs the returned actions.
/// - Silence is measured from the last real reply, or from the start of the episode (launch, wake,
///   host change), never from a pinger restart, so restarts cannot postpone detection.
/// - Once pinging has started, `reply_timeout` without a reply declares the connection down.
///   Whatever happens (slow DNS, path churn), `max_silence` without a reply does too.
/// - A start that is still resolving is never restarted, unless it has been resolving for
///   `resolution_timeout`: then it is abandoned (`StartTimedOut`) and handled as a failed start.
/// - Restarts are spaced by at least `min_restart_interval`. While down they back off from
///   `reply_timeout` to `max_restart_interval`, counted from when the last start finished, so a
///   socket opened by a slow lookup always gets a full window to hear a reply.
/// - During `grace` after an episode start or a network change, a failed start is retried after
///   `retry_delay` instead of declaring the connection down.
/// - "Down" is announced once per outage, only if alerts are on and a reply has been seen for this
///   host. "Up" is announced only after an announced "Down", and only if alerts are still on.
#[derive(Debug, Clone)]
pub struct ConnectionWatchdog {
    pub config: WatchdogConfig,
    pub alerts_enabled: bool,
    status: WatchdogStatus,
    is_resolving: bool,
    last_reply_at: Option<Seconds>,
    episode_start: Seconds,
    pinging_since: Option<Seconds>,
    grace_until: Seconds,
    confirmed: bool,
    down_announced: bool,
    restart_due: Option<Seconds>,
    last_restart: Option<Seconds>,
    restart_backoff: Seconds,
}

impl ConnectionWatchdog {
    pub fn new(config: WatchdogConfig, now: Seconds) -> Self {
        ConnectionWatchdog {
            alerts_enabled: false,
            status: WatchdogStatus::Starting,
            is_resolving: false,
            last_reply_at: None,
            episode_start: now,
            pinging_since: None,
            grace_until: now + config.grace,
            confirmed: false,
            down_announced: false,
            restart_due: None,
            last_restart: None,
            restart_backoff: config.reply_timeout,
            config,
        }
    }

    pub fn status(&self) -> WatchdogStatus {
        self.status
    }

    pub fn is_resolving(&self) -> bool {
        self.is_resolving
    }

    /// Starts a new episode: at launch, after wake, or for a new host (`new_host` forgets that the
    /// connection was ever confirmed). The caller has stopped the pinger. It restarts after `delay`.
    #[must_use]
    pub fn reset(&mut self, now: Seconds, restart_after: Seconds, new_host: bool) -> Vec<WatchdogAction> {
        self.status = WatchdogStatus::Starting;
        self.is_resolving = false;
        self.episode_start = now;
        self.pinging_since = None;
        self.grace_until = now + self.config.grace;
        self.last_restart = None;
        self.restart_due = Some(now + restart_after);
        self.restart_backoff = self.config.reply_timeout;
        if new_host {
            self.last_reply_at = None;
            self.confirmed = false;
            self.down_announced = false;
        }
        self.tick(now)
    }

    pub fn pinging_started(&mut self, now: Seconds) {
        self.is_resolving = false;
        self.last_restart = Some(now);
        self.pinging_since.get_or_insert(now);
    }

    #[must_use]
    pub fn start_failed(&mut self, now: Seconds) -> Vec<WatchdogAction> {
        self.is_resolving = false;
        self.last_restart = Some(now);
        if now < self.grace_until && self.status != WatchdogStatus::Down {
            self.restart_no_later_than(now + self.config.retry_delay);
            return Vec::new();
        }
        Vec::from_iter(self.declare_down())
    }

    #[must_use]
    pub fn reply_received(&mut self, now: Seconds) -> Vec<WatchdogAction> {
        self.last_reply_at = Some(now);
        self.confirmed = true;
        self.restart_backoff = self.config.reply_timeout;
        if self.status == WatchdogStatus::Down {
            self.restart_due = None;
        }
        self.status = WatchdogStatus::Up;
        let was_announced = std::mem::take(&mut self.down_announced);
        if was_announced && self.alerts_enabled { vec![WatchdogAction::AnnounceUp] } else { Vec::new() }
    }

    #[must_use]
    pub fn network_changed(&mut self, now: Seconds) -> Vec<WatchdogAction> {
        self.grace_until = self.grace_until.max(now + self.config.grace);
        let earliest = self.last_restart.map_or(now, |at| at + self.config.min_restart_interval);
        self.restart_no_later_than(earliest.max(now));
        self.tick(now)
    }

    /// Called every housekeeping second.
    #[must_use]
    pub fn tick(&mut self, now: Seconds) -> Vec<WatchdogAction> {
        let mut actions = Vec::new();
        if self.is_resolving && self.last_restart.is_some_and(|at| now - at >= self.config.resolution_timeout)
        {
            actions.push(WatchdogAction::StartTimedOut);
            actions.extend(self.start_failed(now));
        }

        if self.status != WatchdogStatus::Down {
            let last_sign = self.last_reply_at.map_or(self.episode_start, |at| at.max(self.episode_start));
            let pings_unanswered = self
                .pinging_since
                .is_some_and(|since| now - since.max(last_sign) > self.config.reply_timeout);
            if pings_unanswered || now - last_sign > self.config.max_silence {
                actions.extend(self.declare_down());
            }
        }

        if self.status == WatchdogStatus::Down && self.restart_due.is_none() && !self.is_resolving {
            self.restart_due = Some(self.last_restart.unwrap_or(now) + self.restart_backoff);
        }
        if !self.is_resolving && self.restart_due.is_some_and(|due| now >= due) {
            match self.last_restart {
                Some(at) if now - at < self.config.min_restart_interval => {
                    self.restart_due = Some(at + self.config.min_restart_interval);
                }
                _ => {
                    actions.push(WatchdogAction::RestartPinger);
                    self.is_resolving = true;
                    self.last_restart = Some(now);
                    self.restart_due = None;
                    if self.status == WatchdogStatus::Down {
                        self.restart_backoff =
                            (self.restart_backoff * 2.0).min(self.config.max_restart_interval);
                    }
                }
            }
        }
        actions
    }

    fn restart_no_later_than(&mut self, at: Seconds) {
        self.restart_due = Some(self.restart_due.map_or(at, |due| due.min(at)));
    }

    fn declare_down(&mut self) -> Option<WatchdogAction> {
        if self.status == WatchdogStatus::Down {
            return None;
        }
        self.status = WatchdogStatus::Down;
        self.restart_backoff = self.config.reply_timeout;
        if !self.confirmed || !self.alerts_enabled || self.down_announced {
            return None;
        }
        self.down_announced = true;
        Some(WatchdogAction::AnnounceDown)
    }
}
