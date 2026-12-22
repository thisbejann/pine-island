//! Island core: pure logic with no Win32 dependency.

mod clock;
mod lrc;
mod lyrics;
pub mod player;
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
    pub const BASE: Rgb = Rgb(0x191724);
    pub const TEXT: Rgb = Rgb(0xe0def4);
    pub const SUBTLE: Rgb = Rgb(0x908caa);
    pub const MUTED: Rgb = Rgb(0x6e6a86);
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

/// The Bar's geometry in device-independent pixels (96 DPI). These constants are the source
/// of truth: `bar/config.yaml` must agree, and CI (`bar/tests/check_geometry.py`) fails when
/// it does not. The pills are `HEIGHT` tall, `TOP` below the screen's top edge with `BOTTOM`
/// clear below them, and the Bar reserves all of that (`RESERVED_HEIGHT`) as an app bar, so the
/// pills sit centred in the reserved band.
pub mod bar {
    /// Gap between the top of the screen and the Bar's pills: `padding.top` in the config.
    pub const TOP: f32 = 3.0;
    /// Height of the pills and of the Bar window: `dimensions.height` in the config.
    pub const HEIGHT: f32 = 24.0;
    /// Gap between the bottom of the pills and the reserved area's edge: `padding.bottom`.
    pub const BOTTOM: f32 = 3.0;
    /// Everything from the top edge of the screen to `BOTTOM` below the pills. A maximized
    /// window starts here; the Solid strip covers it.
    pub const RESERVED_HEIGHT: f32 = TOP + HEIGHT + BOTTOM;
}

/// Island geometry in device-independent pixels (96 DPI), from the prototype.
pub mod island {
    pub const WIDTH: f32 = 420.0;
    pub const HEIGHT: f32 = super::bar::HEIGHT;
    pub const TOP: f32 = super::bar::TOP;
    pub const RADIUS: f32 = 6.0;
    pub const BORDER: f32 = 1.0;
    pub const COVER: f32 = 16.0;
    pub const COVER_RADIUS: f32 = 4.0;
    /// Left edge of the cover, inside the border.
    pub const COVER_LEFT: f32 = 4.0;
    pub const GAP: f32 = 10.0;
    pub const PADDING_RIGHT: f32 = 12.0;
    pub const FONT_SIZE: f32 = 12.0;
    pub const FONT_FAMILY: &str = "JetBrainsMono Nerd Font";
}

/// Scale factor for a monitor DPI.
pub fn scale(dpi: u32) -> f32 {
    dpi as f32 / 96.0
}

/// Where the Island window sits: centred on `monitor`, `island::TOP` from its top edge.
pub fn island_rect(monitor: Rect, dpi: u32) -> Rect {
    window_rect(monitor, dpi, (island::WIDTH, island::HEIGHT))
}

/// Where a window of `size` DIPs sits: centred on `monitor`, `island::TOP` from its top
/// edge. The Island grows from there into the Player and stays centred.
pub fn window_rect(monitor: Rect, dpi: u32, size: (f32, f32)) -> Rect {
    let s = scale(dpi);
    let width = (size.0 * s).round() as i32;
    let height = (size.1 * s).round() as i32;
    Rect {
        x: monitor.x + (monitor.width - width) / 2,
        y: monitor.y + (island::TOP * s).round() as i32,
        width,
        height,
    }
}

/// Where the Solid strip sits: across the top of `monitor`, as tall as the Bar's reserved area.
pub fn strip_rect(monitor: Rect, dpi: u32) -> Rect {
    Rect {
        x: monitor.x,
        y: monitor.y,
        width: monitor.width,
        // Rounded the way the Island window rounds its top and height, so at a fractional
        // scale the Island never ends a pixel below the strip.
        height: (bar::TOP * scale(dpi)).round() as i32
            + (bar::HEIGHT * scale(dpi)).round() as i32
            + (bar::BOTTOM * scale(dpi)).round() as i32,
    }
}
