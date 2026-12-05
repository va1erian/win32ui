//! Edit behaviour that needs a real window: the UTF-16 text round trip,
//! `CRLF`/`LF` normalisation for multi-line text, selection editing and the
//! size/limit builders.

#![cfg(windows)]

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::run_app_with_watchdog;
use win32ui::prelude::*;

// For testing WS_EX_CLIENTEDGE flag.
use core::ffi::c_void;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, WS_EX_CLIENTEDGE};

enum Msg {
    Start,
}

struct EditApp;

impl App for EditApp {
    type Msg = Msg;

    fn update(&mut self, _msg: Msg, ui: &mut Ui<Msg>) {
        ui.quit();
    }
}

/// Runs `f` against a fresh widget-layer window and reports whether it passed
/// its assertions. `None` when the session cannot create windows at all.
fn check(name: &str, f: impl FnOnce(&mut Ui<Msg>) -> bool + 'static) -> Option<bool> {
    let passed = Rc::new(Cell::new(false));
    let passed_for_make = Rc::clone(&passed);
    let run = run_app_with_watchdog(name, move |ui| {
        passed_for_make.set(f(ui));
        ui.emit(Msg::Start);
        EditApp
    })?;
    assert!(!run.timed_out, "the watchdog fired before the app quit");
    Some(passed.get())
}

/// A single-line edit round-trips CJK, astral-plane emoji and combining marks,
/// and supports selection editing.
#[test]
fn single_line_text_and_selection_round_trip() {
    let Some(passed) = check("win32ui.edit.text", |ui| {
        let Ok(edit) = Edit::single_line(ui) else {
            return false;
        };
        let mut ok = true;

        edit.set_text("日本語 🎵 e\u{301}");
        ok &= edit.text() == "日本語 🎵 e\u{301}";
        ok &= edit.selection() == (0..0);

        edit.set_text("hello world");
        edit.select_all();
        ok &= edit.selection() == (0..11);
        edit.set_selection(0..5);
        ok &= edit.selection() == (0..5);
        edit.replace_selection("bye");
        ok &= edit.text() == "bye world";

        ok
    }) else {
        return;
    };
    assert!(passed, "single-line text or selection round trip failed");
}

/// Multi-line text is normalised: the widget takes and returns `LF`, the native
/// control stores `CRLF`.
#[test]
fn multi_line_normalises_newlines() {
    let Some(passed) = check("win32ui.edit.multiline", |ui| {
        let Ok(edit) = Edit::multi_line(ui) else {
            return false;
        };
        let mut ok = true;
        ok &= edit.is_multiline();

        edit.set_text("a\nb\nc");
        ok &= edit.text() == "a\nb\nc";

        edit.set_text("日本語\n🎵\ne\u{301}\n");
        ok &= edit.text() == "日本語\n🎵\ne\u{301}\n";

        edit.set_word_wrap(false);
        edit.set_word_wrap(true);
        ok &= edit.text() == "日本語\n🎵\ne\u{301}\n";

        ok
    }) else {
        return;
    };
    assert!(passed, "multi-line newline normalisation failed");
}

/// `EM_LIMITTEXT` caps the text, and the width/read-only/number builders are
/// usable after construction.
#[test]
fn builders_limit_the_text() {
    let Some(passed) = check("win32ui.edit.builders", |ui| {
        let Ok(edit) = Edit::single_line(ui) else {
            return false;
        };
        let edit = edit
            .cue("Search")
            .max_length(3)
            .read_only(false)
            .number_only(true);
        // `EM_LIMITTEXT` caps text a user inserts; `WM_SETTEXT` (used by
        // `set_text`) bypasses it, so insert through the selection instead.
        edit.set_selection(0..0);
        edit.replace_selection("abcdef");
        edit.text().chars().count() == 3
    }) else {
        return;
    };
    assert!(passed, "the text limit or a builder did not apply");
}

