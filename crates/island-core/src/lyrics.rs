//! What the Island asks of a lyrics source, and what it gets back. The source (network,
//! disk cache) is an adapter behind [`LyricsSource`]; the core only sees these types.

/// The identity of a track for lyrics: cleaned title and artist plus its length.
/// Two tracks with the same key share their lyrics, and a lookup is made once per key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TrackKey {
    pub title: String,
    pub artist: String,
    pub duration_secs: u32,
}

/// A lookup the Island wants made. `key` comes back with the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LookupRequest {
    pub key: TrackKey,
    pub album: Option<String>,
}

/// What a source found for a [`LookupRequest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LyricsOutcome {
    /// Synced lyrics in LRC format.
    Found(String),
    /// The source has no synced lyrics, but it has the words: plain text, one line per line.
    Plain(String),
    /// The source answered: it has no lyrics for this track.
    NotFound,
    /// The source could not answer (offline, down, garbled). Not cached anywhere.
    Failed,
}

/// Looks lyrics up. Called from a worker thread, never from the UI thread.
pub trait LyricsSource: Send + Sync {
    fn fetch(&self, request: &LookupRequest) -> LyricsOutcome;
}
