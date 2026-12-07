//! Zoom-and-fade transition of the live desktop when the session locks and unlocks.
//!
//! While locking, the desktop keeps rendering live (into an offscreen buffer each frame) as it
//! zooms in and fades out over the wallpaper, and the lock surface fades in. The lock is only
//! confirmed to the client once the transition has finished and a fully locked frame is shown.
//! While unlocking, the desktop zooms back out from the same scale as it fades in.

use std::cell::RefCell;
use std::time::Duration;

use niri_config::animations::{Curve, EasingParams, Kind};

use crate::animation::{Animation, Clock};
use crate::render_helpers::offscreen::{OffscreenBuffer, OffscreenData};

/// How much larger the desktop is at the locked end of the transition.
const ZOOM: f64 = 0.08;
const DURATION: Duration = Duration::from_millis(350);

/// The fade to black before sleep, alongside the lock transition and the wallpaper's own.
const SLEEP_FADE: Duration = Duration::from_millis(900);

/// Fades the screen to black before sleep, slowly at first so the lock animations show.
pub fn sleep_fade(clock: Clock) -> Animation {
    let config = niri_config::Animation {
        off: false,
        kind: Kind::Easing(EasingParams {
            duration_ms: SLEEP_FADE.as_millis() as u32,
            curve: Curve::CubicBezier(0.45, 0., 0.65, 1.),
        }),
    };
    Animation::new(clock, 0., 1., 0., config)
}

#[derive(Debug)]
pub struct LockTransition {
    anim: Animation,
    unlocking: bool,
    pub buffer: OffscreenBuffer,
    /// What the last frame rendered into the offscreen, for frame callbacks.
    pub data: RefCell<Option<OffscreenData>>,
}

impl LockTransition {
    pub fn new(clock: Clock, unlocking: bool) -> Self {
        let config = niri_config::Animation {
            off: false,
            kind: Kind::Easing(EasingParams {
                duration_ms: DURATION.as_millis() as u32,
                curve: if unlocking {
                    Curve::EaseOutCubic
                } else {
                    Curve::EaseOutQuad
                },
            }),
        };
        Self {
            anim: Animation::new(clock, 0., 1., 0., config),
            unlocking,
            buffer: OffscreenBuffer::default(),
            data: RefCell::new(None),
        }
    }

    pub fn is_done(&self) -> bool {
        self.anim.is_done()
    }

    pub fn is_unlocking(&self) -> bool {
        self.unlocking
    }

    /// Desktop alpha, desktop zoom, and lock surface alpha for the current frame.
    pub fn params(&self) -> (f32, f64, f32) {
        let p = self.anim.clamped_value().clamp(0., 1.);
        if self.unlocking {
            (p as f32, 1. + ZOOM * (1. - p), 0.)
        } else {
            ((1. - p) as f32, 1. + ZOOM * p, p as f32)
        }
    }
}