/// A password edit is the native `EDIT` with `ES_PASSWORD`; `HasText` still
/// reads the real text.
#[test]
fn password_edit_holds_text() {
    let Some(passed) = check("win32ui.edit.password", |ui| {
        let Ok(edit) = Edit::password(ui) else {
            return false;
        };
        edit.set_text("hunter2");
        edit.text() == "hunter2"
    }) else {
        return;
    };
    assert!(passed, "the password edit did not keep its text");
}

/// Helper to check if a control has the WS_EX_CLIENTEDGE flag set.
fn has_client_edge(hwnd: win32ui::Hwnd) -> bool {
    // SAFETY: GetWindowLongPtrW only reads the window's extended style bits.
    let style = unsafe { GetWindowLongPtrW(HWND(hwnd.raw() as *mut c_void), GWL_EXSTYLE) } as u32;
    style & WS_EX_CLIENTEDGE.0 != 0
}

/// Multi-line edit has WS_EX_CLIENTEDGE set in light mode and cleared in dark
/// mode. Single-line edit never has it. Switching theme at runtime toggles it.
#[test]
fn multi_line_client_edge_follows_theme() {
    let Some(passed) = check("win32ui.edit.client_edge", |ui| {
        let Ok(single) = Edit::single_line(ui) else {
            return false;
        };
        let Ok(multi) = Edit::multi_line(ui) else {
            return false;
        };
        let mut ok = true;

        // Single-line edit never has client edge.
        ok &= !has_client_edge(single.control().hwnd());

        // Multi-line edit starts with light theme, so should have client edge.
        ok &= has_client_edge(multi.control().hwnd());

        // Applying dark theme removes client edge from multi-line edit.
        let dark = Theme::dark();
        multi.apply_theme(&dark);
        ok &= !has_client_edge(multi.control().hwnd());

        // Applying light theme restores client edge on multi-line edit.
        let light = Theme::light();
        multi.apply_theme(&light);
        ok &= has_client_edge(multi.control().hwnd());

        // Single-line edit stays without client edge after theme change.
        single.apply_theme(&dark);
        ok &= !has_client_edge(single.control().hwnd());

        ok
    }) else {
        return;
    };
    assert!(
        passed,
        "multi-line client edge did not follow theme correctly"
    );
}

/// The client area of `hwnd` relative to its window rectangle: `(top gap,
/// client height, bottom gap)`, in pixels.
fn vertical_geometry(hwnd: win32ui::Hwnd) -> (i32, i32, i32) {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::MapWindowPoints;
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect};

    let hwnd = HWND(hwnd.raw() as *mut c_void);
    let (mut window, mut client) = (RECT::default(), RECT::default());
    let mut corners = [POINT::default(); 2];
    // SAFETY: the rectangles and corners are valid out-pointers for a live
    // window; the client corners are mapped to screen coordinates.
    unsafe {
        GetWindowRect(hwnd, &mut window).expect("window rect");
        GetClientRect(hwnd, &mut client).expect("client rect");
        corners[1] = POINT {
            x: client.right,
            y: client.bottom,
        };
        MapWindowPoints(Some(hwnd), None, &mut corners);
    }
    (
        corners[0].y - window.top,
        client.bottom,
        window.bottom - corners[1].y,
    )
}

/// The height of one line of `hwnd`'s font, in pixels.
fn font_line_height(hwnd: win32ui::Hwnd) -> i32 {
    use windows::Win32::Graphics::Gdi::{
        GetDC, GetTextMetricsW, HFONT, ReleaseDC, SelectObject, TEXTMETRICW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_GETFONT};

    let hwnd = HWND(hwnd.raw() as *mut c_void);
    // SAFETY: the DC is released below and the edit's font is selected only
    // for the metrics query.
    unsafe {
        let font = HFONT(SendMessageW(hwnd, WM_GETFONT, None, None).0 as *mut c_void);
        let dc = GetDC(Some(hwnd));
        let previous = SelectObject(dc, font.into());
        let mut metrics = TEXTMETRICW::default();
        let _ = GetTextMetricsW(dc, &mut metrics);
        SelectObject(dc, previous);
        ReleaseDC(Some(hwnd), dc);
        metrics.tmHeight
    }
}

