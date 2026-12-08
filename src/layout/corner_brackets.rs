//! Terminal-style corner brackets (┌ ┐ └ ┘) around the focused window.
//!
//! Each bracket is a segment of the box's perimeter, `length` each way of its corner at rest,
//! drawn as one rectangle per edge it covers, so it stays crisp, follows resizes and bends
//! around corners while moving.
//!
//! A sweep moves every bracket half a lap round the box like an inchworm (clockwise for
//! direction 1, anticlockwise for -1): its leading end sets off first, so the bracket
//! stretches; then it travels at full length; once the leading end reaches its new corner it
//! stops there and the trailing end catches up, shrinking the bracket back onto that corner.
//! All four brackets move together, so the box looks the same before and after a sweep.
//!
//! This mirrors the shell's `Frame.qml` (quickshell `components/Frame.qml`).

use std::time::Duration;

use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::Color32F;
use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::animation::{Animation, Clock, Curve};
use crate::render_helpers::solid_color::SolidColorRenderElement;

/// Corners travelled per sweep (2 = half a lap).
const SWEEP_CORNERS: f64 = 2.;

#[derive(Debug, Clone)]
pub struct CornerBrackets {
    config: niri_config::CornerBrackets,
    clock: Clock,
    /// One element id per bracket segment: 4 brackets × 4 edges.
    ids: [Id; 16],
    commit: CommitCounter,
    last_color: Color32F,
    sweep: Option<Sweep>,
    /// The brackets are shown (the tile is the active one).
    is_active: bool,
    /// Box size (the tile including its border).
    size: Size<f64, Logical>,
    scale: f64,
    alpha: f32,
}

#[derive(Debug, Clone)]
struct Sweep {
    /// Linear 0 to 1 through the sweep.
    anim: Animation,
    direction: f64,
}

impl CornerBrackets {
    pub fn new(config: niri_config::CornerBrackets, clock: Clock) -> Self {
        Self {
            config,
            clock,
            ids: std::array::from_fn(|_| Id::new()),
            commit: CommitCounter::default(),
            last_color: Color32F::TRANSPARENT,
            sweep: None,
            is_active: false,
            size: Size::default(),
            scale: 1.,
            alpha: 1.,
        }
    }

    pub fn update_config(&mut self, config: niri_config::CornerBrackets) {
        if !config.on {
            self.sweep = None;
        }
        self.config = config;
    }

    /// A copy with its own element ids, to draw alongside (or after) the original.
    pub fn detached(&self) -> Self {
        let mut rv = self.clone();
        rv.ids = std::array::from_fn(|_| Id::new());
        rv
    }

    pub fn is_on(&self) -> bool {
        self.config.on
    }

    /// Sends the brackets half a lap round the box: clockwise for 1, anticlockwise for -1.
    ///
    /// A sweep in the same direction while one is running is ignored; one in the opposite
    /// direction restarts from the corners.
    pub fn sweep(&mut self, direction: i32) {
        let duration = Duration::from_millis(u64::from(self.config.sweep_duration_ms));
        self.sweep_with_duration(direction, duration);
    }

    pub fn sweep_with_duration(&mut self, direction: i32, duration: Duration) {
        if !self.config.on {
            return;
        }

        let direction = if direction < 0 { -1. } else { 1. };
        if let Some(sweep) = &self.sweep {
            if !sweep.anim.is_done() && sweep.direction == direction {
                return;
            }
        }

        if duration.is_zero() {
            self.sweep = None;
            return;
        }

        let anim = Animation::ease(
            self.clock.clone(),
            0.,
            1.,
            0.,
            duration.as_millis() as u64,
            Curve::Linear,
        );
        self.sweep = Some(Sweep { anim, direction });
    }

    pub fn advance_animations(&mut self) {
        if self
            .sweep
            .as_ref()
            .is_some_and(|sweep| sweep.anim.is_done())
        {
            self.sweep = None;
        }
    }

    pub fn are_animations_ongoing(&self) -> bool {
        self.sweep.is_some()
    }

    pub fn is_active(&self) -> bool {
        self.is_active
    }

    /// Sets whether the brackets show without starting a sweep.
    pub fn set_active(&mut self, is_active: bool) {
        self.is_active = is_active;
    }

    pub fn update_render_elements(
        &mut self,
        size: Size<f64, Logical>,
        is_active: bool,
        scale: f64,
        alpha: f32,
    ) {
        self.size = size;
        self.is_active = is_active;
        self.scale = scale;
        self.alpha = alpha;

        let color = self.color();
        if color != self.last_color {
            self.last_color = color;
            self.commit.increment();
        }
    }

