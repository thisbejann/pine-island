//! LRCLIB (https://lrclib.net/docs): the exact match first, else the closest duration
//! within ±2 s, unless most uploads of that length contradict its timing.

use island_core::{LookupRequest, Lyrics, LyricsOutcome, LyricsSource};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::time::Duration;

/// Longest a recorded duration may differ from the track's and still be the same recording.
const DURATION_TOLERANCE_SECS: f64 = 2.0;
/// Two uploads can be compared when they share this many lines...
const MIN_SHARED_LINES: usize = 3;
/// ...and time the song alike when half or more of those start within this of each other.
const SAME_TIMING: Duration = Duration::from_secs(1);

/// Bounds on one lookup.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The whole request, connect to last byte, so a slow drip cannot hold a thread.
    pub request_timeout: Duration,
    pub connect_timeout: Duration,
    /// Response body size cap. Search answers carry up to 20 songs' lyrics.
    pub max_body_bytes: u64,
    /// Longest synced lyrics text taken from a response.
    pub max_lrc_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            request_timeout: Duration::from_secs(8),
            connect_timeout: Duration::from_secs(4),
            max_body_bytes: 4 << 20,
            max_lrc_bytes: island_core::MAX_LRC_BYTES,
        }
    }
}

pub struct LrcLib {
    base: String,
    agent: ureq::Agent,
    limits: Limits,
}

/// How one request ended, short of an answer we can use.
enum Failure {
    /// The service or the network let us down: the lookup says nothing about the track.
    Unreachable,
}

impl LrcLib {
    /// `base` is the service root, e.g. `https://lrclib.net`.
    pub fn new(base: &str, user_agent: &str, limits: Limits) -> LrcLib {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .user_agent(user_agent)
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::NativeTls)
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
            .http_status_as_error(false)
            .max_redirects(2)
            .timeout_global(Some(limits.request_timeout))
            .timeout_connect(Some(limits.connect_timeout))
            .build()
            .into();
        LrcLib {
            base: base.trim_end_matches('/').to_string(),
            agent,
            limits,
        }
    }

    /// The public service, identified as pine-island and nothing more.
    pub fn public() -> LrcLib {
        LrcLib::new(
            "https://lrclib.net",
            "pine-island (https://github.com/thisbejann/pine-island)",
            Limits::default(),
        )
    }

    /// GET `path?query`: `Ok(None)` for a 404, a JSON value for a 200, `Failure` otherwise.
    fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Option<Value>, Failure> {
        let mut request = self.agent.get(format!("{}{}", self.base, path));
        for (k, v) in query {
            request = request.query(k, v);
        }
        let mut response = request.call().map_err(|_| Failure::Unreachable)?;
        match response.status().as_u16() {
            404 => Ok(None),
            200 => {
                let mut body = String::new();
                response
                    .body_mut()
                    .as_reader()
                    .take(self.limits.max_body_bytes + 1)
                    .read_to_string(&mut body)
                    .map_err(|_| Failure::Unreachable)?;
                if body.len() as u64 > self.limits.max_body_bytes {
                    return Err(Failure::Unreachable);
                }
                serde_json::from_str(&body)
                    .map(Some)
                    .map_err(|_| Failure::Unreachable)
            }
            _ => Err(Failure::Unreachable),
        }
    }

    /// Synced lyrics of a record, when it has usable ones.
    fn synced(&self, record: &Value) -> Option<String> {
        let lrc = record.get("syncedLyrics")?.as_str()?;
        (!lrc.trim().is_empty() && lrc.len() <= self.limits.max_lrc_bytes).then(|| lrc.to_string())
    }

    /// Plain lyrics of a record, when it has usable ones.
    fn plain(&self, record: &Value) -> Option<String> {
        let text = record.get("plainLyrics")?.as_str()?;
        (!text.trim().is_empty() && text.len() <= self.limits.max_lrc_bytes)
            .then(|| text.to_string())
    }

    /// Synced lyrics if any record has them; failing that, the plain words of the
    /// closest recording; failing that, nothing.
    ///
    /// Uploads with the right length can still carry another recording's timing (an
    /// album cut's lines under a longer video's length), the exact match included. So
    /// the exact match and the first search that finds synced lyrics are pooled; see
    /// [`agreed`] for which one wins.
    fn lookup(&self, request: &LookupRequest) -> Result<LyricsOutcome, Failure> {
        let mut plain: Option<String> = None;
        let want = request.key.duration_secs as f64;
        let near = |record: &Value| {
            record
                .get("duration")
                .and_then(Value::as_f64)
                .filter(|d| (d - want).abs() <= DURATION_TOLERANCE_SECS)
        };
        let names = names(&request.key.title, &request.key.artist);

        // 1. The exact match: title, artist, album and duration together.
        let mut exact: Option<Candidate> = None;
        for (i, (title, artist)) in names.iter().enumerate() {
            let mut query = vec![
                ("track_name", title.clone()),
                ("artist_name", artist.clone()),
                ("duration", request.key.duration_secs.to_string()),
            ];
            if let (0, Some(album)) = (i, &request.album) {
                query.push(("album_name", album.clone()));
            }
            if let Some(record) = self.get("/api/get", &query)? {
                if let Some(duration) = near(&record) {
                    exact = self.candidate(&record, duration);
                    if exact.is_some() {
                        break;
                    }
                    plain = plain.or_else(|| self.plain(&record));
                }
            }
        }

        // 2. A search, for the other uploads of the same length.
        let mut searches: Vec<Vec<(&str, String)>> = names
            .iter()
            .map(|(title, artist)| {
                vec![
                    ("track_name", title.clone()),
                    ("artist_name", artist.clone()),
                ]
            })
            .collect();
        let free = format!("{} {}", request.key.artist, request.key.title);
        searches.push(vec![("q", free.trim().to_string())]);
        let mut found: Vec<Candidate> = Vec::new();
        for query in searches {
            let records = match self.get("/api/search", &query) {
                Ok(Some(Value::Array(records))) => records,
                Ok(_) => continue,
                // The exact match still stands when the search lets us down.
                Err(_) if exact.is_some() => break,
                Err(failure) => return Err(failure),
            };
            found = records
                .iter()
                .filter_map(|r| self.candidate(r, near(r)?))
                .collect();
            if !found.is_empty() {
                break;
            }
            if plain.is_none() {
                plain = records
                    .iter()
                    .filter_map(|r| Some((near(r)?, self.plain(r)?)))
                    .min_by(|a, b| (a.0 - want).abs().total_cmp(&(b.0 - want).abs()))
                    .map(|(_, text)| text);
            }
        }
        found.sort_by(|a, b| {
            (a.duration - want)
                .abs()
                .total_cmp(&(b.duration - want).abs())
        });
        let mut pool: Vec<Candidate> = Vec::new();
        for c in exact.into_iter().chain(found) {
            // The exact match comes back from the search too: one upload, one vote.
            if c.id.is_none() || !pool.iter().any(|p| p.id == c.id) {
                pool.push(c);
            }
        }
        if let Some(lrc) = agreed(pool) {
            return Ok(LyricsOutcome::Found(lrc));
        }
        Ok(plain.map_or(LyricsOutcome::NotFound, LyricsOutcome::Plain))
    }

    /// A record with usable synced lyrics, as one vote on the song's timing.
    fn candidate(&self, record: &Value, duration: f64) -> Option<Candidate> {
        let lrc = self.synced(record)?;
        let mut stamps = HashMap::new();
        for line in Lyrics::parse(&lrc, None)?.lines() {
            let words = words(&line.text);
            if !words.is_empty() {
                stamps.entry(words).or_insert(line.at);
            }
        }
        Some(Candidate {
            id: record.get("id").and_then(Value::as_u64),
            duration,
            lrc,
            stamps,
        })
    }
}

