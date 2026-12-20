//! Wraps lyric lines at the Player's width in the Island's font. The same answer sizes the
//! rows in the core (it is the core's `Measure`) and tells the scene where each line breaks,
//! so the rows' click areas are those of what is drawn.

use island_core::island;
use island_core::player::{self, LyricStyle, Measure};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use windows::core::{Result, HSTRING};
use windows::Win32::Graphics::DirectWrite::*;

/// Font sizes of the Player's lyric styles, in DIPs.
pub const CURRENT_SIZE: f32 = 15.0;
pub const OTHER_SIZE: f32 = 13.0;
pub const PLAIN_SIZE: f32 = 12.0;

/// Entries kept before the cache starts over: a song's lines are few, but the lyrics of
/// many songs pass through one run.
const CACHE_LIMIT: usize = 256;

/// A lyric line broken for drawing.
pub struct Wrapped {
    /// The text to draw, one `\n` between its lines (never more than two lines; whatever
    /// does not fit the second stays in it, for the renderer's ellipsis).
    pub text: String,
    /// How many lines the text takes at the Player's width, however many.
    pub lines: usize,
}

pub struct Wrapper {
    dwrite: IDWriteFactory,
    current: IDWriteTextFormat,
    other: IDWriteTextFormat,
    plain: IDWriteTextFormat,
    cache: RefCell<HashMap<(LyricStyle, String), Rc<Wrapped>>>,
}

fn wrapping_format(
    dwrite: &IDWriteFactory,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
) -> Result<IDWriteTextFormat> {
    unsafe {
        let format = dwrite.CreateTextFormat(
            &HSTRING::from(island::FONT_FAMILY),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            &HSTRING::from("en-us"),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        Ok(format)
    }
}

impl Wrapper {
    pub fn new() -> Result<Rc<Self>> {
        unsafe {
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Rc::new(Self {
                current: wrapping_format(&dwrite, CURRENT_SIZE, DWRITE_FONT_WEIGHT_BOLD)?,
                other: wrapping_format(&dwrite, OTHER_SIZE, DWRITE_FONT_WEIGHT_NORMAL)?,
                plain: wrapping_format(&dwrite, PLAIN_SIZE, DWRITE_FONT_WEIGHT_NORMAL)?,
                dwrite,
                cache: RefCell::default(),
            }))
        }
    }

    pub fn wrap(&self, text: &str, style: LyricStyle) -> Rc<Wrapped> {
        let key = (style, text.to_owned());
        if let Some(hit) = self.cache.borrow().get(&key) {
            return hit.clone();
        }
        // A font that cannot be laid out leaves the line on one row, as it was.
        let wrapped = Rc::new(self.layout(text, style).unwrap_or_else(|_| Wrapped {
            text: text.to_owned(),
            lines: 1,
        }));
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(key, wrapped.clone());
        wrapped
    }

    fn layout(&self, text: &str, style: LyricStyle) -> Result<Wrapped> {
        let format = match style {
            LyricStyle::Current => &self.current,
            LyricStyle::Other => &self.other,
            LyricStyle::Plain => &self.plain,
        };
        let utf16: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let layout =
                self.dwrite
                    .CreateTextLayout(&utf16, format, player::ROW_WIDTH, 10_000.0)?;
            let mut count = 0u32;
            // Asked with no room, it says how many lines there are.
            let _ = layout.GetLineMetrics(None, &mut count);
            let mut metrics = vec![DWRITE_LINE_METRICS::default(); count as usize];
            layout.GetLineMetrics(Some(&mut metrics), &mut count)?;
            let lines = metrics.len().max(1);
            if lines == 1 {
                return Ok(Wrapped {
                    text: text.to_owned(),
                    lines,
                });
            }
            let first_len = (metrics[0].length as usize).min(utf16.len());
            let (first, rest) = utf16.split_at(first_len);
            Ok(Wrapped {
                text: format!(
                    "{}\n{}",
                    String::from_utf16_lossy(first).trim_end(),
                    String::from_utf16_lossy(rest).trim_end()
                ),
                lines,
            })
        }
    }
}

impl Measure for Wrapper {
    fn lines(&self, text: &str, style: LyricStyle) -> usize {
        self.wrap(text, style).lines
    }
}
