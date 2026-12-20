//! A disk cache in front of any [`LyricsSource`]: one small JSON file per track.
//! Found lyrics are kept until the way lyrics are picked changes; "not found" answers
//! expire after 24 hours; failures are never stored. Every disk problem degrades to
//! "not cached".

use island_core::{LookupRequest, LyricsOutcome, LyricsSource, TrackKey};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// How long a "no synced lyrics" answer is trusted.
const MISS_TTL_SECS: u64 = 24 * 60 * 60;
/// Which rule picked the lyrics among LRCLIB's uploads. Found lyrics picked by an older
/// rule are looked up again: 2 stopped trusting an exact match that most uploads of
/// the same length contradict (#19).
const PICK_RULE_VERSION: u64 = 2;
/// Cache files bigger than this are corrupt or foreign.
const MAX_FILE_BYTES: u64 = 2 << 20;

pub struct Cached<S> {
    inner: S,
    dir: PathBuf,
    /// Wall-clock seconds since the Unix epoch.
    now: Arc<dyn Fn() -> u64 + Send + Sync>,
}

impl<S: LyricsSource> Cached<S> {
    pub fn new(inner: S, dir: PathBuf) -> Self {
        Self::with_clock(inner, dir, Arc::new(unix_now))
    }

    pub fn with_clock(inner: S, dir: PathBuf, now: Arc<dyn Fn() -> u64 + Send + Sync>) -> Self {
        Cached { inner, dir, now }
    }

    fn path(&self, key: &TrackKey) -> PathBuf {
        self.dir
            .join(format!("{:016x}.json", fnv1a(&identity(key))))
    }

    /// What the cache holds for `key`, and whether it is still to be trusted as is:
    /// `false` for found lyrics picked by an older rule.
    fn load(&self, key: &TrackKey) -> Option<(LyricsOutcome, bool)> {
        let path = self.path(key);
        if std::fs::metadata(&path).ok()?.len() > MAX_FILE_BYTES {
            return None;
        }
        let entry: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        if entry.get("key")?.as_str()? != identity(key) {
            return None;
        }
        match entry.get("lrc")? {
            Value::String(lrc) if !lrc.is_empty() => {
                let current = entry.get("pick").and_then(Value::as_u64) == Some(PICK_RULE_VERSION);
                Some((LyricsOutcome::Found(lrc.clone()), current))
            }
            Value::Null => {
                let at = entry.get("at")?.as_u64()?;
                let now = (self.now)();
                // A stamp from the future is not to be trusted either.
                if !(at <= now && now - at < MISS_TTL_SECS) {
                    return None;
                }
                // Plain words are a miss for synced lyrics: asked again after a day.
                match entry.get("plain") {
                    Some(Value::String(text)) if !text.is_empty() => {
                        Some((LyricsOutcome::Plain(text.clone()), true))
                    }
                    _ => Some((LyricsOutcome::NotFound, true)),
                }
            }
            _ => None,
        }
    }

    fn store(&self, key: &TrackKey, outcome: &LyricsOutcome) {
        let (lrc, plain) = match outcome {
            LyricsOutcome::Found(lrc) => (json!(lrc), Value::Null),
            LyricsOutcome::Plain(text) => (Value::Null, json!(text)),
            LyricsOutcome::NotFound => (Value::Null, Value::Null),
            LyricsOutcome::Failed => return,
        };
        let entry = json!({
            "key": identity(key), "at": (self.now)(), "pick": PICK_RULE_VERSION, "lrc": lrc, "plain": plain,
        });
        let _ = std::fs::create_dir_all(&self.dir);
        // Write beside, then rename: a crash leaves the old file or none, never half a file.
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let tmp = self.dir.join(format!(
            ".{}-{}.tmp",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        if std::fs::write(&tmp, entry.to_string()).is_err()
            || std::fs::rename(&tmp, self.path(key)).is_err()
        {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

impl<S: LyricsSource> LyricsSource for Cached<S> {
    fn fetch(&self, request: &LookupRequest) -> LyricsOutcome {
        let stale = match self.load(&request.key) {
            Some((hit, true)) => return hit,
            Some((old, false)) => Some(old),
            None => None,
        };
        match (self.inner.fetch(request), stale) {
            // Offline: the old pick still beats no lyrics, and stays to be redone later.
            (LyricsOutcome::Failed, Some(old)) => old,
            (outcome, _) => {
                self.store(&request.key, &outcome);
                outcome
            }
        }
    }
}

fn identity(key: &TrackKey) -> String {
    format!("{}\n{}\n{}", key.title, key.artist, key.duration_secs)
}

/// A stable hash for file names (std's hashers change between releases).
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
