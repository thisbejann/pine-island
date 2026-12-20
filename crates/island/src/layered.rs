//! The Island's surface: Direct2D's software rasterizer draws into a DIB that
//! UpdateLayeredWindow hands to DWM. No GPU device, so no driver memory (ADR 0002).

use crate::scene::{Scene, PAUSED_ALPHA};
use island_core::{Rect, View};
use windows::core::Result;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct LayeredSurface {
    hwnd: HWND,
    rect: Rect,
    dc: HDC,
    target: ID2D1DCRenderTarget,
    scene: Scene,
}

impl LayeredSurface {
    pub fn new(hwnd: HWND, rect: Rect, dpi: u32) -> Result<Self> {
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
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: rect.width,
                    biHeight: -rect.height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(dc, bitmap.into());
            target.BindDC(
                dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: rect.width,
                    bottom: rect.height,
                },
            )?;
            Ok(Self {
                hwnd,
                rect,
                dc,
                target,
                scene: Scene::new()?,
            })
        }
    }

    pub fn draw(&self, view: &View) -> Result<()> {
        unsafe {
            self.target.BeginDraw();
            // EndDraw must pair with BeginDraw even when the scene fails half way.
            let drawn = self.scene.draw(&self.target, view);
            self.target.EndDraw(None, None)?;
            drawn?;
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&POINT {
                    x: self.rect.x,
                    y: self.rect.y,
                }),
                Some(&SIZE {
                    cx: self.rect.width,
                    cy: self.rect.height,
                }),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: if view.paused { PAUSED_ALPHA } else { 255 },
                    AlphaFormat: AC_SRC_ALPHA as u8,
                }),
                ULW_ALPHA,
            )
        }
    }
}
