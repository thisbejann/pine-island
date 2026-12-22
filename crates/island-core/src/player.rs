//! The Player: the Island grown to 460 px wide. Its geometry (in DIPs, from the window's
//! top-left corner), the morph's easing, hit-testing, and the view model the window draws.
//! The renderer and the tests both read the layout from here, so a click aimed at "the
//! seek bar" lands where the renderer drew it.

use crate::island;
use std::time::Duration;

pub const WIDTH: f32 = 460.0;
pub const HEIGHT: f32 = 320.0;
pub const RADIUS: f32 = 12.0;
/// How long the Island takes to grow into the Player and back.
pub const MORPH: Duration = Duration::from_millis(280);
/// Wait between two frames of the morph when the window cannot see the display's refresh;
/// otherwise it draws one frame per refresh (ADR 0005).
pub const FRAME: Duration = Duration::from_millis(16);

pub const PAD: f32 = 16.0;
pub const COVER: f32 = 72.0;
pub const COVER_RADIUS: f32 = 8.0;
/// Rows of the lyrics list, and the one the current line sits in.
pub const LYRIC_ROWS: usize = 5;
pub const CURRENT_ROW: usize = 2;
const ROW_HEIGHT: f32 = 30.0;
/// A row of two lines: a line of text is about 20 DIPs tall, and the row keeps a few
/// DIPs of air above and below the pair.
const WRAPPED_ROW_HEIGHT: f32 = 46.0;
/// A lyric line takes at most this many lines; the second ends in an ellipsis if the text
/// still does not fit.
pub const MAX_LINES: usize = 2;
const LYRICS_TOP: f32 = 156.0;
/// The lyrics list is a window this tall; rows that do not fit whole are left out.
pub const LYRICS_HEIGHT: f32 = LYRIC_ROWS as f32 * ROW_HEIGHT;
/// The width a lyric line wraps at.
pub const ROW_WIDTH: f32 = WIDTH - 2.0 * PAD;
pub const DIVIDER_Y: f32 = 148.0;
/// Lines kept from plain lyrics.
const MAX_PLAIN_LINES: usize = 2000;

/// A rectangle in DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> RectF {
        RectF { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn centre(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

pub const TITLE: RectF = RectF::new(102.0, 16.0, 342.0, 22.0);
pub const ARTIST: RectF = RectF::new(102.0, 40.0, 342.0, 16.0);
pub const ELAPSED: RectF = RectF::new(102.0, 64.0, 34.0, 16.0);
pub const TOTAL: RectF = RectF::new(410.0, 64.0, 34.0, 16.0);
/// The part of the seek bar that is drawn.
pub const SEEK_TRACK: RectF = RectF::new(142.0, 70.0, 262.0, 4.0);
/// The part of the seek bar that takes clicks: taller and wider than what is drawn.
pub const SEEK_HIT: RectF = RectF::new(138.0, 60.0, 270.0, 24.0);
pub const PREVIOUS: RectF = RectF::new(148.0, 100.0, 36.0, 32.0);
pub const PLAY_PAUSE: RectF = RectF::new(212.0, 98.0, 36.0, 36.0);
pub const NEXT: RectF = RectF::new(276.0, 100.0, 36.0, 32.0);

pub fn cover() -> RectF {
    RectF::new(PAD, PAD, COVER, COVER)
}

/// Row `slot` (0 at the top) of the lyrics list.
pub fn lyric_row(slot: usize) -> RectF {
    RectF::new(
        PAD,
        LYRICS_TOP + slot as f32 * ROW_HEIGHT,
        WIDTH - 2.0 * PAD,
        ROW_HEIGHT,
    )
}

/// The text styles of the lyrics list, which wrap at different places.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LyricStyle {
    /// The line being sung.
    Current,
    /// The lines around it.
    Other,
    /// Plain lyrics.
    Plain,
}

/// How many lines a text takes at [`ROW_WIDTH`] in a style. The window knows the font; the
/// core asks it, so the rows' heights and click areas are those of what is drawn.
pub trait Measure {
    /// At least 1; more than [`MAX_LINES`] is allowed and means "too long".
    fn lines(&self, text: &str, style: LyricStyle) -> usize;
}

/// Every text takes one line: the layout of a font-less core.
pub struct SingleLine;

impl Measure for SingleLine {
    fn lines(&self, _: &str, _: LyricStyle) -> usize {
        1
    }
}

/// The height of a row of `lines` lines (clamped to [`MAX_LINES`]).
pub fn row_height(lines: usize) -> f32 {
    if lines >= 2 {
        WRAPPED_ROW_HEIGHT
    } else {
        ROW_HEIGHT
    }
}

/// Where each slot of the synced list is drawn. The middle slot stays centred in the list
/// and the others stack outwards from it, so the current line stays in view however many
/// lines it takes; a slot that does not fit whole is `None`, like an empty slot.
pub fn synced_layout(rows: &[Option<LyricRow>]) -> Vec<Option<RectF>> {
    let height = |slot: usize| {
        row_height(
            rows.get(slot)
                .and_then(Option::as_ref)
                .map_or(1, |r| r.lines),
        )
    };
    let (top, bottom) = (LYRICS_TOP, LYRICS_TOP + LYRICS_HEIGHT);
    let mut rects = vec![None; rows.len()];
    let mut place = |slot: usize, y: f32| {
        let rect = RectF::new(PAD, y, ROW_WIDTH, height(slot));
        if y >= top && y + rect.h <= bottom {
            rects[slot] = Some(rect);
        }
    };
    if CURRENT_ROW >= rows.len() {
        return rects;
    }
    let mid = LYRICS_TOP + (LYRICS_HEIGHT - height(CURRENT_ROW)) / 2.0;
    place(CURRENT_ROW, mid);
    let mut y = mid;
    for slot in (0..CURRENT_ROW).rev() {
        y -= height(slot);
        place(slot, y);
    }
    let mut y = mid + height(CURRENT_ROW);
    for slot in CURRENT_ROW + 1..rows.len() {
        place(slot, y);
        y += height(slot);
    }
    rects
}

/// Plain lyrics from line `first` on, as many whole lines as fit: how many that is, with
/// `heights` the lines' own (see [`row_height`]).
pub fn plain_fit(heights: impl IntoIterator<Item = f32>) -> usize {
    let mut used = 0.0;
    let mut n = 0;
    for h in heights {
        if n > 0 && used + h > LYRICS_HEIGHT {
            break;
        }
        used += h;
        n += 1;
    }
    n
}

/// The furthest plain lyrics scroll: the first line from which the rest still fit whole.
/// `heights` are the lines' own, last line first.
pub fn plain_last_first(total: usize, heights_from_end: impl IntoIterator<Item = f32>) -> usize {
    total.saturating_sub(plain_fit(heights_from_end))
}

/// What a click on a fully open Player landed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// The seek bar, at this fraction (0.0 to 1.0) of its length.
    SeekBar(f32),
    Previous,
    PlayPause,
    Next,
    Lyric(usize),
    Nothing,
}

