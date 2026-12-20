//! The Island's session logic: events in, view model and commands out. No Win32.
//!
//! The media adapter and the fullscreen watcher push [`Event`]s into a [`Feed`];
//! [`Island::pump`] drains it and says what the window must do next. This is the
//! project's single test seam: tests push the same events a real source would.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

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
        cover: Option<Cover>,
    },
    Playback {
        session: SessionId,
        state: Playback,
    },
    /// A fullscreen app has (or no longer has) focus.
    Fullscreen(bool),
}

/// What the window must do after events were applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// The Island became visible: draw the view, then show the window.
    Show,
    Hide,
    /// Still visible, but the view changed: draw it again.
    Redraw,
}

/// What the window draws.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub visible: bool,
    /// The one line: "title — artist", or what is left of it.
    pub text: String,
    /// Paused: draw dimmed, with a play icon.
    pub paused: bool,
    pub cover: Option<Cover>,
}

impl View {
    const HIDDEN: View = View {
        visible: false,
        text: String::new(),
        paused: false,
        cover: None,
    };
}

struct Session {
    id: SessionId,
    title: Option<String>,
    artist: Option<String>,
    cover: Option<Cover>,
    playback: Playback,
}

/// The state machine. Own it on the UI thread; feed it through [`Island::pump`].
pub struct Island {
    session: Option<Session>,
    fullscreen: bool,
    view: View,
}

impl Default for Island {
    fn default() -> Self {
        Self::new()
    }
}

impl Island {
    pub fn new() -> Self {
        Island {
            session: None,
            fullscreen: false,
            view: View::HIDDEN,
        }
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// True while a session exists, so the window knows to watch for fullscreen apps.
    pub fn has_session(&self) -> bool {
        self.session.is_some()
    }

    /// Applies one event.
    pub fn handle(&mut self, event: Event) -> Vec<Command> {
        let before = self.view.clone();
        self.apply(event);
        self.refresh();
        diff(&before, &self.view).into_iter().collect()
    }

    /// Applies everything in `feed`, in order, and returns the one command (if any)
    /// that takes the window from what it showed to what it must show now.
    pub fn pump(&mut self, feed: &Feed) -> Vec<Command> {
        let before = self.view.clone();
        for event in feed.drain() {
            self.apply(event);
        }
        self.refresh();
        diff(&before, &self.view).into_iter().collect()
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
                        cover: None,
                        playback: Playback::Stopped,
                    });
                }
            }
            Event::Properties {
                session,
                title,
                artist,
                cover,
            } => {
                if let Some(s) = self.current(&session) {
                    s.title = title;
                    s.artist = artist;
                    s.cover = cover;
                }
            }
            Event::Playback { session, state } => {
                if let Some(s) = self.current(&session) {
                    s.playback = state;
                }
            }
            Event::Fullscreen(on) => self.fullscreen = on,
        }
    }

    fn current(&mut self, id: &SessionId) -> Option<&mut Session> {
        self.session.as_mut().filter(|s| &s.id == id)
    }

    fn refresh(&mut self) {
        self.view = match &self.session {
            Some(s) if s.playback != Playback::Stopped && !self.fullscreen => View {
                visible: true,
                text: line(s.title.as_deref(), s.artist.as_deref()),
                paused: s.playback == Playback::Paused,
                cover: s.cover.clone(),
            },
            _ => View::HIDDEN,
        };
    }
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
    let (title, artist) = (clean(title), clean(artist));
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
fn clean(text: Option<&str>) -> String {
    let mut out = String::new();
    let mut gap = false;
    let mut kept = 0;
    for c in text.unwrap_or("").chars() {
        if c.is_control() || c.is_whitespace() || is_bidi_control(c) {
            gap = !out.is_empty();
            continue;
        }
        if kept == MAX_FIELD_CHARS {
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
