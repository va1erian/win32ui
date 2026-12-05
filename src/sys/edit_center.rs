//! Vertical centring for a single-line `EDIT`, which owns its border.
//!
//! A single-line edit always draws its text (and its cue banner) at the top of
//! its client area, and `EM_SETRECT` only works on multi-line edits. The
//! themed edit also draws its `WS_BORDER` frame inside its client area, so the
//! frame would follow a shrunken client. The edit is therefore created without
//! `WS_BORDER`, and this stateless subclass takes the frame into the
//! non-client area: `WM_NCCALCSIZE` insets the client by the border on every
//! side and then shrinks it to one line of the edit's current font, centred.
//! After `WM_NCPAINT` and `WM_PRINT` (which the opaque glass painting uses) it
//! draws the border in `COLOR_WINDOWFRAME`, the colour the themed edit used,
//! and fills the padding with the edit's own background (the parent's
//! `WM_CTLCOLOREDIT`/`WM_CTLCOLORSTATIC` brush). The padding hit-tests as
//! client, so a click anywhere in the box focuses it with the I-beam cursor.
//!
//! All `unsafe` in this crate lives under `sys`; every block below carries a
//! `// SAFETY:` note.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_WINDOWFRAME, FillRect, FrameRect, GetDC, GetSysColorBrush, GetTextMetricsW, GetWindowDC,
    HBRUSH, HDC, HFONT, MapWindowPoints, RDW_FRAME, RDW_INVALIDATE, RedrawWindow, ReleaseDC,
    SelectObject, TEXTMETRICW,
};
use windows::Win32::UI::Controls::EM_SETREADONLY;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    ES_READONLY, GWL_STYLE, GetClientRect, GetParent, GetWindowLongPtrW, GetWindowRect, HTBORDER,
    HTCLIENT, HTNOWHERE, NCCALCSIZE_PARAMS, PRF_NONCLIENT, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowPos, WM_CTLCOLOREDIT,
    WM_CTLCOLORSTATIC, WM_ENABLE, WM_GETFONT, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST,
    WM_NCPAINT, WM_PRINT, WM_SETFONT, WM_THEMECHANGED,
};

use crate::hwnd::Hwnd;

use super::raw_hwnd;

const CENTER_SUBCLASS_ID: usize = 0x7663_6e74; // "vcnt"

/// The border's thickness, in pixels: the one-pixel `WS_BORDER` frame it
/// replaces.
const BORDER: i32 = 1;
/// Extra space between the border and the text at each side, in pixels, so
/// the text starts where it did when the themed edit drew the border.
const TEXT_INSET: i32 = 1;

/// Draws `hwnd`'s border and centres its single line of text vertically. The
/// edit must be created without `WS_BORDER`. Returns whether the subclass was
/// installed; it removes itself when the edit is destroyed.
pub(crate) fn install(hwnd: Hwnd) -> bool {
    let raw = raw_hwnd(hwnd);
    // SAFETY: `raw` is a live edit; the subclass keeps no state and removes
    // itself on `WM_NCDESTROY`.
    let installed =
        unsafe { SetWindowSubclass(raw, Some(center_proc), CENTER_SUBCLASS_ID, 0) }.as_bool();
    if installed {
        refresh_frame(raw);
    }
    installed
}

/// Has Windows recompute the frame, so the centring follows a new font.
fn refresh_frame(hwnd: HWND) {
    // SAFETY: only the frame is recomputed; position, size, z-order and
    // activation are left as they are.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Repaints the frame, whose background follows the theme and the edit's
/// enabled and read-only states.
fn redraw_frame(hwnd: HWND) {
    // SAFETY: only invalidates `hwnd`'s own frame.
    unsafe {
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_FRAME | RDW_INVALIDATE);
    }
}

/// The height of one line of the edit's current font, in pixels.
fn line_height(hwnd: HWND) -> i32 {
    // SAFETY: the DC is released below; the edit's font (or the stock font
    // when it has none) is selected only for `GetTextMetricsW` and restored.
    unsafe {
        let font = HFONT(SendMessageW(hwnd, WM_GETFONT, None, None).0 as *mut _);
        let dc = GetDC(Some(hwnd));
        if dc.is_invalid() {
            return 0;
        }
        let previous = (!font.is_invalid()).then(|| SelectObject(dc, font.into()));
        let mut metrics = TEXTMETRICW::default();
        let ok = GetTextMetricsW(dc, &mut metrics).as_bool();
        if let Some(previous) = previous {
            SelectObject(dc, previous);
        }
        ReleaseDC(Some(hwnd), dc);
        if ok { metrics.tmHeight } else { 0 }
    }
}

/// Insets `rect` by the border (and the text inset at the sides) and then to
/// one centred `line` (when it is taller than that).
fn center_line(rect: &mut RECT, line: i32) {
    rect.left += BORDER + TEXT_INSET;
    rect.top += BORDER;
    rect.right = (rect.right - BORDER - TEXT_INSET).max(rect.left);
    rect.bottom = (rect.bottom - BORDER).max(rect.top);
    let spare = rect.bottom - rect.top - line;
    if line > 0 && spare > 0 {
        rect.top += spare / 2;
        rect.bottom = rect.top + line;
    }
}

/// Shrinks the client rectangle Windows proposes (the first `RECT` behind
/// `lparam` in both forms of `WM_NCCALCSIZE`).
///
/// # Safety
/// `lparam` must be the `lparam` of a `WM_NCCALCSIZE` for `hwnd`.
unsafe fn shrink_client(hwnd: HWND, lparam: LPARAM) {
    // SAFETY: with `wparam` TRUE `lparam` is an `NCCALCSIZE_PARAMS*` whose
    // first member is the proposed client `RECT`; with FALSE it is a `RECT*`.
    // Either way the first rectangle is valid and writable for this message.
    let rect = unsafe { &mut *(*(lparam.0 as *mut NCCALCSIZE_PARAMS)).rgrc.as_mut_ptr() };
    center_line(rect, line_height(hwnd));
}