/// Prints `hwnd`'s frame (`WM_PRINT` with `PRF_NONCLIENT`) into a zeroed
/// top-down 32-bpp DIB and returns its size and `0x00RRGGBB` pixels.
fn print_frame(hwnd: win32ui::Hwnd) -> (i32, i32, Vec<u32>) {
    use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, PRF_NONCLIENT, SendMessageW, WM_PRINT,
    };

    let hwnd = HWND(hwnd.raw() as *mut c_void);
    let mut window = RECT::default();
    // SAFETY: `window` is a valid out-pointer for a live window.
    unsafe { GetWindowRect(hwnd, &mut window).expect("window rect") };
    let (width, height) = (window.right - window.left, window.bottom - window.top);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the DIB and memory DC are created, used and freed here; `bits`
    // points at `width * height` pixels while the DIB lives.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits = core::ptr::null_mut();
        let dib = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .expect("dib section");
        let previous = SelectObject(dc, dib.into());
        SendMessageW(
            hwnd,
            WM_PRINT,
            Some(WPARAM(dc.0 as usize)),
            Some(LPARAM(PRF_NONCLIENT as isize)),
        );
        let pixels = std::slice::from_raw_parts(bits as *const u32, (width * height) as usize)
            .iter()
            .map(|pixel| pixel & 0x00FF_FFFF)
            .collect();
        SelectObject(dc, previous);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(dc);
        (width, height, pixels)
    }
}

/// `COLOR_WINDOWFRAME` as a DIB pixel (`0x00RRGGBB`).
fn window_frame_pixel() -> u32 {
    use windows::Win32::Graphics::Gdi::{COLOR_WINDOWFRAME, GetSysColor};

    // SAFETY: `GetSysColor` only reads a system colour.
    let bgr = unsafe { GetSysColor(COLOR_WINDOWFRAME) };
    ((bgr & 0xFF) << 16) | (bgr & 0xFF00) | ((bgr >> 16) & 0xFF)
}

/// A single-line edit taller than its font centres one line vertically: the
/// client area is one line high, with the spare height split evenly above and
/// below. A multi-line edit keeps its whole client area.
#[test]
fn single_line_text_is_centred_vertically() {
    let Some(passed) = check("win32ui.edit.vcenter", |ui| {
        let Ok(single) = Edit::single_line(ui) else {
            return false;
        };
        let Ok(multi) = Edit::multi_line(ui) else {
            return false;
        };
        ui.set_layout(
            Layout::column()
                .item(single.height(dip(40.0)))
                .item(multi.height(dip(80.0))),
        );
        let mut ok = true;

        let line = font_line_height(single.control().hwnd());
        let (top, height, bottom) = vertical_geometry(single.control().hwnd());
        ok &= line > 0 && height == line;
        ok &= (top - bottom).abs() <= 1;

        // The border sits at the window's edge and the padding between it
        // and the line is painted in one (non-border) background colour.
        let (width, height, pixels) = print_frame(single.control().hwnd());
        let at = |x: i32, y: i32| pixels[(y * width + x) as usize];
        let frame = window_frame_pixel();
        ok &= [
            at(0, height / 2),
            at(width / 2, 0),
            at(width / 2, height - 1),
        ]
        .iter()
        .all(|&pixel| pixel == frame);
        let (above, below) = (at(width / 2, top - 1), at(width / 2, height - bottom));
        ok &= above == below && above != frame && above != 0;

        // Only the frame (a border, plus the light theme's client edge) sits
        // above a multi-line edit's text.
        let (top, height, _) = vertical_geometry(multi.control().hwnd());
        ok &= height > 2 * line && top <= 4;

        ok
    }) else {
        return;
    };
    assert!(passed, "the single-line edit's line is not centred");
}
