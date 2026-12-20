//! The Solid strip: an opaque #191724 band over the Bar's reserved area, drawn while a
//! window is maximized so no wallpaper shows through the gaps between the pills.
//!
//! It is a layered, transparent (click-through), non-activating tool window with no
//! caption, so it never takes a click, the focus or a taskbar button. Its place in the
//! z-order is what matters: directly below the YASB bar window, and below the Island,
//! so the pills and the Island stay on top and clickable.

use island_core::{palette, strip_rect};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("PineIslandStrip");
/// The title YASB gives its bar windows (one per screen).
const BAR_TITLE: &str = "YasbBar";
/// Window class of YASB's bar windows start with this (Qt picks the rest).
const BAR_CLASS_PREFIX: &str = "Qt";

/// What the strip looks for, fixed at start-up. The overrides exist for tests, which must
/// not depend on the YASB or the maximized windows of the machine they run on.
pub struct Settings {
    pub bar_title: String,
    /// With an override title the class is not checked.
    pub check_bar_class: bool,
}

impl Settings {
    pub fn from_env() -> Self {
        match std::env::var("PINE_ISLAND_BAR_TITLE") {
            Ok(title) if !title.is_empty() => Settings {
                bar_title: title,
                check_bar_class: false,
            },
            _ => Settings {
                bar_title: BAR_TITLE.into(),
                check_bar_class: true,
            },
        }
    }
}

pub struct Strip {
    hwnd: Option<HWND>,
    settings: Settings,
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            let brush = CreateSolidBrush(colorref());
            FillRect(dc, &r, brush);
            let _ = DeleteObject(brush.into());
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn colorref() -> COLORREF {
    let [r, g, b] = palette::BASE.unit().map(|c| (c * 255.0).round() as u32);
    COLORREF(r | g << 8 | b << 16)
}

impl Strip {
    pub fn new(settings: Settings) -> Self {
        Strip {
            hwnd: None,
            settings,
        }
    }

    /// Created on first use: an app that never sees a maximized window never pays for it.
    fn window(&mut self) -> Option<HWND> {
        if self.hwnd.is_none() {
            unsafe {
                let instance = GetModuleHandleW(None).ok()?;
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(wndproc),
                    hInstance: instance.into(),
                    lpszClassName: CLASS,
                    ..Default::default()
                });
                let hwnd = CreateWindowExW(
                    WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW
                        | WS_EX_NOACTIVATE
                        | WS_EX_TRANSPARENT
                        | WS_EX_LAYERED,
                    CLASS,
                    w!("Pine Island Strip"),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    Some(instance.into()),
                    None,
                )
                .ok()?;
                // A layered window shows nothing until its attributes are set.
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
                self.hwnd = Some(hwnd);
            }
        }
        self.hwnd
    }

    /// Puts the strip over the Bar's reserved area and in its place in the z-order. Safe to
    /// call again at any time: that is how it finds its place after YASB restarts.
    pub fn show(&mut self, island: HWND) {
        let Some(hwnd) = self.window() else { return };
        let (monitor, dpi) = crate::primary_monitor();
        let r = strip_rect(monitor, dpi);
        unsafe {
            // The Island above the strip whatever the Bar did to the order since.
            if IsWindowVisible(island).as_bool() {
                let _ = SetWindowPos(
                    island,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            // Directly below the Bar; with no Bar yet, at the top, where the Bar will
            // land above it when it appears.
            let after = self.find_bar().unwrap_or(HWND_TOPMOST);
            let _ = SetWindowPos(
                hwnd,
                Some(after),
                r.x,
                r.y,
                r.width,
                r.height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    pub fn hide(&mut self) {
        if let Some(hwnd) = self.hwnd {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    /// The Bar window on the primary monitor, topmost first.
    fn find_bar(&self) -> Option<HWND> {
        struct Search<'a> {
            settings: &'a Settings,
            monitor: Rect2,
            found: Option<HWND>,
        }
        type Rect2 = island_core::Rect;
        unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
            let search = &mut *(lparam.0 as *mut Search);
            if !IsWindowVisible(hwnd).as_bool() {
                return true.into();
            }
            let mut title = [0u16; 64];
            let n = GetWindowTextW(hwnd, &mut title) as usize;
            if String::from_utf16_lossy(&title[..n]) != search.settings.bar_title {
                return true.into();
            }
            if search.settings.check_bar_class {
                let mut class = [0u16; 64];
                let n = GetClassNameW(hwnd, &mut class) as usize;
                if !String::from_utf16_lossy(&class[..n]).starts_with(BAR_CLASS_PREFIX) {
                    return true.into();
                }
            }
            // One bar per screen: the one that starts on the primary monitor.
            let mut r = RECT::default();
            let m = search.monitor;
            if GetWindowRect(hwnd, &mut r).is_ok()
                && r.left < m.x + m.width
                && r.right > m.x
                && r.top < m.y + m.height
                && r.bottom > m.y
                && r.top < m.y + m.height / 4
            {
                search.found = Some(hwnd);
                return false.into();
            }
            true.into()
        }
        let (monitor, _) = crate::primary_monitor();
        let mut search = Search {
            settings: &self.settings,
            monitor,
            found: None,
        };
        unsafe {
            let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut _ as isize));
        }
        search.found
    }
}