/// The brush the parent gives the edit's background, as it does for the
/// edit's own painting: `WM_CTLCOLORSTATIC` when read-only or disabled.
fn background(hwnd: HWND, dc: HDC) -> HBRUSH {
    // SAFETY: only reads `hwnd`'s style and enabled state and asks its parent
    // for a brush with the live DC `dc`, as the edit itself does.
    unsafe {
        let read_only = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & ES_READONLY as u32 != 0;
        let msg = if read_only || !IsWindowEnabled(hwnd).as_bool() {
            WM_CTLCOLORSTATIC
        } else {
            WM_CTLCOLOREDIT
        };
        let Ok(parent) = GetParent(hwnd) else {
            return HBRUSH::default();
        };
        let brush = SendMessageW(
            parent,
            msg,
            Some(WPARAM(dc.0 as usize)),
            Some(LPARAM(hwnd.0 as isize)),
        );
        HBRUSH(brush.0 as *mut _)
    }
}

/// Paints the frame into `dc`, a DC whose origin is the window's top-left
/// corner: the border at the window's edge and the edit's background between
/// it and the client area. Only system and parent-owned brushes are used, so
/// a paint creates no GDI objects.
fn paint_frame(hwnd: HWND, dc: HDC) {
    let (mut window, mut client) = (RECT::default(), RECT::default());
    // SAFETY: both rectangles are valid out-pointers for a live window; the
    // client rectangle's two corners are mapped to screen coordinates in place.
    unsafe {
        if GetWindowRect(hwnd, &mut window).is_err() || GetClientRect(hwnd, &mut client).is_err() {
            return;
        }
        let corners = std::slice::from_raw_parts_mut(&mut client as *mut RECT as *mut _, 2);
        MapWindowPoints(Some(hwnd), None, corners);
    }
    let (width, height) = (window.right - window.left, window.bottom - window.top);
    let client = RECT {
        left: client.left - window.left,
        top: client.top - window.top,
        right: client.right - window.left,
        bottom: client.bottom - window.top,
    };
    let inner = RECT {
        left: BORDER,
        top: BORDER,
        right: width - BORDER,
        bottom: height - BORDER,
    };
    let padding = [
        RECT {
            bottom: client.top,
            ..inner
        },
        RECT {
            top: client.bottom,
            ..inner
        },
        RECT {
            right: client.left,
            ..inner
        },
        RECT {
            left: client.right,
            ..inner
        },
    ];
    let background = background(hwnd, dc);
    // SAFETY: `dc` is live for the calls and every rectangle is valid; the
    // system colour brush needs no release.
    unsafe {
        let border = GetSysColorBrush(COLOR_WINDOWFRAME);
        let outer = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        FrameRect(dc, &outer, border);
        if !background.is_invalid() {
            for rect in padding
                .iter()
                .filter(|rect| rect.right > rect.left && rect.bottom > rect.top)
            {
                FillRect(dc, rect, background);
            }
        }
    }
}

/// The subclass procedure installed by [`install`].
///
/// # Safety
/// Called by Windows for the subclass installed by `install`; it keeps no
/// state and removes itself on `WM_NCDESTROY`.
unsafe extern "system" fn center_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _refdata: usize,
) -> LRESULT {
    // SAFETY: forward to the subclass chain's original window procedure.
    let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    match msg {
        // SAFETY: `lparam` is this `WM_NCCALCSIZE`'s own parameter.
        WM_NCCALCSIZE => unsafe { shrink_client(hwnd, lparam) },
        WM_NCPAINT => {
            // SAFETY: the window DC is released right after the paint.
            unsafe {
                let dc = GetWindowDC(Some(hwnd));
                if !dc.is_invalid() {
                    paint_frame(hwnd, dc);
                    ReleaseDC(Some(hwnd), dc);
                }
            }
        }
        WM_PRINT if lparam.0 as u32 & PRF_NONCLIENT as u32 != 0 => {
            paint_frame(hwnd, HDC(wparam.0 as *mut _));
        }
        WM_NCHITTEST if result.0 == HTBORDER as isize || result.0 == HTNOWHERE as isize => {
            return LRESULT(HTCLIENT as isize);
        }
        WM_SETFONT => refresh_frame(hwnd),
        WM_THEMECHANGED | WM_ENABLE | EM_SETREADONLY => redraw_frame(hwnd),
        WM_NCDESTROY => {
            // SAFETY: removes this stateless subclass from the dying window.
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(center_proc), CENTER_SUBCLASS_ID);
            }
        }
        _ => {}
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(top: i32, bottom: i32) -> RECT {
        RECT {
            left: 0,
            top,
            right: 100,
            bottom,
        }
    }

    #[test]
    fn the_line_is_centred_inside_the_border_with_an_odd_pixel_below() {
        let mut client = rect(0, 30);
        center_line(&mut client, 17);
        assert_eq!((client.left, client.right), (2, 98));
        assert_eq!((client.top, client.bottom), (6, 23));
    }

    #[test]
    fn a_box_no_taller_than_the_line_only_loses_the_border() {
        let mut client = rect(0, 20);
        center_line(&mut client, 18);
        assert_eq!((client.top, client.bottom), (1, 19));
        let mut client = rect(0, 20);
        center_line(&mut client, 0);
        assert_eq!((client.top, client.bottom), (1, 19));
    }
}
