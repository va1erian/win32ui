//! A subclass that stops a control erasing its own background.
//!
//! Some common controls (the list view's header) erase with their class brush,
//! white, before `WM_PAINT` paints them in the theme's colours. While a window
//! is being resized or a splitter dragged, the window manager can present a
//! frame between the two, flashing a white block. A control whose paint covers
//! every pixel itself gets this subclass so the erase is skipped.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::DefSubclassProc;
use windows::Win32::UI::WindowsAndMessaging::WM_ERASEBKGND;

use crate::hwnd::Hwnd;

const NO_ERASE_SUBCLASS_ID: usize = 0x776e_6f65; // "wnoe"

/// Makes `hwnd` skip `WM_ERASEBKGND`. Only for a control whose paint fills its
/// whole client area; returns whether the subclass was installed. It holds no
/// state, so it needs no removal: it goes away with the window.
pub(crate) fn install(hwnd: Hwnd) -> bool {
    super::window::set_subclass(hwnd, Some(no_erase_proc), NO_ERASE_SUBCLASS_ID, 0)
}

/// The subclass procedure: reports the background as erased.
///
/// # Safety
/// Called by Windows for a window subclassed by [`install`]; it reads no
/// reference data.
unsafe extern "system" fn no_erase_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _refdata: usize,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    // SAFETY: forward to the subclass chain's original window procedure.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
