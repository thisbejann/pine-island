//! Draws the static Island onto any Direct2D render target, in DIPs.

use crate::text::{Wrapper, CURRENT_SIZE, OTHER_SIZE, PLAIN_SIZE};
use island_core::player::{self, LyricRow, LyricStyle, PlayerLyrics, PlayerView, RectF, RowState};
use island_core::{island, palette, Cover, Rgb, View};
use std::rc::Rc;
use windows::core::{Result, HSTRING};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows_numerics::{Matrix3x2, Vector2};

pub struct Scene {
    wrapper: Rc<Wrapper>,
    format: IDWriteTextFormat,
    formats: PlayerFormats,
}

/// The Player's text styles.
struct PlayerFormats {
    title: IDWriteTextFormat,
    artist: IDWriteTextFormat,
    elapsed: IDWriteTextFormat,
    total: IDWriteTextFormat,
    current: IDWriteTextFormat,
    other: IDWriteTextFormat,
    plain: IDWriteTextFormat,
}

/// Opacity of the whole Island while paused.
pub const PAUSED_ALPHA: u8 = 150;

fn color(c: Rgb) -> D2D1_COLOR_F {
    color_a(c, 1.0)
}

fn color_a(c: Rgb, a: f32) -> D2D1_COLOR_F {
    let [r, g, b] = c.unit();
    D2D1_COLOR_F { r, g, b, a }
}

/// Midway between two colours: `t` 0.0 is `a`, 1.0 is `b`.
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let (a, b) = (a.unit(), b.unit());
    let ch = |i: usize| ((a[i] + (b[i] - a[i]) * t) * 255.0).round() as u32;
    Rgb(ch(0) << 16 | ch(1) << 8 | ch(2))
}

