//! Esc and outside clicks for a window that never takes focus.
//!
//! The Island is non-activating, so a closing key or a click elsewhere never reaches it.
//! While the Player is open, two low-level hooks on the UI thread watch for both and post
//! them to the window. They exist only while the Player is open, so an Island at rest
//! costs nothing and sees nothing. Esc is swallowed (the app underneath never gets it);
//! clicks go through, so the click that closes the Player also does its job elsewhere.

use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Posted to the window: a mouse button went down outside it.
pub const WM_OUTSIDE_CLICK: u32 = WM_APP + 2;
/// Posted to the window: Esc was pressed.
pub const WM_ESCAPE: u32 = WM_APP + 3;

const VK_ESCAPE: u32 = 0x1b;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static MOUSE: AtomicIsize = AtomicIsize::new(0);
static KEYBOARD: AtomicIsize = AtomicIsize::new(0);

fn window() -> HWND {
    HWND(WINDOW.load(Ordering::SeqCst) as *mut _)
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let down = matches!(
        wparam.0 as u32,
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
    );
    if code >= 0 && down {
        let at = (*(lparam.0 as *const MSLLHOOKSTRUCT)).pt;
        let mut r = RECT::default();
        let inside = GetWindowRect(window(), &mut r).is_ok()
            && at.x >= r.left
            && at.x < r.right
            && at.y >= r.top
            && at.y < r.bottom;
        if !inside {
            let _ = PostMessageW(Some(window()), WM_OUTSIDE_CLICK, WPARAM(0), LPARAM(0));
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let key = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        // A bare Esc only: Ctrl+Shift+Esc, Ctrl+Esc and Alt+Esc are the system's.
        let modified = [0x11, 0x12, 0x10, 0x5b, 0x5c]
            .iter()
            .any(|vk| GetAsyncKeyState(*vk) < 0);
        if key.vkCode == VK_ESCAPE && !modified {
            if matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
                let _ = PostMessageW(Some(window()), WM_ESCAPE, WPARAM(0), LPARAM(0));
            }
            // Down and up both: the app underneath must not see half an Esc.
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// Starts watching for Esc and outside clicks on behalf of `hwnd`. Idempotent.
pub fn install(hwnd: HWND) {
    WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
    unsafe {
        let module = GetModuleHandleW(None).ok().map(|m| m.into());
        if MOUSE.load(Ordering::SeqCst) == 0 {
            if let Ok(h) = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module, 0) {
                MOUSE.store(h.0 as isize, Ordering::SeqCst);
            }
        }
        if KEYBOARD.load(Ordering::SeqCst) == 0 {
            if let Ok(h) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), module, 0) {
                KEYBOARD.store(h.0 as isize, Ordering::SeqCst);
            }
        }
    }
}

/// Stops watching. Idempotent.
pub fn remove() {
    for slot in [&MOUSE, &KEYBOARD] {
        let raw = slot.swap(0, Ordering::SeqCst);
        if raw != 0 {
            unsafe {
                let _ = UnhookWindowsHookEx(HHOOK(raw as *mut _));
            }
        }
    }
}

/// Both hooks are in place: a Player with only half of them would close on one input and
/// not the other, so a half-installed state counts as not installed and is retried.
pub fn installed() -> bool {
    MOUSE.load(Ordering::SeqCst) != 0 && KEYBOARD.load(Ordering::SeqCst) != 0
}
