//! Draws the static Island onto any Direct2D render target, in DIPs.

use island_core::{island, palette, Rgb};
use windows::core::{Result, HSTRING};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows_numerics::Vector2;

pub const PLACEHOLDER_LINE: &str = "Placeholder lyric line for the Island";

pub struct Scene {
    format: IDWriteTextFormat,
}

fn color(c: Rgb) -> D2D1_COLOR_F {
    let [r, g, b] = c.unit();
    D2D1_COLOR_F { r, g, b, a: 1.0 }
}

fn rounded(left: f32, top: f32, w: f32, h: f32, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left,
            top,
            right: left + w,
            bottom: top + h,
        },
        radiusX: radius,
        radiusY: radius,
    }
}

impl Scene {
    pub fn new() -> Result<Self> {
        unsafe {
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = dwrite.CreateTextFormat(
                &HSTRING::from(island::FONT_FAMILY),
                None,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                island::FONT_SIZE,
                &HSTRING::from("en-us"),
            )?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(Self { format })
        }
    }

    /// Clears the target and draws the pill, the placeholder cover and `line`.
    pub fn draw(&self, rt: &ID2D1RenderTarget, line: &str) -> Result<()> {
        unsafe {
            rt.Clear(Some(&D2D1_COLOR_F::default()));

            let half = island::BORDER / 2.0;
            let pill = rounded(
                half,
                half,
                island::WIDTH - island::BORDER,
                island::HEIGHT - island::BORDER,
                island::RADIUS,
            );
            rt.FillRoundedRectangle(
                &pill,
                &rt.CreateSolidColorBrush(&color(palette::PILL), None)?,
            );
            rt.DrawRoundedRectangle(
                &pill,
                &rt.CreateSolidColorBrush(&color(palette::HL_MED), None)?,
                island::BORDER,
                None,
            );

            let top = (island::HEIGHT - island::COVER) / 2.0;
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: color(palette::LOVE),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.55,
                    color: color(palette::IRIS),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: color(palette::PINE),
                },
            ];
            let gradient =
                rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let cover_brush = rt.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 {
                        X: island::COVER_LEFT,
                        Y: top,
                    },
                    endPoint: Vector2 {
                        X: island::COVER_LEFT + island::COVER,
                        Y: top + island::COVER,
                    },
                },
                None,
                &gradient,
            )?;
            rt.FillRoundedRectangle(
                &rounded(
                    island::COVER_LEFT,
                    top,
                    island::COVER,
                    island::COVER,
                    island::COVER_RADIUS,
                ),
                &cover_brush,
            );

            let text_left = island::COVER_LEFT + island::COVER + island::GAP;
            let utf16: Vec<u16> = line.encode_utf16().collect();
            rt.DrawText(
                &utf16,
                &self.format,
                &D2D_RECT_F {
                    left: text_left,
                    top: 0.0,
                    right: island::WIDTH - island::PADDING_RIGHT,
                    bottom: island::HEIGHT,
                },
                &rt.CreateSolidColorBrush(&color(palette::ROSE), None)?,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            Ok(())
        }
    }
}
