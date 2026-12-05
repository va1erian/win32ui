//! Suspending a control's drawing around a batch of changes.
//!
//! Some common-control messages repaint as they go: `LVM_SETCOLUMNWIDTH`
//! scrolls the columns to its right on screen and erases what that uncovers.
//! During a live window resize that runs on every step, and the window manager
//! can present a frame in the middle of it, showing smeared or blank columns.
//! [`Suspended`] turns drawing off (`WM_SETREDRAW`) for its lifetime and, when
//! dropped, marks the whole control for one repaint instead.

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    RDW_ALLCHILDREN, RDW_FRAME, RDW_INVALIDATE, RDW_NOERASE, RedrawWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{IsWindowVisible, SendMessageW, WM_SETREDRAW};

use crate::hwnd::Hwnd;

use super::raw_hwnd;

/// Drawing of one control, turned off until this guard is dropped.
///
/// A hidden control is left alone: re-enabling drawing through
/// `DefWindowProc` would also make it visible.
pub(crate) struct Suspended {
    hwnd: Option<Hwnd>,
}

impl Suspended {
    /// Stops `hwnd` from drawing (if it is visible) until the guard drops.
    pub(crate) fn new(hwnd: Hwnd) -> Suspended {
        // SAFETY: `IsWindowVisible` only reads the handle's style.
        let visible = unsafe { IsWindowVisible(raw_hwnd(hwnd)) }.as_bool();
        if !visible {
            return Suspended { hwnd: None };
        }
        set_redraw(hwnd, false);
        Suspended { hwnd: Some(hwnd) }
    }
}

impl Drop for Suspended {
    fn drop(&mut self) {
        let Some(hwnd) = self.hwnd else {
            return;
        };
        set_redraw(hwnd, true);
        // SAFETY: `hwnd` is live; a null rectangle and region mean the whole
        // window, and only documented redraw flags are passed. The control
        // paints over every pixel itself, so nothing is erased first.
        unsafe {
            let _ = RedrawWindow(
                Some(raw_hwnd(hwnd)),
                None,
                None,
                RDW_INVALIDATE | RDW_NOERASE | RDW_FRAME | RDW_ALLCHILDREN,
            );
        }
    }
}

fn set_redraw(hwnd: Hwnd, on: bool) {
    // SAFETY: `WM_SETREDRAW` takes a BOOL in `wParam` and no pointers.
    unsafe {
        SendMessageW(
            raw_hwnd(hwnd),
            WM_SETREDRAW,
            Some(WPARAM(usize::from(on))),
            Some(LPARAM(0)),
        );
    }
}