fn d2d(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

/// A text style in the Island's font: one line, ellipsis when it does not fit.
fn text_format(
    dwrite: &IDWriteFactory,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    align: DWRITE_TEXT_ALIGNMENT,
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
        format.SetTextAlignment(align)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        // A line too long for its box ends in an ellipsis, not a hard cut.
        format.SetTrimming(
            &DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            },
            &dwrite.CreateEllipsisTrimmingSign(&format)?,
        )?;
        Ok(format)
    }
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
    pub fn new(wrapper: Rc<Wrapper>) -> Result<Self> {
        unsafe {
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let f = |size, weight, align| text_format(&dwrite, size, weight, align);
            let (leading, trailing, centre) = (
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            );
            Ok(Self {
                wrapper,
                format: f(island::FONT_SIZE, DWRITE_FONT_WEIGHT_BOLD, leading)?,
                formats: PlayerFormats {
                    title: f(15.0, DWRITE_FONT_WEIGHT_BOLD, leading)?,
                    artist: f(12.0, DWRITE_FONT_WEIGHT_NORMAL, leading)?,
                    elapsed: f(11.0, DWRITE_FONT_WEIGHT_NORMAL, trailing)?,
                    total: f(11.0, DWRITE_FONT_WEIGHT_NORMAL, leading)?,
                    current: f(CURRENT_SIZE, DWRITE_FONT_WEIGHT_BOLD, centre)?,
                    other: f(OTHER_SIZE, DWRITE_FONT_WEIGHT_NORMAL, centre)?,
                    plain: f(PLAIN_SIZE, DWRITE_FONT_WEIGHT_NORMAL, leading)?,
                },
            })
        }
    }

    /// Clears the target and draws the frame: the pill at the size the morph has reached,
    /// the Island's row fading out as the Player's content fades in.
    pub fn draw(&self, rt: &ID2D1RenderTarget, view: &View) -> Result<()> {
        unsafe {
            rt.Clear(Some(&D2D1_COLOR_F::default()));

            let (width, height) = view.size();
            let half = island::BORDER / 2.0;
            let pill = rounded(
                half,
                half,
                width - island::BORDER,
                height - island::BORDER,
                player::radius_at(view.morph),
            );
            rt.FillRoundedRectangle(
                &pill,
                &rt.CreateSolidColorBrush(
                    &color(mix(palette::PILL, palette::BASE, view.morph)),
                    None,
                )?,
            );
            rt.DrawRoundedRectangle(
                &pill,
                &rt.CreateSolidColorBrush(&color(palette::HL_MED), None)?,
                island::BORDER,
                None,
            );

            let island_alpha = (1.0 - view.morph / 0.35).clamp(0.0, 1.0);
            if island_alpha > 0.0 {
                self.draw_island_row(rt, view, island_alpha)?;
            }
            if let Some(p) = &view.player {
                let alpha = ((view.morph - 0.3) / 0.7).clamp(0.0, 1.0);
                if alpha > 0.0 {
                    rt.PushAxisAlignedClip(
                        &d2d(RectF::new(
                            half,
                            half,
                            width - island::BORDER,
                            height - island::BORDER,
                        )),
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    let drawn = self.draw_player(rt, p, view.cover.as_ref(), alpha);
                    rt.PopAxisAlignedClip();
                    drawn?;
                }
            }
            Ok(())
        }
    }

    /// The Island's cover and line, at `alpha` opacity.
    unsafe fn draw_island_row(
        &self,
        rt: &ID2D1RenderTarget,
        view: &View,
        alpha: f32,
    ) -> Result<()> {
        let top = (island::HEIGHT - island::COVER) / 2.0;
        let cover = rounded(
            island::COVER_LEFT,
            top,
            island::COVER,
            island::COVER,
            island::COVER_RADIUS,
        );
        let brush: ID2D1Brush = match &view.cover {
            Some(c) => cover_brush(rt, c, island::COVER_LEFT, top, island::COVER)?.into(),
            None => placeholder_brush(rt, island::COVER_LEFT, top, island::COVER)?.into(),
        };
        brush.SetOpacity(alpha);
        rt.FillRoundedRectangle(&cover, &brush);
        if view.paused && view.morph == 0.0 {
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
            &rt.CreateSolidColorBrush(&color_a(palette::ROSE, alpha), None)?,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        Ok(())
    }

    unsafe fn text(
        &self,
        rt: &ID2D1RenderTarget,
        text: &str,
        format: &IDWriteTextFormat,
        area: RectF,
        colour: Rgb,
        alpha: f32,
    ) -> Result<()> {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        rt.DrawText(
            &utf16,
            format,
            &d2d(area),
            &rt.CreateSolidColorBrush(&color_a(colour, alpha), None)?,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        Ok(())
    }

    /// Everything the Player shows, laid out where `island_core::player` says it is.
    unsafe fn draw_player(
        &self,
        rt: &ID2D1RenderTarget,
        p: &PlayerView,
        cover: Option<&Cover>,
        alpha: f32,
    ) -> Result<()> {
        let f = &self.formats;
        let rect = player::cover();
        let rounded_cover = rounded(rect.x, rect.y, rect.w, rect.h, player::COVER_RADIUS);
        let brush: ID2D1Brush = match cover {
            Some(c) => cover_brush(rt, c, rect.x, rect.y, rect.w)?.into(),
            None => placeholder_brush(rt, rect.x, rect.y, rect.w)?.into(),
        };
        brush.SetOpacity(alpha);
        rt.FillRoundedRectangle(&rounded_cover, &brush);

        self.text(rt, &p.title, &f.title, player::TITLE, palette::TEXT, alpha)?;
        self.text(
            rt,
            &p.artist,
            &f.artist,
            player::ARTIST,
            palette::SUBTLE,
            alpha,
        )?;

        // Seek bar with the elapsed and total time either side.
        let total = p.duration.map_or("--:--".to_string(), player::format_time);
        self.text(
            rt,
            &player::format_time(p.elapsed),
            &f.elapsed,
            player::ELAPSED,
            palette::MUTED,
            alpha,
        )?;
        self.text(rt, &total, &f.total, player::TOTAL, palette::MUTED, alpha)?;
        let track = player::SEEK_TRACK;
        rt.FillRoundedRectangle(
            &rounded(track.x, track.y, track.w, track.h, track.h / 2.0),
            &rt.CreateSolidColorBrush(&color_a(palette::HL_MED, alpha), None)?,
        );
        let filled = track.w * p.progress();
        if filled > 0.0 {
            rt.FillRoundedRectangle(
                &rounded(
                    track.x,
                    track.y,
                    filled.max(track.h),
                    track.h,
                    track.h / 2.0,
                ),
                &rt.CreateSolidColorBrush(&color_a(palette::ROSE, alpha), None)?,
            );
        }

        self.draw_controls(rt, p.playing, alpha)?;

        rt.DrawLine(
            Vector2 {
                X: player::PAD,
                Y: player::DIVIDER_Y,
            },
            Vector2 {
                X: player::WIDTH - player::PAD,
                Y: player::DIVIDER_Y,
            },
            &rt.CreateSolidColorBrush(&color_a(palette::HL_MED, alpha), None)?,
            1.0,
            None,
        );
        self.draw_lyrics(rt, &p.lyrics, alpha)
    }

    unsafe fn draw_controls(
        &self,
        rt: &ID2D1RenderTarget,
        playing: bool,
        alpha: f32,
    ) -> Result<()> {
        let subtle = rt.CreateSolidColorBrush(&color_a(palette::SUBTLE, alpha), None)?;
        let rose = rt.CreateSolidColorBrush(&color_a(palette::ROSE, alpha), None)?;
        let base = rt.CreateSolidColorBrush(&color_a(palette::BASE, alpha), None)?;
        let factory = rt.GetFactory()?;
        let triangle = |points: [(f32, f32); 3], brush: &ID2D1SolidColorBrush| -> Result<()> {
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(
                Vector2 {
                    X: points[0].0,
                    Y: points[0].1,
                },
                D2D1_FIGURE_BEGIN_FILLED,
            );
            for (x, y) in &points[1..] {
                sink.AddLine(Vector2 { X: *x, Y: *y });
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            rt.FillGeometry(&path, brush, None);
            Ok(())
        };
        let bar = |x: f32, cy: f32, w: f32, h: f32, brush: &ID2D1SolidColorBrush| {
            rt.FillRoundedRectangle(&rounded(x, cy - h / 2.0, w, h, 1.0), brush);
        };

        // Previous: a bar and a triangle pointing left. Next: the mirror image.
        let (px, py) = player::PREVIOUS.centre();
        bar(px - 8.0, py, 2.5, 12.0, &subtle);
        triangle(
            [(px + 8.0, py - 6.5), (px + 8.0, py + 6.5), (px - 5.0, py)],
            &subtle,
        )?;
        let (nx, ny) = player::NEXT.centre();
        bar(nx + 5.5, ny, 2.5, 12.0, &subtle);
        triangle(
            [(nx - 8.0, ny - 6.5), (nx - 8.0, ny + 6.5), (nx + 5.0, ny)],
            &subtle,
        )?;

        // Play/pause: a rose disc with the glyph in the base colour.
        let (cx, cy) = player::PLAY_PAUSE.centre();
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: player::PLAY_PAUSE.w / 2.0,
                radiusY: player::PLAY_PAUSE.h / 2.0,
            },
            &rose,
        );
        if playing {
            bar(cx - 3.5, cy, 3.0, 12.0, &base);
            bar(cx + 3.5, cy, 3.0, 12.0, &base);
        } else {
            triangle(
                [(cx - 4.0, cy - 7.0), (cx - 4.0, cy + 7.0), (cx + 7.0, cy)],
                &base,
            )?;
        }
        Ok(())
    }

    unsafe fn draw_lyrics(
        &self,
        rt: &ID2D1RenderTarget,
        lyrics: &PlayerLyrics,
        alpha: f32,
    ) -> Result<()> {
        let f = &self.formats;
        let middle = player::lyric_row(player::CURRENT_ROW);
        match lyrics {
            PlayerLyrics::Searching => self.text(
                rt,
                "Looking for lyrics…",
                &f.other,
                middle,
                palette::MUTED,
                alpha,
            ),
            PlayerLyrics::None => {
                self.text(rt, "No lyrics", &f.other, middle, palette::MUTED, alpha)
            }
            PlayerLyrics::Synced(rows) => {
                for (row, area) in rows.iter().zip(player::synced_layout(rows)) {
                    let (Some(LyricRow { text, state, .. }), Some(area)) = (row, area) else {
                        continue;
                    };
                    let (format, style, colour) = match state {
                        RowState::Current => (&f.current, LyricStyle::Current, palette::ROSE),
                        RowState::Past => (&f.other, LyricStyle::Other, palette::MUTED),
                        RowState::Next => (&f.other, LyricStyle::Other, palette::SUBTLE),
                    };
                    let wrapped = self.wrapper.wrap(text, style);
                    self.text(rt, &wrapped.text, format, area, colour, alpha)?;
                }
                Ok(())
            }
            PlayerLyrics::Plain {
                rows,
                lines,
                first,
                total,
            } => {
                let mut y = player::lyric_row(0).y;
                for (text, n) in rows.iter().zip(lines) {
                    let area =
                        RectF::new(player::PAD, y, player::ROW_WIDTH, player::row_height(*n));
                    let wrapped = self.wrapper.wrap(text, LyricStyle::Plain);
                    self.text(rt, &wrapped.text, &f.plain, area, palette::SUBTLE, alpha)?;
                    y += area.h;
                }
                // A thin scroll thumb, only when there is more than fits.
                if *total > player::LYRIC_ROWS {
                    let first_row = player::lyric_row(0);
                    let area_h = player::LYRIC_ROWS as f32 * first_row.h;
                    let thumb_h = (area_h * player::LYRIC_ROWS as f32 / *total as f32).max(12.0);
                    let range = (total - player::LYRIC_ROWS) as f32;
                    let y = first_row.y + (area_h - thumb_h) * (*first as f32 / range);
                    rt.FillRoundedRectangle(
                        &rounded(player::WIDTH - 9.0, y, 3.0, thumb_h, 1.5),
                        &rt.CreateSolidColorBrush(&color_a(palette::HL_MED, alpha), None)?,
                    );
                }
                Ok(())
            }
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

/// The cover's picture scaled to the `size` square whose corner is at `left`, `top`.
unsafe fn cover_brush(
    rt: &ID2D1RenderTarget,
    cover: &Cover,
    left: f32,
    top: f32,
    size: f32,
) -> Result<ID2D1BitmapBrush> {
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
    let k = size / cover.edge as f32;
    brush.SetTransform(&Matrix3x2 {
        M11: k,
        M12: 0.0,
        M21: 0.0,
        M22: k,
        M31: left,
        M32: top,
    });
    Ok(brush)
}

/// The gradient square shown while a track has no cover.
unsafe fn placeholder_brush(
    rt: &ID2D1RenderTarget,
    left: f32,
    top: f32,
    size: f32,
) -> Result<ID2D1LinearGradientBrush> {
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
            startPoint: Vector2 { X: left, Y: top },
            endPoint: Vector2 {
                X: left + size,
                Y: top + size,
            },
        },
        None,
        &gradient,
    )
}