    fn color(&self) -> Color32F {
        let [r, g, b, a] = self.config.color.to_array_premul();
        Color32F::new(r, g, b, a) * self.alpha.clamp(0., 1.)
    }

    /// Whether anything would be drawn.
    pub fn is_visible(&self) -> bool {
        self.config.on
            && self.is_active
            && self.alpha > 0.
            && self.size.w > 0.
            && self.size.h > 0.
            && self.config.length > 0.
            && self.config.width > 0.
    }

    /// Bracket segments in box-local coordinates, rounded to physical pixels.
    fn rects(&self) -> impl Iterator<Item = (usize, Rectangle<f64, Logical>)> + '_ {
        let phase = self.sweep.as_ref().map_or(0., |sweep| {
            if sweep.anim.is_done() {
                0.
            } else {
                sweep.anim.value().clamp(0., 1.)
            }
        });
        let direction = self.sweep.as_ref().map_or(1., |sweep| sweep.direction);

        let geo = Geometry::new(
            self.size.w,
            self.size.h,
            self.config.length,
            self.config.sweep_reach,
            phase,
            direction,
        );

        let scale = self.scale.max(0.001);
        let snap = move |x: f64| (x * scale).round() / scale;
        // Keep the thickness a whole number of physical pixels, at least one.
        let thickness = ((self.config.width * scale).round().max(1.) / scale)
            .min(self.size.w / 2.)
            .min(self.size.h / 2.);
        let (w, h) = (self.size.w, self.size.h);

        (0..16).filter_map(move |index| {
            let seg = index % 4;
            let edge = index / 4;
            let e0 = geo.corner_at[edge];
            let e1 = geo.corner_at[edge + 1];
            let (a, b) = geo.overlap(seg as f64, e0, e1);
            let len = b - a;
            if len <= 0.01 {
                return None;
            }
            let from = a - e0;

            // Top: left to right; right: top to bottom; bottom: right to left; left: bottom to
            // top.
            let (x0, y0, x1, y1) = match edge {
                0 => (from, 0., from + len, thickness),
                1 => (w - thickness, from, w, from + len),
                2 => (w - from - len, h - thickness, w - from, h),
                _ => (0., h - from - len, thickness, h - from),
            };
            let (x0, y0, x1, y1) = (snap(x0), snap(y0), snap(x1), snap(y1));
            if x1 - x0 <= 0. || y1 - y0 <= 0. {
                return None;
            }

            Some((
                index,
                Rectangle::new(Point::from((x0, y0)), Size::from((x1 - x0, y1 - y0))),
            ))
        })
    }

    /// Renders the brackets with the box's top-left corner at `location`.
    pub fn render(
        &self,
        location: Point<f64, Logical>,
        push: &mut dyn FnMut(SolidColorRenderElement),
    ) {
        if !self.is_visible() {
            return;
        }

        let color = self.color();
        for (index, mut rect) in self.rects() {
            rect.loc += location;
            push(SolidColorRenderElement::new(
                self.ids[index].clone(),
                rect,
                self.commit,
                color,
                Kind::Unspecified,
            ));
        }
    }

    /// Renders the brackets with an extra alpha, for fading copies (closing windows).
    pub fn render_with_alpha(
        &self,
        location: Point<f64, Logical>,
        alpha: f32,
        push: &mut dyn FnMut(SolidColorRenderElement),
    ) {
        if !self.is_visible() {
            return;
        }

        let alpha = alpha.clamp(0., 1.);
        let color = self.color() * alpha;
        // The fade changes the color every frame: give it its own commit so it gets damaged.
        let commit = CommitCounter::from((alpha * 1000.).round() as usize);
        for (index, mut rect) in self.rects() {
            rect.loc += location;
            push(SolidColorRenderElement::new(
                self.ids[index].clone(),
                rect,
                commit,
                color,
                Kind::Unspecified,
            ));
        }
    }
}

/// Bracket positions along the perimeter for one frame of a sweep.
struct Geometry {
    perimeter: f64,
    /// Corners along the perimeter, clockwise from the top-left.
    corner_at: [f64; 5],
    length: f64,
    direction: f64,
    lead: f64,
    trail: f64,
}

