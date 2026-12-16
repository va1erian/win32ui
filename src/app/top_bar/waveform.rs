#![forbid(unsafe_code)]

//! The waveform face of a top bar slider: a seek bar drawn as the track's
//! overview, one mirrored bar per device-pixel column, the part before the
//! value in the accent colour.
//!
//! It is still a slider ([`TopBarItem::waveform`]): the drag, keyboard steps,
//! [`TopBarEvent::SliderChange`]/[`TopBarEvent::SliderCommit`] and UI
//! Automation are the slider's. Only the painting and the pointer mapping
//! differ: the value maps linearly onto the drawn overview, not onto a track
//! inset for a thumb. Painted with Direct2D on the band like every other
//! item, the rounded field's corners show the material behind it.
//!
//! [`TopBarEvent::SliderChange`]: super::TopBarEvent::SliderChange
//! [`TopBarEvent::SliderCommit`]: super::TopBarEvent::SliderCommit

use std::sync::Arc;

use crate::controls::slider::{END_PADDING as SLIDER_END_PADDING, SliderState};
use crate::d2d::{D2dCanvas, RectF, Rgba, Stroke};
use crate::geometry::Point;
use crate::theme::Theme;

use super::state::{Item, TopBarState};
use super::{MaterialTopBar, TopBarId, TopBarItem, TopBarSpec};

/// A waveform slider's default design height, centred in the band.
pub(super) const HEIGHT_DIP: f32 = 28.0;
/// The field's corner radius.
const RADIUS_DIP: f32 = 4.0;
/// The gap between the field's edge and the overview, on the left and right.
const INSET_X_DIP: f32 = 5.0;
/// The gap between the field's edge and the loudest bar, above and below.
const INSET_Y_DIP: f32 = 2.0;
/// The quietest a column is drawn, as a fraction of the half height, so
/// silence (or an overview not decoded yet) still reads as a line to aim at.
const MIN_COLUMN: f32 = 0.06;
/// How far the bars after the value fade from the secondary text colour
/// towards the field.
const UNPLAYED_FADE: f32 = 0.45;
/// How far the field's outline fades from the secondary text colour towards
/// the field: a subtle border, like an edit box's.
const BORDER_FADE: f32 = 0.7;

/// A slider's waveform face: the overview and the hovered column.
pub(super) struct Waveform {
    /// Peaks in `0.0..=1.0`, spread evenly over the slider's range. Empty
    /// draws a flat line.
    peaks: Arc<[f32]>,
    /// The hovered x, in client pixels, while the pointer is over the item.
    hover_x: Option<i32>,
}

impl Waveform {
    pub(super) fn new(peaks: Arc<[f32]>) -> Waveform {
        Waveform {
            peaks,
            hover_x: None,
        }
    }
}

impl TopBarItem {
    /// Draws this slider as a waveform overview, for a media seek bar: `peaks`
    /// in `0.0..=1.0`, spread evenly from the slider's minimum to its maximum
    /// (any count; columns take the loudest peak they cover). Empty peaks draw
    /// a flat line that still seeks, e.g. while the overview is computed.
    ///
    /// The item keeps the slider's events, keyboard steps and accessibility.
    /// Its height defaults to 28 dip, centred in the band
    /// ([`height`](Self::height) overrides it). Ignored on other items.
    pub fn waveform(mut self, peaks: impl Into<Arc<[f32]>>) -> TopBarItem {
        if let TopBarSpec::Slider { waveform, .. } = &mut self.spec {
            *waveform = Some(peaks.into());
        }
        self
    }
}

impl<M: 'static> MaterialTopBar<M> {
    /// Replaces a waveform slider's overview (see [`TopBarItem::waveform`])
    /// without rebuilding the items. Ignored for other items, or when `peaks`
    /// is the same allocation as the current overview.
    pub fn set_waveform(&self, id: impl Into<TopBarId>, peaks: Arc<[f32]>) {
        if self.state.set_waveform(id.into(), peaks) {
            self.invalidate();
        }
    }
}

impl TopBarState {
    /// Sets a waveform slider's overview. Returns whether it changed.
    pub(crate) fn set_waveform(&self, id: TopBarId, peaks: Arc<[f32]>) -> bool {
        let mut items = self.items.borrow_mut();
        let Some(waveform) = items
            .iter_mut()
            .find(|item| item.id == id)
            .and_then(|item| item.waveform.as_mut())
        else {
            return false;
        };
        if Arc::ptr_eq(&waveform.peaks, &peaks) {
            return false;
        }
        waveform.peaks = peaks;
        true
    }

