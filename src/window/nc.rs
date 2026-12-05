#![forbid(unsafe_code)]

//! Per-window state for the extended title bar: whether the standard caption is
//! removed, the caption buttons' inset, and which child widgets accept clicks
//! in the caption strip instead of starting a window drag.
//!
//! The raw `WM_NCCALCSIZE` / `WM_NCHITTEST` handling lives in [`crate::sys::nc`];
//! this is the safe store it reads and the widget layer writes.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::geometry::{Point, Rect};
use crate::hwnd::Hwnd;

#[derive(Default)]
struct Entry {
    extended: bool,
    /// The caption buttons' bounds in client coordinates (empty when unknown).
    caption_inset: Rect,
    /// The height of the extended strip (the caption incl. its top frame), in
    /// device pixels. Zero until the frame is first extended.
    strip_height: i32,
    /// The strip's self-drawn menu row height, in device pixels, when the strip
    /// menu is active; zero otherwise.
    menu_row: i32,
    /// The height of the bottom material band (a material status bar), in
    /// device pixels; zero when there is none.
    status_bar: i32,
    /// The height of the top material band (a material top bar), in device
    /// pixels; zero when there is none.
    top_bar: i32,
    /// The strip menu's item rectangles in client coordinates.
    menu_items: Vec<Rect>,
    /// The frame extension last handed to DWM, so an unchanged one is not
    /// re-applied (which drops the material surface's content until the next
    /// paint).
    frame_extent: Option<FrameExtent>,
}

thread_local! {
    static WINDOWS: RefCell<HashMap<usize, Entry>> = RefCell::new(HashMap::new());
    /// Child windows that opted into caption-strip clicks.
    static INTERACTIVE: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
}

/// Records whether `window` uses the extended title bar.
pub(crate) fn set_extended(window: Hwnd, extended: bool) {
    WINDOWS.with(|map| {
        map.borrow_mut().entry(window.raw()).or_default().extended = extended;
    });
}

/// Whether `window` uses the extended title bar.
pub(crate) fn is_extended(window: Hwnd) -> bool {
    WINDOWS.with(|map| map.borrow().get(&window.raw()).is_some_and(|e| e.extended))
}

/// Records the caption buttons' bounds (client coordinates) for `window`.
pub(crate) fn set_caption_inset(window: Hwnd, inset: Rect) {
    WINDOWS.with(|map| {
        map.borrow_mut()
            .entry(window.raw())
            .or_default()
            .caption_inset = inset;
    });
}

/// The caption buttons' bounds (client coordinates) for `window`.
pub(crate) fn caption_inset(window: Hwnd) -> Rect {
    WINDOWS.with(|map| {
        map.borrow()
            .get(&window.raw())
            .map_or(Rect::default(), |entry| entry.caption_inset)
    })
}

/// Records the extended strip's height (device pixels) for `window`.
pub(crate) fn set_strip_height(window: Hwnd, height: i32) {
    WINDOWS.with(|map| {
        map.borrow_mut()
            .entry(window.raw())
            .or_default()
            .strip_height = height;
    });
}

/// The extended strip's height (device pixels) for `window`, or 0 when unknown.
pub(crate) fn strip_height(window: Hwnd) -> i32 {
    WINDOWS.with(|map| {
        map.borrow()
            .get(&window.raw())
            .map_or(0, |entry| entry.strip_height)
    })
}

/// Records the strip menu's row height and item rectangles (client
/// coordinates) for `window`. `height` is the extra row the menu adds below the
/// caption (zero when the menu is inline); the items are its clickable
/// rectangles.
pub(crate) fn set_menu_strip(window: Hwnd, height: i32, items: Vec<Rect>) {
    WINDOWS.with(|map| {
        let mut map = map.borrow_mut();
        let entry = map.entry(window.raw()).or_default();
        entry.menu_row = height;
        entry.menu_items = items;
    });
}

/// Records the bottom material band's height (device pixels) for `window`.
pub(crate) fn set_status_bar(window: Hwnd, height: i32) {
    WINDOWS.with(|map| {
        map.borrow_mut().entry(window.raw()).or_default().status_bar = height;
    });
}

/// The bottom material band's height (device pixels) for `window`, or 0 when
/// there is none.
pub(crate) fn status_bar(window: Hwnd) -> i32 {
    WINDOWS.with(|map| {
        map.borrow()
            .get(&window.raw())
            .map_or(0, |entry| entry.status_bar)
    })
}