/// One upload's synced lyrics, and when each distinct line first starts in them.
struct Candidate {
    id: Option<u64>,
    duration: f64,
    lrc: String,
    stamps: HashMap<String, Duration>,
}

impl Candidate {
    /// Whether both time the song alike: `None` when they share too few lines to tell
    /// (other words, another script), else whether the median start gap is small.
    fn agrees(&self, other: &Candidate) -> Option<bool> {
        let mut gaps: Vec<Duration> = self
            .stamps
            .iter()
            .filter_map(|(words, at)| Some(at.abs_diff(*other.stamps.get(words)?)))
            .collect();
        if gaps.len() < MIN_SHARED_LINES {
            return None;
        }
        gaps.sort_unstable();
        // Half or more within: the lower middle of an even count.
        Some(gaps[(gaps.len() - 1) / 2] <= SAME_TIMING)
    }
}

/// The first upload (the exact match, else the closest length), unless more uploads
/// contradict its timing than back it (itself included) and one of those contradicting
/// it is backed by more uploads than it is: then that one, the earliest on a tie.
fn agreed(pool: Vec<Candidate>) -> Option<String> {
    let first = pool.first()?;
    let backing = |c: &Candidate| {
        1 + pool
            .iter()
            .filter(|o| !std::ptr::eq(*o, c) && c.agrees(o) == Some(true))
            .count()
    };
    let contra: Vec<&Candidate> = pool
        .iter()
        .filter(|o| first.agrees(o) == Some(false))
        .collect();
    let mut pick = first;
    let mut most = backing(first);
    if contra.len() > most {
        for c in contra {
            let backers = backing(c);
            if backers > most {
                (pick, most) = (c, backers);
            }
        }
    }
    Some(pick.lrc.clone())
}

/// A line as words only: letters and digits, lowercased, so spacing and marks that
/// differ between uploads do not make the same line two lines.
fn words(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The (title, artist) pairs worth asking for: as given, and, for a "Artist - Title"
/// video title, as split.
fn names(title: &str, artist: &str) -> Vec<(String, String)> {
    let mut out = vec![(title.to_string(), artist.to_string())];
    if let Some((left, right)) = title.split_once(" - ") {
        let (left, right) = (left.trim(), right.trim());
        if !left.is_empty() && !right.is_empty() {
            out.push((right.to_string(), left.to_string()));
        }
    }
    out
}

impl LyricsSource for LrcLib {
    fn fetch(&self, request: &LookupRequest) -> LyricsOutcome {
        self.lookup(request).unwrap_or(LyricsOutcome::Failed)
    }
}
