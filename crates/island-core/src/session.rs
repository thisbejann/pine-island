//! The Island's session logic: events in, view model and commands out. No Win32.
//!
//! The media adapter and the fullscreen watcher push [`Event`]s into a [`Feed`];
//! [`Island::pump`] drains it and says what the window must do next. This is the
//! project's single test seam: tests push the same events a real source would.

use crate::player::{self, Hit, LyricRow, LyricStyle, PlayerLyrics, PlayerView, RowState};
use crate::{
    clean_artist, clean_title, Clock, LookupRequest, Lyrics, LyricsOutcome, SystemClock, TrackKey,
    MAX_LRC_BYTES,
};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Largest cover edge the core accepts, in pixels. Bigger images are the adapter's bug.
pub const MAX_COVER_EDGE: u32 = 256;
/// Characters kept per field (title, artist) before the renderer's own ellipsis.
const MAX_FIELD_CHARS: usize = 120;
/// Shown when a session has neither title nor artist.
pub const UNKNOWN_TRACK: &str = "Unknown track";

/// Which session Windows marks as current: the owning app's id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionId(pub String);

/// What the session is doing, as Windows reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playback {
    Playing,
    Paused,
    /// Stopped or closed: nothing to show.
    Stopped,
}

/// A square cover as premultiplied BGRA pixels.
#[derive(Clone, Debug)]
pub struct Cover {
    pub edge: u32,
    pub bgra: Arc<[u8]>,
}

impl Cover {
    /// `None` when the edge is out of range or the buffer does not match it.
    pub fn new(edge: u32, bgra: Vec<u8>) -> Option<Cover> {
        if !(1..=MAX_COVER_EDGE).contains(&edge) || bgra.len() != (edge * edge * 4) as usize {
            return None;
        }
        Some(Cover {
            edge,
            bgra: bgra.into(),
        })
    }
}

/// Two covers are the same picture when they share their pixels.
impl PartialEq for Cover {
    fn eq(&self, other: &Cover) -> bool {
        self.edge == other.edge && Arc::ptr_eq(&self.bgra, &other.bgra)
    }
}

/// Something the outside world tells the Island. Events carry the session they are
/// about; one for a session that is not current is stale and ignored.
#[derive(Clone, Debug)]
pub enum Event {
    /// Windows' current session changed. `None`: there is no session.
    SessionChanged(Option<SessionId>),
    /// Title, artist and cover of a session. Missing parts are `None`.
    Properties {
        session: SessionId,
        title: Option<String>,
        artist: Option<String>,
        album: Option<String>,
        cover: Option<Cover>,
    },
    /// Where the song is, as the session reports it: `position` is the playback
    /// position when the session stamped the report, `stamped_ago` how many seconds
    /// before this event that was (negative for a stamp in the future, `None` when the
    /// report carries no stamp), `duration` the track's length when known.
    Timeline {
        session: SessionId,
        position: Duration,
        stamped_ago: Option<f64>,
        duration: Option<Duration>,
        rate: f64,
    },
    /// A lookup finished. `key` says which track it was for; if that is no longer the
    /// current track the answer is stale and ignored.
    Lyrics {
        key: TrackKey,
        outcome: LyricsOutcome,
    },
    Playback {
        session: SessionId,
        state: Playback,
    },
    /// A fullscreen app has (or no longer has) focus.
    Fullscreen(bool),
    /// A window on the Bar's monitor is (or no longer is) maximized.
    Maximized(bool),
    /// A left click on the window, `x` and `y` in DIPs from its top-left corner. On the
    /// Island it opens the Player; on the open Player it hits whatever is there.
    Click {
        x: f32,
        y: f32,
    },
    /// A click somewhere else on the desktop while the Player is open.
    OutsideClick,
    /// Esc, while the Player is open.
    Escape,
    /// The wheel over the Player: `rows` lines down (negative: up).
    Scroll {
        rows: i32,
    },
}

