//! When the Island app wakes next: a high-resolution waitable timer that the message loop
//! waits on beside its messages. WM_TIMER only fires on the system's 15.6 ms tick and
//! behind every other message, so the morph got a frame every one to three ticks; this
//! timer lands each frame on the display's next refresh instead (ADR 0005).

use std::time::Duration;
use windows::core::Result;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::*;

pub struct Pacer {
    timer: HANDLE,
}

impl Pacer {
    pub fn new() -> Result<Self> {
        let timer = unsafe {
            CreateWaitableTimerExW(
                None,
                None,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )?
        };
        Ok(Pacer { timer })
    }

    /// Signalled when the wake-up is due; the wait resets it.
    pub fn handle(&self) -> HANDLE {
        self.timer
    }

    pub fn wake_after(&self, after: Duration) {
        // Negative: relative, in 100 ns units.
        let due = -((after.as_nanos() / 100).clamp(1, i64::MAX as u128) as i64);
        unsafe {
            let _ = SetWaitableTimer(self.timer, &due, 0, None, None, false);
        }
    }

    /// Wakes just after the display's next refresh, so a frame drawn then is composed at
    /// the one after; `fallback` when DWM cannot say when that is.
    pub fn wake_next_frame(&self, fallback: Duration) {
        self.wake_after(until_next_refresh().unwrap_or(fallback));
    }

    pub fn cancel(&self) {
        unsafe {
            let _ = CancelWaitableTimer(self.timer);
            // Cancelling leaves a timer that already fired signalled: take that wake-up too.
            let _ = WaitForSingleObject(self.timer, 0);
        }
    }
}

impl Drop for Pacer {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.timer);
        }
    }
}

/// How far past a refresh a frame's wake-up aims, so timer jitter never lands it just
/// before one and draws twice for the same refresh.
const AFTER_REFRESH: Duration = Duration::from_micros(500);

fn until_next_refresh() -> Option<Duration> {
    unsafe {
        let mut info = DWM_TIMING_INFO {
            cbSize: size_of::<DWM_TIMING_INFO>() as u32,
            ..Default::default()
        };
        DwmGetCompositionTimingInfo(HWND::default(), &mut info).ok()?;
        let (mut now, mut freq) = (0i64, 0i64);
        QueryPerformanceCounter(&mut now).ok()?;
        QueryPerformanceFrequency(&mut freq).ok()?;
        let period = info.qpcRefreshPeriod as i128;
        if period <= 0 || freq <= 0 {
            return None;
        }
        let since = (now as i128 - info.qpcVBlank as i128).rem_euclid(period);
        let ticks = period - since;
        Some(Duration::from_nanos((ticks * 1_000_000_000 / freq as i128) as u64) + AFTER_REFRESH)
    }
}
