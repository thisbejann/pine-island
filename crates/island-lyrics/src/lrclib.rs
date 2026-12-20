//! LRCLIB (https://lrclib.net/docs): exact match first, then a search for the closest
//! duration within ±2 s.

use island_core::{LookupRequest, LyricsOutcome, LyricsSource};
use serde_json::Value;
use std::io::Read;
use std::time::Duration;

/// Longest a recorded duration may differ from the track's and still be the same recording.
const DURATION_TOLERANCE_SECS: f64 = 2.0;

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
                if near(&record).is_some() {
                    if let Some(lrc) = self.synced(&record) {
                        return Ok(LyricsOutcome::Found(lrc));
                    }
                    plain = plain.or_else(|| self.plain(&record));
                }
            }
        }

        // 2. A search, taking the closest duration within the tolerance.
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
        for query in searches {
            let Some(Value::Array(records)) = self.get("/api/search", &query)? else {
                continue;
            };
            let best = records
                .iter()
                .filter_map(|r| Some((near(r)?, self.synced(r)?)))
                .min_by(|a, b| {
                    let (da, db) = ((a.0 - want).abs(), (b.0 - want).abs());
                    da.total_cmp(&db)
                });
            if let Some((_, lrc)) = best {
                return Ok(LyricsOutcome::Found(lrc));
            }
            if plain.is_none() {
                plain = records
                    .iter()
                    .filter_map(|r| Some((near(r)?, self.plain(r)?)))
                    .min_by(|a, b| (a.0 - want).abs().total_cmp(&(b.0 - want).abs()))
                    .map(|(_, text)| text);
            }
        }
        Ok(plain.map_or(LyricsOutcome::NotFound, LyricsOutcome::Plain))
    }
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
        self.lookup(request)
            .unwrap_or(LyricsOutcome::Failed)
    }
}