    /// Records the pointer over waveform items: `hit` is the item under
    /// `point`, or `None` when the pointer left them all.
    pub(super) fn track_waveform_hover(&self, hit: Option<usize>, point: Point) {
        let mut items = self.items.borrow_mut();
        for (index, item) in items.iter_mut().enumerate() {
            if let Some(waveform) = item.waveform.as_mut() {
                waveform.hover_x = (Some(index) == hit).then_some(point.x);
            }
        }
    }

    /// Whether any item shows a hover state, so a pointer leaving the band
    /// knows whether to repaint.
    pub(crate) fn has_hover(&self) -> bool {
        self.hover.get().is_some()
    }
}

/// Converts a pointer position on a waveform item (dip from its left edge,
/// along `length` dip) into the position the slider's own axis maps to the
/// same value, so the value under the pointer is the overview's column there.
pub(super) fn slider_pos(length: f64, pos: f64) -> f64 {
    let inset = f64::from(INSET_X_DIP);
    let drawn = (length - 2.0 * inset).max(f64::EPSILON);
    let fraction = ((pos - inset) / drawn).clamp(0.0, 1.0);
    SLIDER_END_PADDING + fraction * (length - 2.0 * SLIDER_END_PADDING).max(0.0)
}

/// The loudest of `peaks` that column `column` of `columns` covers, or `0.0`
/// when there are none.
fn column_peak(peaks: &[f32], column: usize, columns: usize) -> f32 {
    let count = peaks.len();
    if count == 0 || columns == 0 {
        return 0.0;
    }
    let start = column * count / columns;
    let end = ((column + 1) * count / columns).max(start + 1).min(count);
    peaks[start..end].iter().copied().fold(0.0, f32::max)
}

