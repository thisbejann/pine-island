//! A fake media source wired the way the real app wires the media adapter: it holds a
//! clone of the Feed, pushes events from its own thread-agnostic API, and the test
//! plays the UI thread by pumping the Island.
#![allow(dead_code)]

use island_core::*;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// A clock the test moves by hand.
#[derive(Default)]
pub struct FakeClock(AtomicU64);

impl FakeClock {
    pub fn advance(&self, by: Duration) {
        self.0.fetch_add(by.as_millis() as u64, Ordering::SeqCst);
    }
    pub fn rewind(&self, by: Duration) {
        self.0.fetch_sub(by.as_millis() as u64, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        Duration::from_millis(self.0.load(Ordering::SeqCst))
    }
}

pub struct Harness {
    pub island: Island,
    pub clock: Arc<FakeClock>,
    pub media: FakeMedia,
    feed: Feed,
    wakes: Arc<AtomicUsize>,
}

#[derive(Clone)]
pub struct FakeMedia {
    feed: Feed,
}

pub fn id(s: &str) -> SessionId {
    SessionId(s.into())
}

pub fn cover(edge: u32) -> Cover {
    Cover::new(edge, vec![200; (edge * edge * 4) as usize]).unwrap()
}

impl Harness {
    pub fn new() -> Self {
        Self::build(Arc::new(FakeClock::default()))
    }

    /// An Island whose font puts `chars` characters on a line.
    pub fn wrapping(chars: usize) -> Self {
        let mut h = Self::new();
        h.island =
            Island::with_clock(h.clock.clone()).with_measure(std::rc::Rc::new(CharsPerLine(chars)));
        h
    }

    fn build(clock: Arc<FakeClock>) -> Self {
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = wakes.clone();
        let feed = Feed::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        Harness {
            island: Island::with_clock(clock.clone()),
            clock,
            media: FakeMedia { feed: feed.clone() },
            feed,
            wakes,
        }
    }

    /// The UI thread's side: runs when the feed woke it.
    pub fn pump(&mut self) -> Vec<Command> {
        self.island.pump(&self.feed)
    }

    pub fn wakes(&self) -> usize {
        self.wakes.load(Ordering::SeqCst)
    }
}

impl FakeMedia {
    pub fn session(&self, app: &str) {
        self.feed.push(Event::SessionChanged(Some(id(app))));
    }
    pub fn no_session(&self) {
        self.feed.push(Event::SessionChanged(None));
    }
    pub fn props(
        &self,
        app: &str,
        title: Option<&str>,
        artist: Option<&str>,
        cover: Option<Cover>,
    ) {
        self.feed.push(Event::Properties {
            session: id(app),
            title: title.map(Into::into),
            artist: artist.map(Into::into),
            album: None,
            cover,
        });
    }
    pub fn state(&self, app: &str, state: Playback) {
        self.feed.push(Event::Playback {
            session: id(app),
            state,
        });
    }
    pub fn fullscreen(&self, on: bool) {
        self.feed.push(Event::Fullscreen(on));
    }
    /// A window on the Bar's monitor is (or is no longer) maximized.
    pub fn maximized(&self, on: bool) {
        self.feed.push(Event::Maximized(on));
    }
    /// A session starts playing a track, in the order the real adapter reports it.
    pub fn play(&self, app: &str, title: &str, artist: &str) {
        self.session(app);
        self.props(app, Some(title), Some(artist), None);
        self.state(app, Playback::Playing);
    }
}

pub fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

pub fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

impl FakeMedia {
    /// The player reports where the song is.
    pub fn timeline(&self, app: &str, position: Duration, duration: Option<Duration>, rate: f64) {
        self.feed.push(Event::Timeline {
            session: id(app),
            position,
            stamped_ago: None,
            duration,
            rate,
        });
    }
    /// A click on the window, queued behind whatever the sources pushed before it.
    pub fn click(&self, at: (f32, f32)) {
        self.feed.push(Event::Click { x: at.0, y: at.1 });
    }
    /// A lookup finished (what the lyrics adapter pushes).
    pub fn lyrics(&self, key: &TrackKey, outcome: LyricsOutcome) {
        self.feed.push(Event::Lyrics {
            key: key.clone(),
            outcome,
        });
    }
}

/// A 200-second track with four lines: 10 s, 20 s, 30 s and a gap at 40 s.
pub const LRC: &str =
    "[ar:Someone]\n[00:10.00]First line\n[00:20.50]Second line\n[00:30.00]Third line\n[00:40.00]\n";

pub fn key(title: &str, artist: &str, secs: u32) -> TrackKey {
    TrackKey {
        title: title.into(),
        artist: artist.into(),
        duration_secs: secs,
    }
}

impl Harness {
    /// Starts "Song — Artist" (200 s) at `position`, pumps, and answers its lookup with `lrc`.
    pub fn play_with_lyrics(&mut self, position: Duration, lrc: &str) -> TrackKey {
        self.media.play("app", "Song", "Artist");
        self.media.timeline("app", position, Some(secs(200)), 1.0);
        let commands = self.pump();
        let k = key("Song", "Artist", 200);
        assert!(
            commands
                .iter()
                .any(|c| matches!(c, Command::Lookup(r) if r.key == k)),
            "{commands:?}"
        );
        self.media.lyrics(&k, LyricsOutcome::Found(lrc.into()));
        self.pump();
        k
    }

