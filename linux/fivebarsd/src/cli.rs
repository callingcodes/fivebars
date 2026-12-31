use std::ffi::OsString;
use std::path::PathBuf;

use crate::config::{Config, Hostname, Positive};
use crate::core::interval::PingInterval;
use crate::core::title::LossMode;

pub const USAGE: &str = "\
Usage: fivebarsd [OPTIONS]

Pings a host and writes the connection quality to stdout, one JSON object per line.

  --host <HOST>            Host to ping [default: 1.1.1.1]
  --interval <1..60>       Seconds between pings [default: 1]
  --slow-threshold <MS>    Pings slower than this lower the quality [default: 100]
  --timeout <SECS>         Pings slower than this are lost [default: 4]
  --loss-mode <MODE>       Packet loss in the title: off, whenLossy or always [default: whenLossy]
  --notifications          Notify when the connection goes down and comes back
  --format <FORMAT>        ndjson or waybar [default: ndjson]
  --stats-path <PATH>      All-time statistics file [default: $XDG_STATE_HOME/fivebars/stats.json]
  --no-stats               Neither read nor write all-time statistics
  --version                Print the version
  --help                   Print this help

Reads one JSON command per line on stdin: set_config, reset_session, reset_all_time or quit.
The ndjson format also quits when stdin closes.
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Ndjson,
    Waybar,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StatsLocation {
    Default,
    At(PathBuf),
    Nowhere,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub config: Config,
    pub format: Format,
    pub stats: StatsLocation,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Invocation {
    Run(Options),
    PrintVersion,
    PrintHelp,
}

/// Reads the arguments that follow the program name, as `--flag value` or `--flag=value`.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Invocation, String> {
    let mut options =
        Options { config: Config::default(), format: Format::Ndjson, stats: StatsLocation::Default };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = text(arg)?;
        let (flag, inline_value) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(OsString::from(value))),
            None => (arg.as_str(), None),
        };
        let has_inline_value = inline_value.is_some();
        let value = || inline_value.or_else(|| args.next()).ok_or(format!("{flag} needs a value"));
        let config = &mut options.config;
        match flag {
            "--host" => config.hostname = parsed(flag, value()?, Hostname::parse)?,
            "--interval" => config.ping_interval = parsed(flag, value()?, PingInterval::parse)?,
            "--slow-threshold" => config.slow_ping_threshold_ms = parsed(flag, value()?, positive)?,
            "--timeout" => config.ping_timeout = parsed(flag, value()?, positive)?,
            "--loss-mode" => config.loss_mode = parsed(flag, value()?, loss_mode)?,
            "--format" => options.format = parsed(flag, value()?, format)?,
            "--stats-path" => options.stats = StatsLocation::At(value()?.into()),
            _ if has_inline_value => return Err(format!("unknown option {arg}")),
            "--notifications" => config.notifications = true,
            "--no-stats" => options.stats = StatsLocation::Nowhere,
            "--version" => return Ok(Invocation::PrintVersion),
            "--help" | "-h" => return Ok(Invocation::PrintHelp),
            _ => return Err(format!("unknown option {arg}")),
        }
    }
    Ok(Invocation::Run(options))
}

fn text(arg: OsString) -> Result<String, String> {
    arg.into_string().map_err(|arg| format!("{} is not valid UTF-8", arg.display()))
}

fn parsed<T>(flag: &str, value: OsString, parse: impl Fn(&str) -> Option<T>) -> Result<T, String> {
    let value = text(value)?;
    parse(&value).ok_or(format!("invalid value for {flag}: {value:?}"))
}

fn positive(text: &str) -> Option<Positive> {
    text.trim().parse::<f64>().ok()?.try_into().ok()
}

fn loss_mode(text: &str) -> Option<LossMode> {
    match text {
        "off" => Some(LossMode::Off),
        "whenLossy" => Some(LossMode::WhenLossy),
        "always" => Some(LossMode::Always),
        _ => None,
    }
}

fn format(text: &str) -> Option<Format> {
    match text {
        "ndjson" => Some(Format::Ndjson),
        "waybar" => Some(Format::Waybar),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(line: &str) -> Result<Options, String> {
        match parse(line.split_whitespace().map(OsString::from))? {
            Invocation::Run(options) => Ok(options),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn defaults_match_the_macos_app() {
        let options = run("").unwrap();
        assert_eq!(options.config.hostname.as_str(), "1.1.1.1");
        assert_eq!(options.config.ping_interval.get(), 1);
        assert_eq!(options.config.slow_ping_threshold_ms.get(), 100.0);
        assert_eq!(options.config.ping_timeout.get(), 4.0);
        assert_eq!(options.config.loss_mode, LossMode::WhenLossy);
        assert!(!options.config.notifications);
        assert_eq!((options.format, options.stats), (Format::Ndjson, StatsLocation::Default));
    }

    #[test]
    fn every_option_is_read() {
        let options =
            run("--host example.com --interval 5 --slow-threshold=250 --timeout 2.5 --loss-mode always \
             --notifications --format waybar --stats-path=/tmp/a=b.json")
            .unwrap();
        assert_eq!(options.config.hostname.as_str(), "example.com");
        assert_eq!(options.config.ping_interval.get(), 5);
        assert_eq!(options.config.slow_ping_threshold_ms.get(), 250.0);
        assert_eq!(options.config.ping_timeout.get(), 2.5);
        assert_eq!(options.config.loss_mode, LossMode::Always);
        assert!(options.config.notifications);
        assert_eq!(options.format, Format::Waybar);
        assert_eq!(options.stats, StatsLocation::At("/tmp/a=b.json".into()));
        assert_eq!(run("--no-stats").unwrap().stats, StatsLocation::Nowhere);
    }

    #[test]
    fn the_interval_is_clamped_like_the_setting() {
        assert_eq!(run("--interval 0").unwrap().config.ping_interval.get(), 1);
        assert_eq!(run("--interval 90").unwrap().config.ping_interval.get(), 60);
    }

    #[test]
    fn version_and_help_win_over_running() {
        assert_eq!(parse(["--no-stats", "--version"].map(OsString::from)), Ok(Invocation::PrintVersion));
        assert_eq!(parse(["--help"].map(OsString::from)), Ok(Invocation::PrintHelp));
    }

    #[test]
    fn mistakes_are_refused() {
        for line in [
            "--host",
            "--host=",
            "--interval fast",
            "--slow-threshold 0",
            "--slow-threshold 1.5e308",
            "--timeout -1",
            "--timeout inf",
            "--timeout 1e9",
            "--loss-mode sometimes",
            "--format xml",
            "--notifications=yes",
            "--verbose",
            "1.1.1.1",
        ] {
            assert!(run(line).is_err(), "{line}");
        }
    }
}
