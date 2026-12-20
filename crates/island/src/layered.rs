//! The Island's surface: Direct2D's software rasterizer draws into a DIB that
//! UpdateLayeredWindow hands to DWM. No GPU device, so no driver memory (ADR 0002).
//!
//! The window is as big as the frame: the Island's pill, or whatever size the morph has
//! reached, centred on the monitor. The DIB is the Island's size at rest and grows to the
//! Player's only while the Player is open or moving, so an idle Island holds no more
//! memory than before the Player existed.

use crate::scene::{Scene, PAUSED_ALPHA};
use island_core::{island, player, window_rect, Rect, View};
use windows::core::Result;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct LayeredSurface {
    hwnd: HWND,
    monitor: Rect,
    dpi: u32,
    dc: HDC,
    bitmap: HBITMAP,
    /// Size of the DIB in pixels.
    capacity: (i32, i32),
    target: ID2D1DCRenderTarget,
    scene: Scene,
}

impl LayeredSurface {
    pub fn new(
        hwnd: HWND,
        monitor: Rect,
        dpi: u32,
        wrapper: std::rc::Rc<crate::text::Wrapper>,
    ) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                ..Default::default()
            })?;
            let dc = CreateCompatibleDC(None);
            let mut surface = Self {
                hwnd,
                monitor,
                dpi,
                dc,
                bitmap: HBITMAP::default(),
                capacity: (0, 0),
                target,
                scene: Scene::new(wrapper)?,
            };
            let at_rest = surface.rect(island::WIDTH, island::HEIGHT);
            surface.resize((at_rest.width, at_rest.height))?;
            Ok(surface)
        }
    }

    /// The window's rectangle for a frame of `w` by `h` DIPs.
    fn rect(&self, w: f32, h: f32) -> Rect {
        window_rect(self.monitor, self.dpi, (w, h))
    }

    /// Swaps the DIB for one of `size` pixels.
    fn resize(&mut self, size: (i32, i32)) -> Result<()> {
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: size.0,
                    biHeight: -size.1,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap =
                CreateDIBSection(Some(self.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(self.dc, bitmap.into());
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
            self.bitmap = bitmap;
            self.capacity = size;
            self.target.BindDC(
                self.dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: size.0,
                    bottom: size.1,
                },
            )
        }
    }

    pub fn draw(&mut self, view: &View) -> Result<()> {
        let (w, h) = view.size();
        let rect = self.rect(w, h);
        // Room for the whole Player while it is there or on its way; the Island's own
        // size at rest.
        let wanted = if view.player.is_some() {
            let full = self.rect(player::WIDTH, player::HEIGHT);
            (full.width, full.height)
        } else {
            let at_rest = self.rect(island::WIDTH, island::HEIGHT);
            (at_rest.width, at_rest.height)
        };
        if wanted != self.capacity {
            self.resize(wanted)?;
        }
        unsafe {
            self.target.BeginDraw();
            // EndDraw must pair with BeginDraw even when the scene fails half way.
            let drawn = self.scene.draw(&self.target, view);
            self.target.EndDraw(None, None)?;
            drawn?;
            // Dimmed while paused, fully lit once the Player (which says "paused" itself)
            // has grown.
            let alpha = if view.paused {
                PAUSED_ALPHA as f32 + (255.0 - PAUSED_ALPHA as f32) * view.morph
            } else {
                255.0
            };
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&POINT {
                    x: rect.x,
                    y: rect.y,
                }),
                Some(&SIZE {
                    cx: rect.width,
                    cy: rect.height,
                }),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha.round() as u8,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                }),
                ULW_ALPHA,
            )
        }
    }
}
