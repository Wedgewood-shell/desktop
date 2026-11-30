use std::time::{Duration, Instant};

use niri_config::Modifiers;
use smithay::desktop::Window;

use super::modifiers_from_state;
use crate::layout::{Layout, LayoutElement};
use crate::niri::State;
use crate::utils::ResizeEdge;

// libinput measures scale relative to the start of the pinch. Map a 50% spread to
// maximize even if the window started very narrow.
const MAXIMIZE_SCALE: f64 = 1.5;
const RESTORE_SCALE: f64 = 0.9;
const RECONTACT_GRACE: Duration = Duration::from_millis(600);
const SNAP_ENTER: f64 = 0.02;
const SNAP_EXIT: f64 = 0.035;

pub(crate) struct PinchResize {
    device: String,
    // Keep claiming the stroke even after the action ends: the client never got a begin.
    target: Option<(Window, PinchAction)>,
    paused: Option<PausedPinch>,
}

struct PausedPinch {
    window: Window,
    snapped: bool,
    // None while libinput reports a two-finger hold.
    deadline: Option<Instant>,
}

enum PinchAction {
    Resize(WidthPinch),
    Restore { smart: bool, peak: f64 },
}

fn contracting(peak: &mut f64, scale: f64) -> bool {
    *peak = peak.max(scale);
    scale <= *peak * RESTORE_SCALE
}

struct WidthPinch {
    initial: f64,
    origin_scale: f64,
    half: f64,
    full: f64,
    snapped: bool,
    last_width: i32,
}

impl WidthPinch {
    fn begin<W: LayoutElement>(
        layout: &mut Layout<W>,
        window: &W::Id,
        origin_scale: f64,
    ) -> Option<Self> {
        let (initial, half, full) = layout.pinch_resize_widths(window)?;
        layout
            .interactive_resize_begin(window.clone(), ResizeEdge::RIGHT)
            .then(|| Self::new(initial, half, full, origin_scale))
    }

    fn new(initial: f64, half: f64, full: f64, origin_scale: f64) -> Self {
        Self {
            initial,
            origin_scale,
            half,
            full,
            snapped: false,
            last_width: initial.round() as i32,
        }
    }

    fn relative_scale(&self, scale: f64) -> f64 {
        scale / self.origin_scale
    }

    fn width(&mut self, scale: f64) -> i32 {
        let scale = self.relative_scale(scale);
        let width = if scale <= 1. {
            self.initial * scale
        } else {
            let progress = (scale - 1.) / (MAXIMIZE_SCALE - 1.);
            self.initial + (self.full - self.initial).max(0.) * progress
        };

        let snap_band = if self.snapped { SNAP_EXIT } else { SNAP_ENTER };
        self.snapped = (width - self.half).abs() <= self.full * snap_band;
        let width = if self.snapped { self.half } else { width };
        width.round().max(1.) as i32
    }
}

impl State {
    fn pinch_resize_allowed(&self) -> bool {
        !self.niri.config.borrow().gestures.pinch_resize.off
            && !self.niri.cleaning_mode.is_active()
            && !self.niri.layout.is_overview_open()
            && self.niri.keyboard_focus.is_layout()
            && self.niri.window_carry.is_none()
            && self.configured_swipe_block().is_none()
    }

