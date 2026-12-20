//! A scripted media session for tests and screenshots (`--fake-media`): it plays a track
//! the way the real adapter reports one, obeys the Player's controls the way a real
//! player would, and can log them so a test sees what reached the session.

use crate::media::Control;
use island_core::{Event, Feed, LookupRequest, LyricsOutcome, LyricsSource, Playback, SessionId};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct FakeSession {
    feed: Feed,
    id: SessionId,
    duration: Option<Duration>,
    /// Position at `since`, or now if paused.
    base: Duration,
    since: Instant,
    playing: bool,
    log: Option<PathBuf>,
}

impl FakeSession {
    /// `spec` is `"Title|Artist"`, `"Title|Artist|paused"` or `"none"`.
    pub fn start(
        feed: &Feed,
        spec: &str,
        duration: Option<Duration>,
        log: Option<PathBuf>,
    ) -> Option<FakeSession> {
        if spec == "none" {
            feed.push(Event::SessionChanged(None));
            return None;
        }
        let mut parts = spec.split('|');
        let id = SessionId("fake".into());
        feed.push(Event::SessionChanged(Some(id.clone())));
        feed.push(Event::Properties {
            session: id.clone(),
            title: parts.next().map(Into::into),
            artist: parts.next().map(Into::into),
            album: None,
            cover: None,
        });
        let playing = parts.next() != Some("paused");
        let fake = FakeSession {
            feed: feed.clone(),
            id,
            duration,
            base: Duration::ZERO,
            since: Instant::now(),
            playing,
            log,
        };
        fake.report();
        Some(fake)
    }

    fn position(&self) -> Duration {
        let moved = if self.playing {
            self.since.elapsed()
        } else {
            Duration::ZERO
        };
        let p = self.base + moved;
        self.duration.map_or(p, |d| p.min(d))
    }

    /// What the adapter would push: the timeline (when the track has a length) and the state.
    fn report(&self) {
        if self.duration.is_some() {
            self.feed.push(Event::Timeline {
                session: self.id.clone(),
                position: self.position(),
                stamped_ago: None,
                duration: self.duration,
                rate: 1.0,
            });
        }
        self.feed.push(Event::Playback {
            session: self.id.clone(),
            state: if self.playing {
                Playback::Playing
            } else {
                Playback::Paused
            },
        });
    }

    pub fn control(&mut self, control: Control) {
        if let Some(path) = &self.log {
            let line = match control {
                Control::Seek(to) => format!("seek {:.3}", to.as_secs_f64()),
                Control::PlayPause => "playpause".into(),
                Control::Next => "next".into(),
                Control::Previous => "previous".into(),
            };
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = writeln!(f, "{line}");
            }
        }
        match control {
            Control::Seek(to) => {
                self.base = self.duration.map_or(to, |d| to.min(d));
                self.since = Instant::now();
            }
            Control::PlayPause => {
                self.base = self.position();
                self.since = Instant::now();
                self.playing = !self.playing;
            }
            Control::Next | Control::Previous => {}
        }
        self.report();
    }
}

/// Lyrics for `--fake-lyrics`: a file of LRC, `plain:` and a file of words, or `none`.
pub struct FakeLyrics(pub LyricsOutcome);

impl FakeLyrics {
    pub fn from_spec(spec: &str) -> FakeLyrics {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        FakeLyrics(match spec {
            "none" => LyricsOutcome::NotFound,
            s => match s.strip_prefix("plain:") {
                Some(path) => LyricsOutcome::Plain(read(path)),
                None => LyricsOutcome::Found(read(s)),
            },
        })
    }
}

impl LyricsSource for FakeLyrics {
    fn fetch(&self, _: &LookupRequest) -> LyricsOutcome {
        self.0.clone()
    }
}
