//! The Island app. Spike: draws a static Island with either renderer.
//!
//! `island [--render gpu|soft] [--redraw-ms N]`. `--redraw-ms` redraws a changing
//! line every N ms to stand in for synced lyrics while measuring.
#![windows_subsystem = "windows"]

mod render_gpu;
mod render_soft;
mod scene;

use island_core::{island_rect, Rect};
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

enum Renderer {
    Gpu(render_gpu::GpuRenderer),
    Soft(render_soft::SoftRenderer),
}

impl Renderer {
    fn draw(&self, line: &str) -> Result<()> {
        match self {
            Renderer::Gpu(r) => r.draw(line),
            Renderer::Soft(r) => r.draw(line),
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn primary_monitor() -> (Rect, u32) {
    unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dpi, mut _y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut _y);
        let r = info.rcMonitor;
        (Rect { x: r.left, y: r.top, width: r.right - r.left, height: r.bottom - r.top }, dpi)
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    let gpu = flag("--render").is_some_and(|v| v == "gpu");
    let redraw_ms: u32 = flag("--redraw-ms").and_then(|v| v.parse().ok()).unwrap_or(0);

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?;
        let class = w!("PineIsland");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });

        let (monitor, dpi) = primary_monitor();
        let rect = island_rect(monitor, dpi);
        let surface = if gpu { WS_EX_NOREDIRECTIONBITMAP } else { WS_EX_LAYERED };
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | surface,
            class,
            w!("Pine Island"),
            WS_POPUP,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            None,
            None,
            Some(instance.into()),
            None,
        )?;

        let renderer = if gpu {
            Renderer::Gpu(render_gpu::GpuRenderer::new(hwnd, rect, dpi)?)
        } else {
            Renderer::Soft(render_soft::SoftRenderer::new(hwnd, rect, dpi)?)
        };
        renderer.draw(scene::PLACEHOLDER_LINE)?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if redraw_ms > 0 {
            SetTimer(Some(hwnd), 1, redraw_ms, None);
        }

        let mut tick = 0u64;
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_TIMER {
                tick += 1;
                renderer.draw(&format!("{} #{tick}", scene::PLACEHOLDER_LINE))?;
                continue;
            }
            DispatchMessageW(&msg);
        }
        Ok(())
    }
}
