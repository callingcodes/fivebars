use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process;

use crate::core::stats::StatCounter;

pub struct StatsStore {
    path: PathBuf,
}

impl StatsStore {
    pub fn new(path: PathBuf) -> Self {
        StatsStore { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The saved counter of `host`, empty when there is none or the file cannot be read.
    pub fn counter(&self, host: &str) -> StatCounter {
        if !self.path.exists() {
            return StatCounter::default();
        }
        let _lock = self.lock().ok();
        self.load_or_recover().unwrap_or_default().remove(host).unwrap_or_default()
    }

    /// Merges `delta` into `host`'s saved counter on disk while preserving concurrent updates to
    /// the same host and other hosts. Returns the merged counter for `host`.
    pub fn merge(&self, host: &str, delta: &StatCounter) -> io::Result<StatCounter> {
        let _lock = self.lock()?;
        let mut stats = self.load_or_recover()?;
        let entry = stats.entry(host.to_owned()).or_default();
        entry.merge(delta);
        let merged = entry.clone();
        stats.retain(|_, counter| !counter.is_empty());
        self.write_atomic(&stats)?;
        Ok(merged)
    }

    /// Removes `host` from the saved counters on disk.
    pub fn clear(&self, host: &str) -> io::Result<()> {
        let _lock = self.lock()?;
        let mut stats = self.load_or_recover()?;
        stats.remove(host);
        self.write_atomic(&stats)
    }

    fn write_atomic(&self, stats: &BTreeMap<String, StatCounter>) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let temporary = self.sibling(&format!(".{}.tmp", process::id()));
        fs::write(&temporary, serde_json::to_vec_pretty(stats)?)?;
        fs::rename(&temporary, &self.path)
    }

    fn load_or_recover(&self) -> io::Result<BTreeMap<String, StatCounter>> {
        let data = match fs::read(&self.path) {
            Ok(data) => data,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(error) => return Err(error),
        };
        match serde_json::from_slice(&data) {
            Ok(stats) => Ok(stats),
            Err(error) => {
                let backup = self.sibling(".corrupt");
                let _ = fs::rename(&self.path, &backup);
                eprintln!(
                    "fivebarsd: {} was damaged and moved to {}: {error}",
                    self.path.display(),
                    backup.display()
                );
                Ok(BTreeMap::new())
            }
        }
    }

    fn lock(&self) -> io::Result<FileLock> {
        let folder =
            self.path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(folder)?;
        let dir = File::open(folder)?;
        loop {
            let status = unsafe { libc::flock(dir.as_raw_fd(), libc::LOCK_EX) };
            if status == 0 {
                return Ok(FileLock(dir));
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }

    fn sibling(&self, suffix: &str) -> PathBuf {
        let mut path: OsString = self.path.clone().into_os_string();
        path.push(suffix);
        PathBuf::from(path)
    }
}

struct FileLock(File);

impl Drop for FileLock {
    fn drop(&mut self) {
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

/// `$XDG_STATE_HOME/fivebars/stats.json`, or under `$HOME/.local/state` when that is unset or
/// relative, which the XDG specification says to ignore.
pub fn default_path(xdg_state_home: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let state = xdg_state_home
        .filter(|path| path.is_absolute())
        .or_else(|| home.map(|home| home.join(".local/state")))?;
    Some(state.join("fivebars/stats.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestStore {
        store: StatsStore,
        folder: PathBuf,
    }

    impl TestStore {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("fivebarsd-{name}-{}", process::id()));
            let _ = fs::remove_dir_all(&folder);
            TestStore { store: StatsStore::new(folder.join("state/stats.json")), folder }
        }
    }

    impl Drop for TestStore {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    fn counter(sent: u64) -> StatCounter {
        StatCounter { sent, replied: 2, lost: 1, average_ms: 30.5, fastest_ms: 20.0, slowest_ms: 41.0 }
    }

    #[test]
    fn counters_survive_a_round_trip() {
        let test = TestStore::new("round-trip");
        assert_eq!(test.store.merge("1.1.1.1", &counter(3)).unwrap(), counter(3));
        assert_eq!(test.store.merge("example.com", &counter(5)).unwrap(), counter(5));
        assert_eq!(test.store.counter("1.1.1.1"), counter(3));
        assert_eq!(test.store.counter("example.com"), counter(5));
        assert_eq!(test.store.counter("unknown"), StatCounter::default());
        let files: Vec<_> = fs::read_dir(test.store.path().parent().unwrap()).unwrap().collect();
        assert_eq!(files.len(), 1, "no temporary or lock file is left");
    }

    #[test]
    fn concurrent_merges_combine_same_host_counters() {
        let test = TestStore::new("concurrent-merge");
        let first =
            StatCounter { sent: 2, replied: 2, lost: 0, average_ms: 10.0, fastest_ms: 8.0, slowest_ms: 12.0 };
        let second = StatCounter {
            sent: 3,
            replied: 1,
            lost: 2,
            average_ms: 25.0,
            fastest_ms: 25.0,
            slowest_ms: 25.0,
        };
        test.store.merge("1.1.1.1", &first).unwrap();
        let merged = test.store.merge("1.1.1.1", &second).unwrap();
        assert_eq!(merged.sent, 5);
        assert_eq!(merged.replied, 3);
        assert_eq!(merged.lost, 2);
        assert_eq!(merged.fastest_ms, 8.0);
        assert_eq!(merged.slowest_ms, 25.0);
        assert!((merged.average_ms - 15.0).abs() < 1e-9);
        assert_eq!(test.store.counter("1.1.1.1"), merged);
    }

    #[test]
    fn the_file_uses_the_macos_keys() {
        let test = TestStore::new("macos-keys");
        fs::create_dir_all(test.store.path().parent().unwrap()).unwrap();
        let macos = r#"{
  "1.1.1.1" : {
    "averageMs" : 30.5,
    "fastestMs" : 20,
    "lost" : 1,
    "replied" : 2,
    "sent" : 3,
    "slowestMs" : 41
  }
}"#;
        fs::write(test.store.path(), macos).unwrap();
        assert_eq!(test.store.counter("1.1.1.1"), counter(3));

        test.store.merge("1.1.1.1", &StatCounter::default()).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(test.store.path()).unwrap()).unwrap();
        let keys: Vec<_> = saved["1.1.1.1"].as_object().unwrap().keys().collect();
        assert_eq!(keys, ["averageMs", "fastestMs", "lost", "replied", "sent", "slowestMs"]);
    }

    #[test]
    fn clear_removes_its_host() {
        let test = TestStore::new("empty-host");
        test.store.merge("1.1.1.1", &counter(3)).unwrap();
        test.store.merge("example.com", &counter(5)).unwrap();
        test.store.clear("example.com").unwrap();
        let saved = fs::read_to_string(test.store.path()).unwrap();
        assert!(saved.contains("1.1.1.1") && !saved.contains("example.com"), "{saved}");
    }

    #[test]
    fn a_damaged_file_is_moved_aside_and_persistence_recovers() {
        let test = TestStore::new("damaged");
        fs::create_dir_all(test.store.path().parent().unwrap()).unwrap();
        fs::write(test.store.path(), "{ not json").unwrap();
        assert_eq!(test.store.counter("1.1.1.1"), StatCounter::default());
        assert_eq!(fs::read_to_string(test.store.sibling(".corrupt")).unwrap(), "{ not json");
        assert_eq!(test.store.merge("1.1.1.1", &counter(3)).unwrap(), counter(3));
        assert_eq!(test.store.counter("1.1.1.1"), counter(3));
    }

    #[test]
    fn the_default_path_follows_xdg() {
        let path =
            |xdg: Option<&str>, home: Option<&str>| default_path(xdg.map(Into::into), home.map(Into::into));
        assert_eq!(path(Some("/state"), Some("/home/a")), Some("/state/fivebars/stats.json".into()));
        assert_eq!(path(None, Some("/home/a")), Some("/home/a/.local/state/fivebars/stats.json".into()));
        assert_eq!(
            path(Some("relative"), Some("/home/a")),
            Some("/home/a/.local/state/fivebars/stats.json".into())
        );
        assert_eq!(path(None, None), None);
    }
}