pub fn hit(x: f32, y: f32) -> Hit {
    if SEEK_HIT.contains(x, y) {
        return Hit::SeekBar(((x - SEEK_TRACK.x) / SEEK_TRACK.w).clamp(0.0, 1.0));
    }
    if PREVIOUS.contains(x, y) {
        return Hit::Previous;
    }
    if PLAY_PAUSE.contains(x, y) {
        return Hit::PlayPause;
    }
    if NEXT.contains(x, y) {
        return Hit::Next;
    }
    (0..LYRIC_ROWS)
        .find(|&slot| lyric_row(slot).contains(x, y))
        .map_or(Hit::Nothing, Hit::Lyric)
}

/// [`hit`] on a Player showing `lyrics`: synced rows are where [`synced_layout`] puts them.
pub fn hit_in(x: f32, y: f32, lyrics: &PlayerLyrics) -> Hit {
    let PlayerLyrics::Synced(rows) = lyrics else {
        return hit(x, y);
    };
    match hit(x, y) {
        Hit::Lyric(_) | Hit::Nothing => synced_layout(rows)
            .iter()
            .position(|r| r.is_some_and(|r| r.contains(x, y)))
            .map_or(Hit::Nothing, Hit::Lyric),
        other => other,
    }
}

/// cubic-bezier(.2, .8, .2, 1), the prototype's morph curve: `u` is the fraction of the
/// time that has passed, the result the fraction of the way there.
pub fn ease(u: f32) -> f32 {
    const P1: (f32, f32) = (0.2, 0.8);
    const P2: (f32, f32) = (0.2, 1.0);
    let bezier = |t: f32, a: f32, b: f32| {
        let s = 1.0 - t;
        3.0 * s * s * t * a + 3.0 * s * t * t * b + t * t * t
    };
    // The ends are exact: the Island at rest is exactly 420 by 24.
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if bezier(mid, P1.0, P2.0) < u {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bezier((lo + hi) / 2.0, P1.1, P2.1)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

/// The window's size in DIPs when the morph is `morph` (eased, 0.0 to 1.0) of the way.
pub fn size_at(morph: f32) -> (f32, f32) {
    (
        lerp(island::WIDTH, WIDTH, morph),
        lerp(island::HEIGHT, HEIGHT, morph),
    )
}

pub fn radius_at(morph: f32) -> f32 {
    lerp(island::RADIUS, RADIUS, morph)
}

/// `m:ss` (`h:mm:ss` from an hour on).
pub fn format_time(t: Duration) -> String {
    let s = t.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// The Player's content for one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerView {
    pub title: String,
    pub artist: String,
    pub elapsed: Duration,
    /// `None`: the session does not say how long the track is, so the seek bar is inert.
    pub duration: Option<Duration>,
    pub playing: bool,
    pub lyrics: PlayerLyrics,
}

impl PlayerView {
    /// How far along the seek bar is filled, 0.0 to 1.0.
    pub fn progress(&self) -> f32 {
        match self.duration {
            Some(d) if !d.is_zero() => {
                (self.elapsed.as_secs_f32() / d.as_secs_f32()).clamp(0.0, 1.0)
            }
            _ => 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerLyrics {
    /// The lookup is running.
    Searching,
    /// Nothing found: the Player says "No lyrics".
    None,
    /// `LYRIC_ROWS` slots; the current line sits in `CURRENT_ROW` unless the song is near
    /// either end. A click on a row seeks to its `at`. Where the rows are drawn:
    /// [`synced_layout`].
    Synced(Vec<Option<LyricRow>>),
    /// Plain text, scrolled: `rows` are the lines shown now, `first` the index of the
    /// first of them, `total` how many lines there are.
    Plain {
        rows: Vec<String>,
        /// How many lines (1 or 2) each of `rows` takes.
        lines: Vec<usize>,
        first: usize,
        /// The furthest `first` can scroll to; 0 when everything fits.
        last_first: usize,
        total: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricRow {
    pub text: String,
    pub at: Duration,
    pub state: RowState,
    /// How many lines the text takes: 1 or [`MAX_LINES`].
    pub lines: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Past,
    Current,
    Next,
}

/// Lines of plain lyrics: trimmed, with empty lines kept as spacing, capped.
pub fn plain_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = text
        .lines()
        .take(MAX_PLAIN_LINES)
        .map(|l| crate::clean_text(l, 160))
        .collect();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let lead = lines.iter().take_while(|l| l.is_empty()).count();
    lines.drain(..lead);
    lines
}