/// What the window must do after events were applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// The Island became visible: draw the view, then show the window.
    Show,
    Hide,
    /// The Solid strip must be on screen: a window is maximized and no fullscreen app is
    /// in front. Asked again when the strip may have lost its place (YASB restarted).
    ShowStrip,
    /// The Solid strip must go.
    HideStrip,
    /// Still visible, but the view changed: draw it again.
    Redraw,
    /// Call [`Island::tick`] after this long (whole milliseconds, at least 1). One-shot;
    /// replaces any wake-up asked for before. The next Lyric line starts then.
    Wake(Duration),
    /// Cancel the pending wake-up: nothing changes on its own until the next event.
    Sleep,
    /// Fetch lyrics for this track from the lyrics source and push the answer back as
    /// [`Event::Lyrics`]. Asked once per track.
    Lookup(LookupRequest),
    /// Move the session to this position (never past the track's end).
    Seek(Duration),
    PlayPause,
    Next,
    Previous,
}

/// What the window draws.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub visible: bool,
    /// The one line: "title — artist", or what is left of it.
    pub text: String,
    /// Paused: draw dimmed, with a play icon.
    pub paused: bool,
    /// `text` is a synced Lyric line rather than "title — artist".
    pub synced: bool,
    pub cover: Option<Cover>,
    /// How far the Island has grown into the Player: 0.0 is the Island, 1.0 the Player.
    /// Already eased; in between, the window is mid-morph.
    pub morph: f32,
    /// The Player's content, from the first frame of the morph until the last frame of
    /// the way back.
    pub player: Option<PlayerView>,
}

impl View {
    const HIDDEN: View = View {
        visible: false,
        text: String::new(),
        paused: false,
        synced: false,
        cover: None,
        morph: 0.0,
        player: None,
    };

    /// The window's size in DIPs for this frame.
    pub fn size(&self) -> (f32, f32) {
        player::size_at(self.morph)
    }
}

/// Where a song was at `at` (clock time), and how fast it moves.
struct Timeline {
    position: Duration,
    at: Duration,
    duration: Option<Duration>,
    rate: f64,
}

/// Fastest playback rate believed; anything else is a broken report.
const MAX_RATE: f64 = 16.0;
/// A report stamped longer ago than this was not kept up to date: it is taken as it
/// stands, like one stamped in the future.
const MAX_REPORT_AGE: Duration = Duration::from_secs(6 * 3600);

enum LyricState {
    /// No track to look up (no title or no length yet).
    Idle,
    Pending(TrackKey),
    Ready(TrackKey, Lyrics),
    /// Only the words, no timing: shown as scrollable text in the Player.
    Plain(TrackKey, Vec<String>),
    /// Looked up and nothing synced came back, or the lookup failed.
    Missing(TrackKey),
}

impl LyricState {
    fn key(&self) -> Option<&TrackKey> {
        match self {
            LyricState::Idle => None,
            LyricState::Pending(k)
            | LyricState::Ready(k, _)
            | LyricState::Plain(k, _)
            | LyricState::Missing(k) => Some(k),
        }
    }
}

struct Session {
    id: SessionId,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    cover: Option<Cover>,
    playback: Playback,
    timeline: Option<Timeline>,
    lyrics: LyricState,
    /// First plain-lyrics line shown in the Player.
    plain_scroll: usize,
    /// How far the user scrolled the synced list away from the current line, and the line
    /// that was current then: when the song moves on, the list follows it again.
    browse: (i64, Option<usize>),
}

impl Session {
    /// Playback position now, extrapolated from the last report and clamped to the track.
    fn position(&self, now: Duration) -> Option<Duration> {
        let t = self.timeline.as_ref()?;
        let mut pos = t.position;
        if self.playback == Playback::Playing {
            let moved = now.saturating_sub(t.at).as_secs_f64() * t.rate;
            pos = pos.saturating_add(Duration::try_from_secs_f64(moved).unwrap_or(Duration::MAX));
        }
        Some(t.duration.map_or(pos, |d| pos.min(d)))
    }