    pub fn text(&self) -> &str {
        &self.island.view().text
    }
}

// ---- the Player ----

use island_core::player::{self, Hit, PlayerLyrics, PlayerView, RectF};

pub fn centre(r: RectF) -> (f32, f32) {
    r.centre()
}

impl Harness {
    /// A click at a point of the window, in DIPs.
    pub fn click(&mut self, at: (f32, f32)) -> Vec<Command> {
        self.island.handle(Event::Click { x: at.0, y: at.1 })
    }

    /// A click on the Island, as the user would make it.
    pub fn click_island(&mut self) -> Vec<Command> {
        self.click((100.0, 16.0))
    }

    /// Lets the morph run to its end, frame by frame as the window's timer would.
    pub fn finish_morph(&mut self) {
        for _ in 0..100 {
            if !self.island.animating() {
                return;
            }
            self.clock.advance(player::FRAME);
            self.island.tick();
        }
        panic!("the morph never ended");
    }

    /// Opens the Player and waits for it to be fully open.
    pub fn open_player(&mut self) {
        self.click_island();
        self.finish_morph();
        assert_eq!(self.island.view().morph, 1.0);
    }

    pub fn player(&self) -> &PlayerView {
        self.island
            .view()
            .player
            .as_ref()
            .expect("the Player is shown")
    }

    /// Plays "Song — Artist" (200 s) with `lrc` as its lyrics, from `position`, Player open.
    pub fn open_with_lyrics(&mut self, position: Duration, lrc: &str) {
        self.play_with_lyrics(position, lrc);
        self.open_player();
    }

    /// The slot of the lyrics list showing `text`.
    pub fn slot_of(&self, text: &str) -> usize {
        let PlayerLyrics::Synced(rows) = &self.player().lyrics else {
            panic!("no synced rows: {:?}", self.player().lyrics);
        };
        rows.iter()
            .position(|r| r.as_ref().is_some_and(|r| r.text == text))
            .unwrap_or_else(|| panic!("{text:?} is not on screen: {rows:?}"))
    }
}

/// Where a seek bar click at `fraction` of the bar lands.
pub fn seek_bar_at(fraction: f32) -> (f32, f32) {
    (
        player::SEEK_TRACK.x + player::SEEK_TRACK.w * fraction,
        player::SEEK_HIT.centre().1,
    )
}

pub fn hit(at: (f32, f32)) -> Hit {
    player::hit(at.0, at.1)
}

/// A font with one width for every character: a text takes as many lines as its length
/// fills lines of `.0` characters.
pub struct CharsPerLine(pub usize);

impl player::Measure for CharsPerLine {
    fn lines(&self, text: &str, _: player::LyricStyle) -> usize {
        text.chars().count().div_ceil(self.0).max(1)
    }
}
