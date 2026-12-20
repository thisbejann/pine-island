//! Draws the static Island onto any Direct2D render target, in DIPs.

use island_core::{island, palette, Cover, Rgb, View};
use windows::core::{Result, HSTRING};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows_numerics::{Matrix3x2, Vector2};

pub struct Scene {
    format: IDWriteTextFormat,
}

/// Opacity of the whole Island while paused.
pub const PAUSED_ALPHA: u8 = 150;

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
            // A line too long for the pill ends in an ellipsis, not a hard cut.
            format.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &dwrite.CreateEllipsisTrimmingSign(&format)?,
            )?;
            Ok(Self { format })
        }
    }

    /// Clears the target and draws the pill, the cover and the line of `view`.
    pub fn draw(&self, rt: &ID2D1RenderTarget, view: &View) -> Result<()> {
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
            let cover = rounded(
                island::COVER_LEFT,
                top,
                island::COVER,
                island::COVER,
                island::COVER_RADIUS,
            );
            match &view.cover {
                Some(c) => rt.FillRoundedRectangle(&cover, &cover_brush(rt, c, top)?),
                None => rt.FillRoundedRectangle(&cover, &placeholder_brush(rt, top)?),
            }
            if view.paused {
                self.draw_play_icon(rt, &cover, top)?;
            }

            let text_left = island::COVER_LEFT + island::COVER + island::GAP;
            let utf16: Vec<u16> = view.text.encode_utf16().collect();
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

    /// A dark veil over the cover with a play triangle in the middle.
    unsafe fn draw_play_icon(
        &self,
        rt: &ID2D1RenderTarget,
        cover: &D2D1_ROUNDED_RECT,
        top: f32,
    ) -> Result<()> {
        let veil = D2D1_COLOR_F {
            r: 0.098,
            g: 0.090,
            b: 0.141,
            a: 0.62,
        };
        rt.FillRoundedRectangle(cover, &rt.CreateSolidColorBrush(&veil, None)?);
        let factory = rt.GetFactory()?;
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        let (cx, cy) = (
            island::COVER_LEFT + island::COVER / 2.0,
            top + island::COVER / 2.0,
        );
        let r = island::COVER * 0.24;
        sink.BeginFigure(
            Vector2 {
                X: cx - r * 0.7,
                Y: cy - r,
            },
            D2D1_FIGURE_BEGIN_FILLED,
        );
        sink.AddLine(Vector2 { X: cx + r, Y: cy });
        sink.AddLine(Vector2 {
            X: cx - r * 0.7,
            Y: cy + r,
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        rt.FillGeometry(
            &path,
            &rt.CreateSolidColorBrush(&color(palette::TEXT), None)?,
            None,
        );
        Ok(())
    }
}

/// The cover's picture scaled to the cover square.
unsafe fn cover_brush(rt: &ID2D1RenderTarget, cover: &Cover, top: f32) -> Result<ID2D1BitmapBrush> {
    let bitmap = rt.CreateBitmap(
        D2D_SIZE_U {
            width: cover.edge,
            height: cover.edge,
        },
        Some(cover.bgra.as_ptr().cast()),
        cover.edge * 4,
        &D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        },
    )?;
    let brush = rt.CreateBitmapBrush(&bitmap, None, None)?;
    let k = island::COVER / cover.edge as f32;
    brush.SetTransform(&Matrix3x2 {
        M11: k,
        M12: 0.0,
        M21: 0.0,
        M22: k,
        M31: island::COVER_LEFT,
        M32: top,
    });
    Ok(brush)
}

/// The gradient square shown while a track has no cover.
unsafe fn placeholder_brush(rt: &ID2D1RenderTarget, top: f32) -> Result<ID2D1LinearGradientBrush> {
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
    rt.CreateLinearGradientBrush(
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
    )
}