    /// Makes the timeline's anchor "now", so a change of state starts from the right place.
    fn rebase(&mut self, now: Duration) {
        if let Some(pos) = self.position(now) {
            if let Some(t) = &mut self.timeline {
                t.position = pos;
                t.at = now;
            }
        }
    }

    /// The track to look lyrics up for, once it has a title and a length.
    fn track_key(&self) -> Option<TrackKey> {
        let duration = self.timeline.as_ref()?.duration?;
        let secs = (duration.as_secs_f64().round() as u64).clamp(1, u32::MAX as u64) as u32;
        let raw_title: String = self
            .title
            .as_deref()
            .unwrap_or("")
            .chars()
            .take(512)
            .collect();
        let title = clean_title(&raw_title);
        if title.is_empty() {
            return None;
        }
        Some(TrackKey {
            title,
            artist: clean_artist(self.artist.as_deref().unwrap_or("")),
            duration_secs: secs,
        })
    }
}

/// The state machine. Own it on the UI thread; feed it through [`Island::pump`].
pub struct Island {
    session: Option<Session>,
    fullscreen: bool,
    maximized: bool,
    /// `Event::Maximized(true)` arrived while the strip was already up.
    strip_nudged: bool,
    view: View,
    clock: Arc<dyn Clock>,
    /// Absolute clock time of the wake-up the window was last told to set.
    scheduled: Option<Duration>,
    lookups: Vec<LookupRequest>,
    /// Commands events asked for (seek, transport), sent after the view's own.
    outbox: Vec<Command>,
    /// The Player is open, or is opening. Closing is `false` while it still shrinks.
    open: bool,
    /// Linear morph progress at `morph_at`; it moves towards `open` from there.
    morph_from: f32,
    morph_at: Duration,
    /// Which track the last frame showed: a click aimed at it must not land on the next.
    shown: Option<String>,
    /// How the window's font wraps lyric lines.
    measure: Rc<dyn player::Measure>,
}

impl Default for Island {
    fn default() -> Self {
        Self::new()
    }
}

impl Island {
    pub fn new() -> Self {
        Self::with_clock(Arc::new(SystemClock::new()))
    }