impl Geometry {
    fn new(w: f64, h: f64, length: f64, reach: f64, phase: f64, direction: f64) -> Self {
        let perimeter = 2. * (w + h);
        let corner_at = [0., w, w + h, 2. * w + h, perimeter];

        // Eased progress (quadratic in and out); the trailing end lags the leading one by `lag`
        // of it. Each end moves at a steady pace inside the eased window, so the middle of the
        // trip keeps the full length.
        let progress = if phase < 0.5 {
            2. * phase * phase
        } else {
            1. - (-2. * phase + 2.).powi(2) / 2.
        };
        let reach = reach.max(0.);
        let lag = reach / (1. + reach);
        let lead = (progress / (1. - lag)).min(1.);
        let trail = ((progress - lag) / (1. - lag)).max(0.);

        Self {
            perimeter,
            corner_at,
            length,
            direction,
            lead,
            trail,
        }
    }

    /// Perimeter position `f` corners round from the top-left, unwrapped (so laps add up,
    /// either way round).
    fn along(&self, f: f64) -> f64 {
        let k = f.floor();
        let i = (k.rem_euclid(4.)) as usize;
        (k / 4.).floor() * self.perimeter
            + self.corner_at[i]
            + (self.corner_at[i + 1] - self.corner_at[i]) * (f - k)
    }

    /// Overlap of bracket `i` with the edge running from perimeter position e0 to e1.
    fn overlap(&self, i: f64, e0: f64, e1: f64) -> (f64, f64) {
        if self.perimeter <= 0. {
            return (0., 0.);
        }

        let d = self.direction;
        let start = self.along(i);
        let travel = self.along(i + d * SWEEP_CORNERS) - start;
        let front = start + d * self.length + travel * self.lead;
        let back = start - d * self.length + travel * self.trail;
        let mut lo = front.min(back);
        let mut hi = front.max(back);
        let shift = (lo / self.perimeter).floor() * self.perimeter;
        lo -= shift;
        hi -= shift;

        // [lo, hi) may run past the end of the lap; the rest wraps to its start.
        let mut best = (0., 0.);
        for lap in [0., -self.perimeter] {
            let a = e0.max(lo + lap);
            let b = e1.min(hi + lap);
            if b - a > best.1 - best.0 {
                best = (a, b);
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(geo: &Geometry) -> Vec<(usize, usize, f64, f64)> {
        let mut out = Vec::new();
        for edge in 0..4 {
            for seg in 0..4 {
                let (a, b) = geo.overlap(seg as f64, geo.corner_at[edge], geo.corner_at[edge + 1]);
                if b - a > 0.01 {
                    out.push((seg, edge, a, b));
                }
            }
        }
        out
    }

    #[test]
    fn rest_is_an_l_at_each_corner() {
        let geo = Geometry::new(100., 50., 7., 0.3, 0., 1.);
        let spans = spans(&geo);
        // Every bracket covers 7 px on each of its two edges.
        assert_eq!(spans.len(), 8);
        for (_, _, a, b) in spans {
            assert!((b - a - 7.).abs() < 1e-9);
        }
    }

    #[test]
    fn sweep_ends_where_it_started() {
        for direction in [1., -1.] {
            let start = spans(&Geometry::new(100., 50., 7., 0.3, 0., direction));
            let end = spans(&Geometry::new(100., 50., 7., 0.3, 1., direction));
            let mut start: Vec<_> = start.iter().map(|s| (s.1, s.2, s.3)).collect();
            let mut end: Vec<_> = end.iter().map(|s| (s.1, s.2, s.3)).collect();
            let key = |s: &(usize, f64, f64)| (s.0, (s.1 * 1000.) as i64);
            start.sort_by_key(key);
            end.sort_by_key(key);
            assert_eq!(start.len(), end.len());
            for (s, e) in start.iter().zip(&end) {
                assert_eq!(s.0, e.0);
                assert!((s.1 - e.1).abs() < 1e-6 && (s.2 - e.2).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn brackets_stretch_mid_sweep() {
        let w = 100.;
        let h = 50.;
        let reach = 0.3;
        let geo = Geometry::new(w, h, 7., reach, 0.5, 1.);
        // Total length of bracket 0 across the edges.
        let total: f64 = spans(&geo)
            .iter()
            .filter(|s| s.0 == 0)
            .map(|s| s.3 - s.2)
            .sum();
        let travel = w + h;
        let expected = 14. + travel * (geo.lead - geo.trail);
        assert!((total - expected).abs() < 1e-6, "{total} vs {expected}");
        assert!(total > 14.);
    }
}