    pub(super) fn pinch_resize_begin(&mut self, device: String, fingers: u32) -> bool {
        self.refresh_pinch_resize();
        if fingers != 3
            || !self.pinch_resize_allowed()
            || self
                .niri
                .pinch_resize
                .as_ref()
                .is_some_and(|p| p.paused.is_none() && p.device != device)
        {
            return false;
        }

        let keyboard = self.niri.seat.get_keyboard().unwrap();
        if modifiers_from_state(keyboard.modifier_state()) != Modifiers::empty() {
            return false;
        }

        let Some((mapped, _)) = self.niri.layout.focus_with_output() else {
            return false;
        };
        let mode = mapped.pending_sizing_mode();
        if mode.is_fullscreen() || mapped.is_pending_windowed_fullscreen() {
            return false;
        }

        let window = mapped.window.clone();
        let snapped = self.niri.pinch_resize.as_ref().is_some_and(|p| {
            p.device == device
                && p.paused
                    .as_ref()
                    .is_some_and(|pause| pause.window == window && pause.snapped)
        });
        self.clear_pinch_resize(&device);
        let action = if mode.is_maximized() {
            PinchAction::Restore {
                smart: false,
                peak: 1.,
            }
        } else if self.niri.layout.is_smart_full_width(&window) {
            PinchAction::Restore {
                smart: true,
                peak: 1.,
            }
        } else {
            // Rebase at the current width: libinput restarts the scale at 1 on recontact.
            let Some(mut state) = WidthPinch::begin(&mut self.niri.layout, &window, 1.) else {
                return false;
            };
            state.snapped = snapped;
            PinchAction::Resize(state)
        };

        self.niri.pinch_resize = Some(PinchResize {
            device,
            target: Some((window, action)),
            paused: None,
        });
        true
    }

    pub(super) fn pinch_resize_update(&mut self, device: &str, scale: f64) -> bool {
        self.refresh_pinch_resize();
        let Some(pinch) = self
            .niri
            .pinch_resize
            .as_mut()
            .filter(|p| p.device == device && p.paused.is_none())
        else {
            return false;
        };
        if !scale.is_finite() || scale <= 0. {
            return true;
        }
        let Some((window, action)) = &mut pinch.target else {
            return true;
        };

        match action {
            PinchAction::Resize(state) if state.relative_scale(scale) < MAXIMIZE_SCALE => {
                let width = state.width(scale);
                if width != state.last_width {
                    let widening = width > state.last_width;
                    state.last_width = width;
                    if self.niri.layout.interactive_resize_width(window, width) {
                        if widening {
                            if let Some(smart) = self.niri.layout.snap_maximize_if_wide(window) {
                                *action = PinchAction::Restore { smart, peak: scale };
                            }
                        }
                        self.niri.queue_redraw_all();
                    } else {
                        pinch.target = None;
                    }
                }
            }
            PinchAction::Resize(_) => {
                self.niri.layout.interactive_resize_end(window);
                let smart = self.niri.layout.set_smart_full_width(window, true);
                if !smart {
                    self.niri.layout.set_maximized(window, true);
                }
                *action = PinchAction::Restore { smart, peak: scale };
                self.niri.queue_redraw_all();
            }
            PinchAction::Restore { smart, peak } => {
                if !contracting(peak, scale) {
                    return true;
                }
                if *smart {
                    self.niri.layout.set_smart_full_width(window, false);
                } else {
                    self.niri.layout.set_maximized(window, false);
                }
                // Use the restored width and the current finger separation as the new baseline.
                // Subsequent events in this same pinch can now resize without a jump.
                if let Some(state) = WidthPinch::begin(&mut self.niri.layout, window, scale) {
                    *action = PinchAction::Resize(state);
                } else {
                    pinch.target = None;
                }
                self.niri.queue_redraw_all();
            }
        }
        true
    }

    pub(super) fn pinch_resize_end(&mut self, device: &str) -> bool {
        let Some(pinch) = self
            .niri
            .pinch_resize
            .as_mut()
            .filter(|p| p.device == device && p.paused.is_none())
        else {
            return false;
        };
        if let Some((window, action)) = pinch.target.take() {
            let snapped = if let PinchAction::Resize(state) = action {
                self.niri.layout.interactive_resize_end(&window);
                state.snapped
            } else {
                false
            };
            pinch.paused = Some(PausedPinch {
                window,
                snapped,
                deadline: Some(Instant::now() + RECONTACT_GRACE),
            });
            self.niri.queue_redraw_all();
        } else {
            self.niri.pinch_resize = None;
        }
        true
    }

    pub(super) fn clear_pinch_resize(&mut self, device: &str) {
        if self
            .niri
            .pinch_resize
            .as_ref()
            .is_some_and(|p| p.device == device)
        {
            self.stop_pinch_resize();
            self.niri.pinch_resize = None;
        }
    }