/// Paints a waveform slider in `rect` (dip; the canvas maps dip to pixels at
/// `scale`). Allocates nothing: column peaks are folded on the fly.
pub(super) fn paint(
    canvas: &mut D2dCanvas,
    item: &Item,
    slider: &SliderState,
    rect: RectF,
    scale: f32,
    theme: &Theme,
) {
    let Some(waveform) = item.waveform.as_ref() else {
        return;
    };
    let field = theme.input_background;
    let border = theme.text_secondary.lerp(field, BORDER_FADE);
    canvas.fill_rounded_rect_rgba(rect, RADIUS_DIP, opaque(field));
    let outline = RectF::new(
        rect.left + 0.5 / scale,
        rect.top + 0.5 / scale,
        rect.right - 0.5 / scale,
        rect.bottom - 0.5 / scale,
    );
    canvas.stroke_rounded_rect_rgba(
        outline,
        RADIUS_DIP,
        opaque(border),
        Stroke::solid(1.0 / scale),
    );

    // The overview, snapped to device pixels so each column is one crisp bar.
    let pixel = 1.0 / scale;
    let left = ((rect.left + INSET_X_DIP) * scale).round();
    let right = ((rect.right - INSET_X_DIP) * scale).round();
    let columns = (right - left).max(0.0) as usize;
    let mid = (rect.top + rect.bottom) / 2.0;
    let half = (rect.height() / 2.0 - INSET_Y_DIP).max(pixel);
    let span = slider.max() - slider.min();
    let fraction = if span > 0.0 {
        ((slider.current() - slider.min()) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let played = (fraction * columns as f64).round() as usize;
    let enabled = item.enabled;
    let played_color = if enabled {
        theme.accent
    } else {
        theme.text_disabled
    };
    let unplayed_color = theme.text_secondary.lerp(field, UNPLAYED_FADE);
    for column in 0..columns {
        let peak = column_peak(&waveform.peaks, column, columns).clamp(MIN_COLUMN, 1.0);
        let reach = (peak * half * scale).round().max(1.0) / scale;
        let x = (left + column as f32) / scale;
        let color = if column < played {
            played_color
        } else {
            unplayed_color
        };
        canvas.fill_rect_rgba(
            RectF::new(x, mid - reach, x + pixel, mid + reach),
            opaque(color),
        );
    }

    let top = rect.top + INSET_Y_DIP;
    let bottom = rect.bottom - INSET_Y_DIP;
    if enabled && let Some(x) = waveform.hover_x {
        let x = (x as f32).clamp(left, (right - 1.0).max(left)) / scale;
        let line = RectF::new(x, top, x + pixel, bottom);
        canvas.fill_rect_rgba(line, opaque(theme.text_secondary));
    }
    if columns > 0 {
        let x = (left + (played.min(columns - 1)) as f32) / scale;
        canvas.fill_rect_rgba(RectF::new(x, top, x + pixel, bottom), opaque(theme.text));
    }
}

/// A token colour, fully opaque.
fn opaque(color: crate::color::Color) -> Rgba {
    Rgba::with_alpha(color.r, color.g, color.b, 0xFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Point;

    /// A bar holding one waveform seek slider over `0..=100`, laid out 400 px
    /// wide in a 40 px band at 96 dpi; `None` when DirectWrite is unavailable.
    fn bar(peaks: Arc<[f32]>) -> Option<std::rc::Rc<TopBarState>> {
        let state = TopBarState::new()?;
        state.set_items(vec![
            TopBarItem::slider(1u32, 0.0, 0.0..=100.0)
                .waveform(peaks)
                .expand(true),
        ]);
        state.relayout(400, 0, 40, 96);
        Some(state)
    }

    #[test]
    fn a_waveform_slider_is_centred_at_its_own_height() {
        let Some(state) = bar(Arc::from([0.5f32, 1.0])) else {
            return;
        };
        let rect = state.rects.borrow()[0];
        assert_eq!(rect.height(), HEIGHT_DIP as i32);
        assert_eq!((rect.top + rect.bottom) / 2, 20);
    }

    #[test]
    fn a_press_seeks_to_the_overview_column_under_the_pointer() {
        let Some(state) = bar(Arc::from([0.5f32; 8])) else {
            return;
        };
        let rect = state.rects.borrow()[0];
        let inset = INSET_X_DIP as i32;
        let id = TopBarId::new(1);
        let y = (rect.top + rect.bottom) / 2;

        state.pointer_down(Point::new(rect.left + inset, y), 96);
        let start = state.slider_value(id).expect("slider value");
        assert!(
            start < 0.5,
            "the overview's left end is the minimum, got {start}"
        );
        state.pointer_move(Point::new((rect.left + rect.right) / 2, y), 96);
        let middle = state.slider_value(id).expect("slider value");
        assert!(
            (middle - 50.0).abs() < 1.0,
            "the middle is half way, got {middle}"
        );
        let event = state.pointer_up(Point::new((rect.left + rect.right) / 2, y), 96);
        assert!(matches!(
            event,
            Some(super::super::TopBarEvent::SliderCommit { .. })
        ));
    }

    #[test]
    fn set_waveform_swaps_the_overview_once() {
        let Some(state) = bar(Arc::from([])) else {
            return;
        };
        let peaks: Arc<[f32]> = Arc::from([0.2f32, 0.8]);
        let id = TopBarId::new(1);
        assert!(state.set_waveform(id, Arc::clone(&peaks)));
        assert!(
            !state.set_waveform(id, peaks),
            "the same overview is a no-op"
        );
        assert!(!state.set_waveform(TopBarId::new(9), Arc::from([1.0f32])));
    }

    #[test]
    fn columns_take_the_loudest_peak_they_cover() {
        let peaks = [0.1, 0.9, 0.2, 0.3, 0.0, 0.0, 0.5, 0.4];
        let columns: Vec<f32> = (0..4).map(|c| column_peak(&peaks, c, 4)).collect();
        assert_eq!(columns, vec![0.9, 0.3, 0.0, 0.5]);
        assert_eq!(column_peak(&peaks, 0, 1), 0.9);
    }

    #[test]
    fn more_columns_than_peaks_stretch_without_gaps() {
        let columns: Vec<f32> = (0..6).map(|c| column_peak(&[0.5, 1.0], c, 6)).collect();
        assert_eq!(columns, vec![0.5, 0.5, 0.5, 1.0, 1.0, 1.0]);
        assert_eq!(column_peak(&[], 3, 6), 0.0, "no overview is silent");
    }

    #[test]
    fn the_pointer_maps_linearly_onto_the_drawn_overview() {
        let length = 210.0;
        let inset = f64::from(INSET_X_DIP);
        // The overview's ends map to the slider axis's ends, and its middle to
        // the middle, whatever the slider's own thumb padding is.
        assert_eq!(slider_pos(length, inset), SLIDER_END_PADDING);
        assert_eq!(
            slider_pos(length, length - inset),
            length - SLIDER_END_PADDING
        );
        assert!((slider_pos(length, length / 2.0) - length / 2.0).abs() < 1e-9);
        // Past either end pins to it.
        assert_eq!(slider_pos(length, -50.0), SLIDER_END_PADDING);
        assert_eq!(slider_pos(length, 500.0), length - SLIDER_END_PADDING);
    }
}