    /// An Island that reads time from `clock`.
    pub fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Island {
            session: None,
            fullscreen: false,
            maximized: false,
            strip_nudged: false,
            view: View::HIDDEN,
            clock,
            scheduled: None,
            lookups: Vec::new(),
            outbox: Vec::new(),
            open: false,
            morph_from: 0.0,
            morph_at: Duration::ZERO,
            shown: None,
            measure: Rc::new(player::SingleLine),
        }
    }

    /// An Island whose Player wraps lyric lines the way `measure` says.
    pub fn with_measure(mut self, measure: Rc<dyn player::Measure>) -> Self {
        self.measure = measure;
        self
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// True while a session exists, so the window knows to watch for fullscreen apps.
    pub fn has_session(&self) -> bool {
        self.session.is_some()
    }

    /// The Solid strip is on screen: a window is maximized and no fullscreen app covers it.
    pub fn strip_visible(&self) -> bool {
        self.maximized && !self.fullscreen
    }

    /// The Player is open or opening: the window wants Esc and outside clicks.
    pub fn player_open(&self) -> bool {
        self.open && self.view.visible
    }

    /// The morph is under way, so the window needs a frame soon.
    pub fn animating(&self) -> bool {
        self.view.visible && self.linear(self.clock.now()) != if self.open { 1.0 } else { 0.0 }
    }

    /// Where the morph is, 0.0 to 1.0 and not yet eased.
    fn linear(&self, now: Duration) -> f32 {
        let step = now.saturating_sub(self.morph_at).as_secs_f32() / player::MORPH.as_secs_f32();
        if self.open {
            (self.morph_from + step).min(1.0)
        } else {
            (self.morph_from - step).max(0.0)
        }
    }

    /// Turns the morph around from wherever it is.
    fn set_open(&mut self, open: bool) {
        let now = self.clock.now();
        self.morph_from = self.linear(now);
        self.morph_at = now;
        self.open = open;
    }

    /// Applies one event.
    pub fn handle(&mut self, event: Event) -> Vec<Command> {
        self.run([event])
    }

    /// Applies everything in `feed`, in order, and returns the commands that take the
    /// window from what it showed to what it must show now.
    pub fn pump(&mut self, feed: &Feed) -> Vec<Command> {
        self.run(feed.drain())
    }

    /// The wake-up set by [`Command::Wake`] fired: time has passed, the Lyric line may
    /// have changed.
    pub fn tick(&mut self) -> Vec<Command> {
        self.scheduled = None;
        self.run([])
    }

    fn run(&mut self, events: impl IntoIterator<Item = Event>) -> Vec<Command> {
        let before = self.view.clone();
        let strip_before = self.strip_visible();
        // A clock that went backwards must not freeze the song until it catches up:
        // start the position clock over from the reading we have now.
        let now = self.clock.now();
        if let Some(t) = self.session.as_mut().and_then(|s| s.timeline.as_mut()) {
            t.at = t.at.min(now);
        }
        self.morph_at = self.morph_at.min(now);
        for event in events {
            self.apply(event);
        }
        self.refresh();
        let mut commands: Vec<Command> = Vec::new();
        match (strip_before, self.strip_visible()) {
            (false, true) => commands.push(Command::ShowStrip),
            (true, false) => commands.push(Command::HideStrip),
            // Asked for again: the window re-asserts its place, nothing else changes.
            (true, true) if self.strip_nudged => commands.push(Command::ShowStrip),
            _ => {}
        }
        self.strip_nudged = false;
        commands.extend(diff(&before, &self.view));
        commands.extend(self.reschedule());
        commands.extend(self.lookups.drain(..).map(Command::Lookup));
        commands.append(&mut self.outbox);
        commands
    }

    fn apply(&mut self, event: Event) {
        match event {
            Event::SessionChanged(None) => self.session = None,
            Event::SessionChanged(Some(id)) => {
                if self.session.as_ref().is_none_or(|s| s.id != id) {
                    self.session = Some(Session {
                        id,
                        title: None,
                        artist: None,
                        album: None,
                        cover: None,
                        playback: Playback::Stopped,
                        timeline: None,
                        lyrics: LyricState::Idle,
                        plain_scroll: 0,
                        browse: (0, None),
                    });
                }
            }
            Event::Properties {
                session,
                title,
                artist,
                album,
                cover,
            } => {
                if let Some(s) = self.current(&session) {
                    s.title = title;
                    s.artist = artist;
                    s.album = album;
                    s.cover = cover;
                }
            }
            Event::Timeline {
                session,
                position,
                stamped_ago,
                duration,
                rate,
            } => {
                let now = self.clock.now();
                if let Some(s) = self.current(&session) {
                    let rate = if rate.is_finite() {
                        rate.clamp(0.0, MAX_RATE)
                    } else {
                        1.0
                    };
                    // While playing, the song moved on between the stamp and now.
                    let moved = stamped_ago
                        .and_then(|ago| Duration::try_from_secs_f64(ago).ok())
                        .filter(|ago| *ago <= MAX_REPORT_AGE && s.playback == Playback::Playing)
                        .map_or(Duration::ZERO, |ago| ago.mul_f64(rate));
                    s.timeline = Some(Timeline {
                        position: position.saturating_add(moved),
                        at: now,
                        duration: duration.filter(|d| !d.is_zero()),
                        rate,
                    });
                }
            }
            Event::Playback { session, state } => {
                let now = self.clock.now();
                if let Some(s) = self.current(&session) {
                    // Freeze (or restart) the position clock exactly at the change.
                    if s.playback != state {
                        s.rebase(now);
                        s.playback = state;
                    }
                }
            }
            Event::Lyrics { key, outcome } => {
                if let Some(s) = self.session.as_mut() {
                    if matches!(&s.lyrics, LyricState::Pending(k) if *k == key) {
                        let max = Duration::from_secs(key.duration_secs as u64);
                        s.lyrics = match outcome {
                            LyricsOutcome::Found(lrc) => match Lyrics::parse(&lrc, Some(max)) {
                                Some(l) => LyricState::Ready(key, l),
                                None => LyricState::Missing(key),
                            },
                            LyricsOutcome::Plain(text) => {
                                let lines = if text.len() > MAX_LRC_BYTES {
                                    Vec::new()
                                } else {
                                    player::plain_lines(&text)
                                };
                                if lines.is_empty() {
                                    LyricState::Missing(key)
                                } else {
                                    LyricState::Plain(key, lines)
                                }
                            }
                            LyricsOutcome::NotFound | LyricsOutcome::Failed => {
                                LyricState::Missing(key)
                            }
                        };
                    }
                }
            }
            Event::Fullscreen(on) => self.fullscreen = on,
            Event::Maximized(on) => {
                // An "on" while already on is the window saying the strip may have lost its
                // place (the Bar restarted), so it is passed on.
                self.strip_nudged |= on && self.maximized;
                self.maximized = on;
            }
            Event::Click { x, y } => self.click(x, y),
            Event::OutsideClick | Event::Escape => {
                if self.open {
                    self.set_open(false);
                }
            }
            Event::Scroll { rows } => {
                let now = self.clock.now();
                if let Some(s) = self.session.as_mut().filter(|_| self.open) {
                    let pos = s.position(now).unwrap_or_default();
                    match &s.lyrics {
                        LyricState::Plain(_, lines) => {
                            let max = plain_max_first(lines, &*self.measure) as i64;
                            s.plain_scroll =
                                (s.plain_scroll as i64 + rows as i64).clamp(0, max) as usize;
                        }
                        LyricState::Ready(_, lyrics) => {
                            let current = lyrics.current_index(pos);
                            let last = lyrics.lines().len() as i64 - 1;
                            let base = current.map_or(0, |c| c as i64);
                            let offset = browse_offset(s.browse, current) + rows as i64;
                            // Never further than the first and last lines.
                            s.browse = ((base + offset).clamp(0, last) - base, current);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn click(&mut self, x: f32, y: f32) {
        if !self.view.visible {
            return;
        }
        let now = self.clock.now();
        if !self.open {
            self.set_open(true);
            return;
        }
        // Mid-morph the controls are not where they will be: a second click of a double
        // click must not press whatever the growing Player happens to put under it.
        if self.linear(now) < 1.0 {
            return;
        }
        let Some(s) = self.session.as_mut() else {
            return;
        };
        if self.shown.as_deref() != Some(&stamp(s)) {
            // The track changed since the frame the user clicked on.
            return;
        }
        let duration = s.timeline.as_ref().and_then(|t| t.duration);
        let lyrics = self.view.player.as_ref().map(|p| &p.lyrics);
        let command = match lyrics.map_or_else(|| player::hit(x, y), |l| player::hit_in(x, y, l)) {
            Hit::SeekBar(f) => duration.map(|d| seek(s, d.mul_f32(f), now)),
            // The row the user saw: the song may have moved on since the frame was drawn.
            Hit::Lyric(slot) => match self.view.player.as_ref().map(|p| &p.lyrics) {
                Some(PlayerLyrics::Synced(rows)) => rows
                    .get(slot)
                    .cloned()
                    .flatten()
                    .map(|row| seek(s, row.at, now)),
                _ => None,
            },
            Hit::Previous => Some(Command::Previous),
            Hit::PlayPause => Some(Command::PlayPause),
            Hit::Next => Some(Command::Next),
            Hit::Nothing => None,
        };
        self.outbox.extend(command);
    }

    fn current(&mut self, id: &SessionId) -> Option<&mut Session> {
        self.session.as_mut().filter(|s| &s.id == id)
    }

    fn refresh(&mut self) {
        let now = self.clock.now();
        if let Some(s) = self.session.as_mut() {
            sync_lookup(s, &mut self.lookups);
        }
        let shown =
            matches!(&self.session, Some(s) if s.playback != Playback::Stopped) && !self.fullscreen;
        if !shown {
            // Nothing to grow: the Player is gone with the Island, with no way back.
            self.open = false;
            self.morph_from = 0.0;
            self.morph_at = now;
        }
        let linear = self.linear(now);
        self.view = match &self.session {
            Some(s) if shown => {
                let lyric = lyric_line(s, now);
                View {
                    visible: true,
                    synced: lyric.is_some(),
                    text: lyric.unwrap_or_else(|| line(s.title.as_deref(), s.artist.as_deref())),
                    paused: s.playback == Playback::Paused,
                    cover: s.cover.clone(),
                    morph: player::ease(linear),
                    player: (linear > 0.0).then(|| player_view(s, now, &*self.measure)),
                }
            }
            _ => View::HIDDEN,
        };
        self.shown = self.session.as_ref().map(stamp);
    }

    /// Tells the window when to wake next, if that changed: at the next line boundary,
    /// and never while nothing moves (paused, hidden, no lyrics).
    fn reschedule(&mut self) -> Option<Command> {
        let now = self.clock.now();
        let frame = self.animating().then(|| now + player::FRAME);
        let due = [self.next_boundary(), self.next_second(), frame]
            .into_iter()
            .flatten()
            .min();
        if due == self.scheduled {
            return None;
        }
        self.scheduled = due;
        Some(match due {
            Some(at) => {
                let ms = at.saturating_sub(now).as_secs_f64() * 1000.0;
                Command::Wake(Duration::from_millis((ms.ceil() as u64).max(1)))
            }
            None => Command::Sleep,
        })
    }

    /// Clock time at which the Lyric line next changes.
    fn next_boundary(&self) -> Option<Duration> {
        let s = self.session.as_ref().filter(|_| self.view.visible)?;
        let LyricState::Ready(_, lyrics) = &s.lyrics else {
            return None;
        };
        let t = s.timeline.as_ref()?;
        if s.playback != Playback::Playing || t.rate <= 0.0 {
            return None;
        }
        let now = self.clock.now();
        let pos = s.position(now)?;
        let next = lyrics.next_after(pos)?;
        if t.duration.is_some_and(|d| next > d) {
            return None;
        }
        // From the anchor, not from now: the answer stays put until a report moves it.
        let wait = next.saturating_sub(t.position).as_secs_f64() / t.rate;
        let at = t.at.saturating_add(Duration::try_from_secs_f64(wait).ok()?);
        Some(at.max(now))
    }
}

impl Island {
    /// Clock time at which the Player's elapsed time next shows a new second.
    fn next_second(&self) -> Option<Duration> {
        let s = self.session.as_ref().filter(|_| self.player_open())?;
        let t = s.timeline.as_ref()?;
        if s.playback != Playback::Playing || t.rate <= 0.0 {
            return None;
        }
        let now = self.clock.now();
        let next = Duration::from_secs(s.position(now)?.as_secs() + 1);
        if t.duration.is_some_and(|d| next > d) {
            return None;
        }
        let wait = next.saturating_sub(t.position).as_secs_f64() / t.rate;
        let at = t.at.saturating_add(Duration::try_from_secs_f64(wait).ok()?);
        Some(at.max(now))
    }
}

/// Moves the timeline to `to` at once, so the seek bar does not wait for the player's
/// report, and says so to the player.
fn seek(s: &mut Session, to: Duration, now: Duration) -> Command {
    let to = s
        .timeline
        .as_ref()
        .and_then(|t| t.duration)
        .map_or(to, |d| to.min(d));
    if let Some(t) = &mut s.timeline {
        t.position = to;
        t.at = now;
    }
    Command::Seek(to)
}

/// What identifies the track on screen: a click is for this track and no other.
fn stamp(s: &Session) -> String {
    let duration = s.timeline.as_ref().and_then(|t| t.duration);
    format!("{}\0{:?}\0{:?}\0{:?}", s.id.0, s.title, s.artist, duration)
}

/// The five rows of the lyrics list around `pos`. Past the last line, or before the
/// first, the list simply has empty slots.
fn lyric_rows(
    lyrics: &Lyrics,
    pos: Duration,
    browse: (i64, Option<usize>),
    measure: &dyn player::Measure,
) -> Vec<Option<LyricRow>> {
    let lines = lyrics.lines();
    let current = lyrics.current_index(pos);
    let centre = current.unwrap_or(0) as isize + browse_offset(browse, current) as isize;
    (0..player::LYRIC_ROWS)
        .map(|slot| {
            let i = usize::try_from(centre - player::CURRENT_ROW as isize + slot as isize).ok()?;
            let line = lines.get(i)?;
            let text = if line.text.is_empty() {
                "♪".into()
            } else {
                line.text.clone()
            };
            let state = match current {
                Some(c) if i == c => RowState::Current,
                Some(c) if i < c => RowState::Past,
                _ => RowState::Next,
            };
            let style = match state {
                RowState::Current => LyricStyle::Current,
                _ => LyricStyle::Other,
            };
            Some(LyricRow {
                lines: measure.lines(&text, style).clamp(1, player::MAX_LINES),
                text,
                at: line.at,
                state,
            })
        })
        .collect()
}

/// The user's scroll of the synced list, if it was made while this line was current.
fn browse_offset(browse: (i64, Option<usize>), current: Option<usize>) -> i64 {
    if browse.1 == current {
        browse.0
    } else {
        0
    }
}

/// How many lines (1 or 2) a line of plain lyrics takes.
fn plain_lines_of(line: &str, measure: &dyn player::Measure) -> usize {
    measure
        .lines(line, LyricStyle::Plain)
        .clamp(1, player::MAX_LINES)
}

/// The furthest the plain lyrics scroll: the first line from which the rest fit whole.
fn plain_max_first(lines: &[String], measure: &dyn player::Measure) -> usize {
    player::plain_last_first(
        lines.len(),
        lines
            .iter()
            .rev()
            .map(|l| player::row_height(plain_lines_of(l, measure))),
    )
}

fn player_view(s: &Session, now: Duration, measure: &dyn player::Measure) -> PlayerView {
    let field = |t: &Option<String>| clean_text(t.as_deref().unwrap_or(""), MAX_FIELD_CHARS);
    let elapsed = s.position(now).unwrap_or_default();
    PlayerView {
        title: Some(field(&s.title))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| UNKNOWN_TRACK.into()),
        artist: field(&s.artist),
        elapsed: Duration::from_secs(elapsed.as_secs()),
        duration: s.timeline.as_ref().and_then(|t| t.duration),
        playing: s.playback == Playback::Playing,
        lyrics: match &s.lyrics {
            LyricState::Idle | LyricState::Missing(_) => PlayerLyrics::None,
            LyricState::Pending(_) => PlayerLyrics::Searching,
            LyricState::Ready(_, lyrics) => {
                PlayerLyrics::Synced(lyric_rows(lyrics, elapsed, s.browse, measure))
            }
            LyricState::Plain(_, lines) => {
                let last_first = plain_max_first(lines, measure);
                let first = s.plain_scroll.min(last_first);
                // As many whole lines as fit, measured one at a time from `first`.
                let counts: Vec<usize> = lines
                    .iter()
                    .skip(first)
                    .take(player::LYRIC_ROWS)
                    .map(|l| plain_lines_of(l, measure))
                    .collect();
                let shown = player::plain_fit(counts.iter().map(|&n| player::row_height(n)));
                PlayerLyrics::Plain {
                    rows: lines.iter().skip(first).take(shown).cloned().collect(),
                    lines: counts[..shown].to_vec(),
                    first,
                    last_first,
                    total: lines.len(),
                }
            }
        },
    }
}

/// Keeps the session's lyric state in step with its track: a new track drops the old
/// lyrics at once and (once its length is known) asks for new ones, one time.
fn sync_lookup(s: &mut Session, lookups: &mut Vec<LookupRequest>) {
    let mut want = s.track_key();
    if let (Some(w), Some(have)) = (&mut want, s.lyrics.key()) {
        // The same song reported a second longer or shorter is still the same song.
        if w.title == have.title
            && w.artist == have.artist
            && w.duration_secs.abs_diff(have.duration_secs) <= 2
        {
            *w = have.clone();
        }
    }
    if want.as_ref() == s.lyrics.key() {
        return;
    }
    s.lyrics = LyricState::Idle;
    s.plain_scroll = 0;
    if let (Some(key), true) = (want, s.playback != Playback::Stopped) {
        lookups.push(LookupRequest {
            key: key.clone(),
            album: s
                .album
                .as_deref()
                .map(clean_title)
                .filter(|a| !a.is_empty()),
        });
        s.lyrics = LyricState::Pending(key);
    }
}

/// The Lyric line at the session's position, when there is one worth showing.
fn lyric_line(s: &Session, now: Duration) -> Option<String> {
    let LyricState::Ready(_, lyrics) = &s.lyrics else {
        return None;
    };
    let line = lyrics.line_at(s.position(now)?)?;
    (!line.text.is_empty()).then(|| line.text.clone())
}

fn diff(before: &View, after: &View) -> Option<Command> {
    match (before.visible, after.visible) {
        (false, false) => None,
        (false, true) => Some(Command::Show),
        (true, false) => Some(Command::Hide),
        (true, true) => (before != after).then_some(Command::Redraw),
    }
}

/// Events waiting for the UI thread. Clone it into every source; sources push from
/// any thread, and `wake` tells the UI thread to call [`Island::pump`].
#[derive(Clone)]
pub struct Feed {
    queue: Arc<Mutex<VecDeque<Event>>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Feed {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Feed {
        Feed {
            queue: Arc::default(),
            wake: Arc::new(wake),
        }
    }

    pub fn push(&self, event: Event) {
        // A panicking source must not wedge the Island: take the queue back anyway.
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(event);
        (self.wake)();
    }

    fn drain(&self) -> VecDeque<Event> {
        std::mem::take(&mut *self.queue.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// The text line for a track: "title — artist", whichever parts exist.
pub fn line(title: Option<&str>, artist: Option<&str>) -> String {
    let field = |t: Option<&str>| clean_text(t.unwrap_or(""), MAX_FIELD_CHARS);
    let (title, artist) = (field(title), field(artist));
    match (title.is_empty(), artist.is_empty()) {
        (false, false) => format!("{title} — {artist}"),
        (false, true) => title,
        (true, false) => artist,
        (true, true) => UNKNOWN_TRACK.into(),
    }
}

/// One line of printable text: control and bidi-override characters become spaces,
/// runs of whitespace collapse, and the length is capped without splitting a
/// joined emoji into a dangling joiner.
pub(crate) fn clean_text(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut gap = false;
    let mut kept = 0;
    for c in text.chars() {
        if c.is_control() || c.is_whitespace() || is_bidi_control(c) {
            gap = !out.is_empty();
            continue;
        }
        if kept == max_chars {
            while out.ends_with(['\u{200d}', '\u{fe0f}']) {
                out.pop();
            }
            out.push('…');
            break;
        }
        if gap {
            out.push(' ');
            gap = false;
            kept += 1;
        }
        out.push(c);
        kept += 1;
    }
    out
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// True when a window of `window` size covers the whole `monitor`: a fullscreen app.
pub fn covers_monitor(window: crate::Rect, monitor: crate::Rect) -> bool {
    window.x <= monitor.x
        && window.y <= monitor.y
        && window.x + window.width >= monitor.x + monitor.width
        && window.y + window.height >= monitor.y + monitor.height
}
