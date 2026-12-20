//! Is a window on the Bar's monitor maximized?
//!
//! Event-driven: WinEvent hooks (foreground, minimize, location, show/hide/destroy,
//! cloak) wake the window, which re-checks after a short quiet moment so a burst of
//! events costs one check. With nothing happening on the desktop nothing runs at all.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TIMER: usize = 4;
/// Events that arrive within this long of the first one share one check.
const QUIET_MS: u32 = 40;
/// Shell windows that span the monitor but are not apps.
const SHELL_CLASSES: [&str; 3] = ["Progman", "WorkerW", "Shell_TrayWnd"];

static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// The maximized window the last check found: its restore or close must trigger a check.
static TRACKED: AtomicIsize = AtomicIsize::new(0);
static PENDING: AtomicBool = AtomicBool::new(false);
/// With this set, only windows whose title starts with it count (tests).
static TITLE_PREFIX: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

fn is_top_level(hwnd: HWND) -> bool {
    unsafe { GetAncestor(hwnd, GA_ROOT) == hwnd }
}

fn ours(hwnd: HWND) -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    let tracked = hwnd.0 as isize == TRACKED.load(Ordering::Relaxed);
    let relevant = match event {
        EVENT_SYSTEM_FOREGROUND | EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_MINIMIZEEND => true,
        // Only a window that is, or just stopped being, maximized: dragging and resizing
        // ordinary windows costs nothing.
        EVENT_OBJECT_LOCATIONCHANGE => tracked || (IsZoomed(hwnd).as_bool() && is_top_level(hwnd)),
        // A destroyed window is gone: its handle can no longer be asked anything.
        EVENT_OBJECT_DESTROY => tracked,
        _ => tracked || (is_top_level(hwnd) && !ours(hwnd)),
    };
    if relevant && !PENDING.swap(true, Ordering::SeqCst) {
        let window = HWND(WINDOW.load(Ordering::SeqCst) as *mut _);
        SetTimer(Some(window), TIMER, QUIET_MS, None);
    }
}

/// Starts watching on behalf of `window`, and asks for a first check. The hooks end with
/// the process.
pub fn install(window: HWND) {
    WINDOW.store(window.0 as isize, Ordering::SeqCst);
    TITLE_PREFIX.get_or_init(|| {
        std::env::var("PINE_ISLAND_MAXIMIZED_TITLE_PREFIX")
            .ok()
            .filter(|p| !p.is_empty())
    });
    let hook = |min: u32, max: u32| unsafe {
        let _ = SetWinEventHook(min, max, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT);
    };
    hook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND);
    hook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND);
    hook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE);
    hook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE);
    hook(EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED);
    PENDING.store(true, Ordering::SeqCst);
    unsafe {
        SetTimer(Some(window), TIMER, QUIET_MS, None);
    }
}

/// The quiet moment is over: the caller checks now.
pub fn due() {
    PENDING.store(false, Ordering::SeqCst);
    unsafe {
        let _ = KillTimer(Some(HWND(WINDOW.load(Ordering::SeqCst) as *mut _)), TIMER);
    }
}

struct Search {
    monitor: HMONITOR,
    prefix: Option<&'static str>,
    found: HWND,
}

unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    let search = &mut *(lparam.0 as *mut Search);
    if !IsWindowVisible(hwnd).as_bool()
        || IsIconic(hwnd).as_bool()
        || !IsZoomed(hwnd).as_bool()
        || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
        || ours(hwnd)
    {
        return true.into();
    }
    // Cloaked: a suspended UWP window, or one on another virtual desktop.
    let mut cloaked = 0u32;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut _ as *mut _,
        size_of::<u32>() as u32,
    )
    .is_ok()
        && cloaked != 0
    {
        return true.into();
    }
    let mut class = [0u16; 64];
    let n = GetClassNameW(hwnd, &mut class) as usize;
    let class = String::from_utf16_lossy(&class[..n]);
    if SHELL_CLASSES.contains(&class.as_str()) {
        return true.into();
    }
    if MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) != search.monitor {
        return true.into();
    }
    if let Some(prefix) = search.prefix {
        let mut title = [0u16; 128];
        let n = GetWindowTextW(hwnd, &mut title) as usize;
        if !String::from_utf16_lossy(&title[..n]).starts_with(prefix) {
            return true.into();
        }
    }
    search.found = hwnd;
    false.into()
}

/// Is a window on the primary monitor maximized? Not a minimized one, not the shell, not
/// a tool window, not one that is cloaked.
pub fn active() -> bool {
    let mut search = Search {
        monitor: unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) },
        prefix: TITLE_PREFIX.get().and_then(|p| p.as_deref()),
        found: HWND::default(),
    };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut _ as isize));
    }
    TRACKED.store(search.found.0 as isize, Ordering::Relaxed);
    !search.found.is_invalid()
}