    pub(super) fn pinch_resize_hold_begin(&mut self, device: &str, fingers: u32) {
        self.refresh_pinch_resize();
        if fingers != 2 {
            return;
        }
        if let Some(pause) = self
            .niri
            .pinch_resize
            .as_mut()
            .filter(|p| p.device == device)
            .and_then(|p| p.paused.as_mut())
        {
            pause.deadline = None;
        }
    }

    pub(super) fn pinch_resize_hold_end(&mut self, device: &str, cancelled: bool) {
        if let Some(pause) = self
            .niri
            .pinch_resize
            .as_mut()
            .filter(|p| p.device == device)
            .and_then(|p| p.paused.as_mut())
        {
            if cancelled {
                pause.deadline = Some(Instant::now() + RECONTACT_GRACE);
            } else {
                self.niri.pinch_resize = None;
            }
        }
    }

    fn stop_pinch_resize(&mut self) {
        let target = self
            .niri
            .pinch_resize
            .as_mut()
            .and_then(|p| p.target.take());
        if let Some((window, PinchAction::Resize(_))) = target {
            self.niri.layout.interactive_resize_end(&window);
            self.niri.queue_redraw_all();
        }
    }

    pub(crate) fn refresh_pinch_resize(&mut self) {
        if let Some(pause) = self
            .niri
            .pinch_resize
            .as_ref()
            .and_then(|p| p.paused.as_ref())
        {
            if pause
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
                || !self.pinch_resize_allowed()
                || !self
                    .niri
                    .layout
                    .focus_with_output()
                    .is_some_and(|(mapped, _)| mapped.window == pause.window)
            {
                self.niri.pinch_resize = None;
            }
        }

        if let Some((window, action)) = self
            .niri
            .pinch_resize
            .as_ref()
            .and_then(|p| p.target.as_ref())
        {
            let valid_target = self
                .niri
                .layout
                .focus_with_output()
                .is_some_and(|(mapped, _)| {
                    &mapped.window == window
                        && !mapped.is_pending_windowed_fullscreen()
                        && match action {
                            PinchAction::Resize(_) => mapped.pending_sizing_mode().is_normal(),
                            PinchAction::Restore { smart: true, .. } => {
                                self.niri.layout.is_smart_full_width(window)
                            }
                            PinchAction::Restore { smart: false, .. } => {
                                mapped.pending_sizing_mode().is_maximized()
                            }
                        }
                });
            if !valid_target || !self.pinch_resize_allowed() {
                self.stop_pinch_resize();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_width_snap_has_hysteresis_in_both_directions() {
        let mut pinch = WidthPinch::new(400., 500., 1000., 1.);
        assert_eq!(pinch.width(1.06), 472);
        assert_eq!(pinch.width(1.075), 500);
        assert_eq!(pinch.width(1.11), 500);
        assert_eq!(pinch.width(1.12), 544);

        let mut pinch = WidthPinch::new(800., 500., 1000., 1.);
        assert_eq!(pinch.width(0.66), 528);
        assert_eq!(pinch.width(0.63), 500);
        assert_eq!(pinch.width(0.59), 500);
        assert_eq!(pinch.width(0.57), 456);
    }

    #[test]
    fn contraction_is_relative_to_peak_spread() {
        let mut peak = 1.5;
        assert!(!contracting(&mut peak, 1.8));
        assert!(!contracting(&mut peak, 1.65));
        assert!(contracting(&mut peak, 1.6));
    }

    #[test]
    fn continued_pinch_uses_finger_separation_at_restore() {
        let mut pinch = WidthPinch::new(400., 500., 1000., 0.8);
        assert_eq!(pinch.width(0.8), 400);
        assert_eq!(pinch.width(0.64), 320);
        assert_eq!(pinch.width(0.48), 240);
    }

    #[test]
    fn a_narrow_window_can_reach_full_width_in_one_spread() {
        let mut pinch = WidthPinch::new(100., 500., 1000., 1.);
        assert_eq!(pinch.width(1.), 100);
        assert_eq!(pinch.width(0.5), 50);
        assert_eq!(pinch.width(MAXIMIZE_SCALE), 1000);
    }
}
