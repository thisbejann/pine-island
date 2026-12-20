//! Island core: pure logic with no Win32 dependency.

mod clock;
mod lrc;
mod lyrics;
mod session;
pub use clock::*;
pub use lrc::*;
pub use lyrics::*;
pub use session::*;

/// An sRGB colour, `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u32);

impl Rgb {
    /// Components as `0.0..=1.0` floats, in R, G, B order.
    pub fn unit(self) -> [f32; 3] {
        let c = |shift: u32| ((self.0 >> shift) & 0xff) as f32 / 255.0;
        [c(16), c(8), c(0)]
    }
}

/// Rosé Pine colours the Island uses.
pub mod palette {
    use super::Rgb;
    pub const PILL: Rgb = Rgb(0x302d47);
    pub const HL_MED: Rgb = Rgb(0x403d52);
    pub const TEXT: Rgb = Rgb(0xe0def4);
    pub const ROSE: Rgb = Rgb(0xebbcba);
    pub const LOVE: Rgb = Rgb(0xeb6f92);
    pub const IRIS: Rgb = Rgb(0xc4a7e7);
    pub const PINE: Rgb = Rgb(0x31748f);
}

/// A rectangle in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Island geometry in device-independent pixels (96 DPI), from the prototype.
pub mod island {
    pub const WIDTH: f32 = 420.0;
    pub const HEIGHT: f32 = 33.0;
    pub const TOP: f32 = 10.0;
    pub const RADIUS: f32 = 6.0;
    pub const BORDER: f32 = 1.0;
    pub const COVER: f32 = 23.0;
    pub const COVER_RADIUS: f32 = 4.0;
    /// Left edge of the cover, inside the border.
    pub const COVER_LEFT: f32 = 5.0;
    pub const GAP: f32 = 10.0;
    pub const PADDING_RIGHT: f32 = 12.0;
    pub const FONT_SIZE: f32 = 13.0;
    pub const FONT_FAMILY: &str = "JetBrainsMono Nerd Font";
}

/// Scale factor for a monitor DPI.
pub fn scale(dpi: u32) -> f32 {
    dpi as f32 / 96.0
}

/// Where the Island window sits: centred on `monitor`, `island::TOP` from its top edge.
pub fn island_rect(monitor: Rect, dpi: u32) -> Rect {
    let s = scale(dpi);
    let width = (island::WIDTH * s).round() as i32;
    let height = (island::HEIGHT * s).round() as i32;
    Rect {
        x: monitor.x + (monitor.width - width) / 2,
        y: monitor.y + (island::TOP * s).round() as i32,
        width,
        height,
    }
}