/// Records the top material band's height (device pixels) for `window`.
pub(crate) fn set_top_bar(window: Hwnd, height: i32) {
    WINDOWS.with(|map| {
        map.borrow_mut().entry(window.raw()).or_default().top_bar = height;
    });
}

/// The top material band's height (device pixels) for `window`, or 0 when there
/// is none.
pub(crate) fn top_bar(window: Hwnd) -> i32 {
    WINDOWS.with(|map| {
        map.borrow()
            .get(&window.raw())
            .map_or(0, |entry| entry.top_bar)
    })
}

/// The strip menu's row height (device pixels) for `window`, or 0 when the
/// strip menu is not active.
pub(crate) fn menu_row(window: Hwnd) -> i32 {
    WINDOWS.with(|map| {
        map.borrow()
            .get(&window.raw())
            .map_or(0, |entry| entry.menu_row)
    })
}

/// Whether `point` (client coordinates) lies on a strip menu item. The stored
/// rectangles are already in client coordinates.
pub(crate) fn over_menu_item(window: Hwnd, point: Point) -> bool {
    WINDOWS.with(|map| {
        map.borrow()
            .get(&window.raw())
            .is_some_and(|entry| entry.menu_items.iter().any(|rect| rect.contains(point)))
    })
}

/// Records whether `child` accepts clicks in the caption strip.
pub(crate) fn set_caption_interactive(child: Hwnd, interactive: bool) {
    INTERACTIVE.with(|set| {
        let mut set = set.borrow_mut();
        if interactive {
            set.insert(child.raw());
        } else {
            set.remove(&child.raw());
        }
    });
}

/// Whether `child` accepts clicks in the caption strip.
pub(crate) fn is_caption_interactive(child: Hwnd) -> bool {
    INTERACTIVE.with(|set| set.borrow().contains(&child.raw()))
}

/// A frame extension as applied to DWM: the top and bottom margins in device
/// pixels, and the show state they were applied in (DWM rebuilds the frame
/// when a window is minimized, maximized or restored, so a state change must
/// re-apply even unchanged margins).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FrameExtent {
    pub(crate) top: i32,
    pub(crate) bottom: i32,
    pub(crate) maximized: bool,
    pub(crate) minimized: bool,
}

/// Records `extent` as the frame extension applied to `window`, returning
/// whether it differs from the previous one (so the caller must apply it).
pub(crate) fn swap_frame_extent(window: Hwnd, extent: FrameExtent) -> bool {
    WINDOWS.with(|map| {
        let mut map = map.borrow_mut();
        let entry = map.entry(window.raw()).or_default();
        entry.frame_extent.replace(extent) != Some(extent)
    })
}

/// Drops all extended-title-bar state for a destroyed window.
pub(crate) fn forget_window(window: Hwnd) {
    WINDOWS.with(|map| {
        map.borrow_mut().remove(&window.raw());
    });
    INTERACTIVE.with(|set| {
        set.borrow_mut().remove(&window.raw());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extent(top: i32, maximized: bool, minimized: bool) -> FrameExtent {
        FrameExtent {
            top,
            bottom: 24,
            maximized,
            minimized,
        }
    }

    #[test]
    fn an_unchanged_frame_extent_is_not_reapplied() {
        let window = Hwnd::from_raw(0x5157_0001);
        assert!(swap_frame_extent(window, extent(80, false, false)));
        assert!(
            !swap_frame_extent(window, extent(80, false, false)),
            "a live resize step with the same margins must not hit DWM"
        );
        assert!(swap_frame_extent(window, extent(96, false, false)));
        forget_window(window);
    }

    #[test]
    fn a_show_state_change_reapplies_the_same_margins() {
        let window = Hwnd::from_raw(0x5157_0002);
        assert!(swap_frame_extent(window, extent(80, false, false)));
        assert!(
            swap_frame_extent(window, extent(80, false, true)),
            "minimized"
        );
        assert!(
            swap_frame_extent(window, extent(80, false, false)),
            "restored"
        );
        assert!(
            swap_frame_extent(window, extent(80, true, false)),
            "maximized"
        );
        forget_window(window);
    }

    #[test]
    fn a_forgotten_window_applies_its_first_extent_again() {
        let window = Hwnd::from_raw(0x5157_0003);
        assert!(swap_frame_extent(window, extent(80, false, false)));
        forget_window(window);
        assert!(swap_frame_extent(window, extent(80, false, false)));
        forget_window(window);
    }
}
