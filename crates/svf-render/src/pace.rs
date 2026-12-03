//! Frame pacing: how much of the picture to draw while it moves, so a weak computer keeps up and still shows the full
//! resolution once the picture stops. Pure policy with no GPU in it: the host tells it when frames were drawn and
//! whether the picture is moving, and draws at the scale it returns (`SceneRenderer::set_render_scale`).
//!
//! Rules (each one is tested):
//! - Only intervals between consecutive *moving* frames count; a pause between gestures is not a slow frame.
//! - Over a window of [`WINDOW`] intervals the median decides. Slower than 1.2 x the target steps down one rung.
//! - A step down is kept only if it made the median at least 10 % better. If not, the cost is not pixels (the CPU is
//!   the limit), so the step is undone and no further step down is tried for [`HOLD_FRAMES`] frames: blurring the
//!   picture would buy nothing.
//! - When that happens the governor tries its second lever: while the picture moves, order the see-through triangles at
//!   most every [`SORT_INTERVAL_MS`] (the host asks `sort_allowed` each frame), and always order them exactly once it
//!   stops. That too is kept only if it helped by 10 %.
//! - After [`UP_AFTER`] frames at or under the target, one rung back up is tried; if that makes the median slow again
//!   it is undone and the wait before the next try doubles (up to [`UP_AFTER_MAX`]).
//! - Once the picture has stopped moving for [`SETTLE_MS`], the next frame is full resolution.

/// Scales tried, full resolution first.
pub const LADDER: [f32; 5] = [1.0, 0.85, 0.7, 0.6, 0.5];
/// Intervals the median is taken over.
pub const WINDOW: usize = 10;
/// Frames to wait, after a step down that did not help, before stepping down again.
pub const HOLD_FRAMES: u32 = 300;
/// Frames at or under the target before one rung up is tried.
pub const UP_AFTER: u32 = 60;
/// The longest wait between tries upward.
pub const UP_AFTER_MAX: u32 = 600;
/// While the sort is throttled, the least time between two sorts of a moving picture, in milliseconds.
pub const SORT_INTERVAL_MS: f64 = 100.0;
/// How long the picture must stand still before the full-resolution frame is drawn, in milliseconds.
pub const SETTLE_MS: f64 = 150.0;
/// A gap longer than this between two moving frames starts a new gesture; it is not counted as a frame time.
const GESTURE_GAP_MS: f64 = 250.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Trial {
    /// Nothing under test.
    None,
    /// A step down was just made; `before` is the median that justified it.
    Down { before: f64 },
    /// A step up was just made.
    Up,
    /// The sort was just throttled; `before` is the median that justified it.
    Throttle { before: f64 },
    /// The sort throttle was just lifted.
    Release,
}

/// Chooses the render scale for each frame. See the module notes for the rules.
#[derive(Clone, Debug)]
pub struct Governor {
    target_ms: f64,
    /// The lowest rung allowed, as an index into [`LADDER`].
    lowest: usize,
    level: usize,
    intervals: Vec<f64>,
    previous_moving_ms: Option<f64>,
    last_moving_ms: Option<f64>,
    trial: Trial,
    /// Frames since the level last changed.
    steady: u32,
    hold: u32,
    up_after: u32,
    /// The scale of the frame last handed out.
    drawn: f32,
    /// Every moving frame is drawn at this scale and nothing is learned (for tests and measuring).
    pinned: Option<f32>,
    /// The see-through sort is throttled while the picture moves.
    throttled: bool,
    last_sort_ms: Option<f64>,
    /// Whether the frame last handed out may sort.
    sort_now: bool,
    /// Whether the frame last handed out was of a picture that is not moving.
    still: bool,
}

impl Governor {
    /// A governor aiming at `target_ms` per frame (`1000.0 / 60.0` for a 60 Hz screen).
    #[must_use]
    pub fn new(target_ms: f64) -> Self {
        Self {
            target_ms: if target_ms.is_finite() && target_ms > 0.0 { target_ms } else { 1000.0 / 60.0 },
            lowest: LADDER.len() - 1,
            level: 0,
            intervals: Vec::new(),
            previous_moving_ms: None,
            last_moving_ms: None,
            trial: Trial::None,
            steady: 0,
            hold: 0,
            up_after: UP_AFTER,
            drawn: 1.0,
            pinned: None,
            throttled: false,
            last_sort_ms: None,
            sort_now: true,
            still: true,
        }
    }

    /// A governor that draws every moving frame at `scale` (0.25 to 1.0) whatever the frame times, and still draws the
    /// full-size frame once the picture stands still. For tests and measuring.
    #[must_use]
    pub fn pinned(target_ms: f64, scale: f32) -> Self {
        let mut governor = Self::new(target_ms);
        governor.pinned = Some(if scale.is_finite() { scale.clamp(0.25, 1.0) } else { 1.0 });
        governor
    }

    /// Never go below `scale` (the nearest rung at or above it).
    #[must_use]
    pub fn with_minimum_scale(mut self, scale: f32) -> Self {
        self.lowest = LADDER.iter().rposition(|&rung| rung >= scale).unwrap_or(0);
        self
    }

    /// The scale to draw the frame at time `now_ms` (any steady clock, in milliseconds). `moving` is whether the
    /// picture is changing: the camera was moved, or the timeline is playing.
    pub fn frame(&mut self, now_ms: f64, moving: bool) -> f32 {
        if !moving {
            let settled = self.last_moving_ms.is_none_or(|last| now_ms - last >= SETTLE_MS);
            self.drawn = if settled { 1.0 } else { self.moving_scale() };
            self.sort_now = true;
            self.still = settled;
            return self.drawn;
        }
        // A gap since the last moving frame is a pause between gestures, not a slow frame.
        if let Some(last) = self.last_moving_ms {
            let gap = now_ms - last;
            if gap <= GESTURE_GAP_MS {
                self.intervals.push(gap);
                if self.intervals.len() > WINDOW {
                    self.intervals.remove(0);
                }
                self.steady = self.steady.saturating_add(1);
                self.hold = self.hold.saturating_sub(1);
            } else {
                self.intervals.clear();
            }
        }
        self.previous_moving_ms = self.last_moving_ms;
        self.last_moving_ms = Some(now_ms);
        if self.intervals.len() >= WINDOW && self.pinned.is_none() {
            self.adapt();
        }
        self.drawn = self.moving_scale();
        self.still = false;
        self.sort_now = !self.throttled || self.last_sort_ms.is_none_or(|last| now_ms - last >= SORT_INTERVAL_MS);
        if self.sort_now {
            self.last_sort_ms = Some(now_ms);
        }
        self.drawn
    }

    /// Whether the frame just returned by [`Self::frame`] may order the see-through triangles. Always true for a frame
    /// of a picture that is not moving, so the picture that stands still is exact.
    #[must_use]
    pub const fn sort_allowed(&self) -> bool {
        self.sort_now
    }

    /// Whether the frame just returned by [`Self::frame`] is of a picture that stands still, so its order should be exact.
    #[must_use]
    pub const fn picture_settled(&self) -> bool {
        self.still
    }

    /// Whether the sort is being throttled while the picture moves.
    #[must_use]
    pub const fn sort_throttled(&self) -> bool {
        self.throttled
    }

    /// When the host must draw one more frame (at full resolution) although nothing moves, or `None` if the last
    /// frame already was full resolution. Ask the event loop to wake at this time.
    #[must_use]
    pub fn settle_deadline(&self) -> Option<f64> {
        if self.drawn < 1.0 {
            self.last_moving_ms.map(|last| last + SETTLE_MS)
        } else {
            None
        }
    }

    /// The rung currently chosen for moving frames, as a scale.
    #[must_use]
    pub fn moving_scale(&self) -> f32 {
        self.pinned.unwrap_or(LADDER[self.level])
    }

    fn median(&self) -> f64 {
        let mut sorted = self.intervals.clone();
        sorted.sort_by(f64::total_cmp);
        sorted[sorted.len() / 2]
    }

    fn change_level(&mut self, level: usize, trial: Trial) {
        self.level = level;
        self.trial = trial;
        self.intervals.clear();
        self.steady = 0;
    }

    fn adapt(&mut self) {
        let median = self.median();
        let slow = median > 1.2 * self.target_ms;
        match self.trial {
            Trial::Down { before } => {
                if median <= before * 0.9 {
                    // It helped: keep it, and judge it again from scratch.
                    self.trial = Trial::None;
                    self.intervals.clear();
                } else {
                    // Pixels were not the limit: undo. If the sort is not throttled yet, try that; if it is, stop trying.
                    self.change_level(self.level - 1, Trial::None);
                    if self.throttled {
                        self.hold = HOLD_FRAMES;
                    } else {
                        self.throttled = true;
                        self.trial = Trial::Throttle { before };
                    }
                }
            }
            Trial::Throttle { before } => {
                if median <= before * 0.9 {
                    self.trial = Trial::None;
                    self.intervals.clear();
                } else {
                    self.throttled = false;
                    self.trial = Trial::None;
                    self.intervals.clear();
                    self.hold = HOLD_FRAMES;
                }
            }
            Trial::Release => {
                if slow {
                    self.throttled = true;
                    self.up_after = (self.up_after * 2).min(UP_AFTER_MAX);
                } else {
                    self.up_after = UP_AFTER;
                }
                self.trial = Trial::None;
                self.steady = 0;
                self.intervals.clear();
            }
            Trial::Up => {
                if slow {
                    self.change_level(self.level + 1, Trial::None);
                    self.up_after = (self.up_after * 2).min(UP_AFTER_MAX);
                } else {
                    self.trial = Trial::None;
                    self.up_after = UP_AFTER;
                    self.intervals.clear();
                }
            }
            Trial::None => {
                if slow && self.level < self.lowest && self.hold == 0 {
                    self.change_level(self.level + 1, Trial::Down { before: median });
                } else if median <= 1.05 * self.target_ms && self.steady >= self.up_after && (self.throttled || self.level > 0) {
                    if self.throttled {
                        // Lift the throttle first: an exact order costs the student nothing to see, a blurred picture does.
                        self.throttled = false;
                        self.trial = Trial::Release;
                        self.intervals.clear();
                        self.steady = 0;
                    } else {
                        self.change_level(self.level - 1, Trial::Up);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: f64 = 1000.0 / 60.0;

    /// Draw `frames` moving frames, each costing `cost(scale)` ms; returns the scales chosen.
    fn drive(g: &mut Governor, clock: &mut f64, frames: usize, cost: impl Fn(f32) -> f64) -> Vec<f32> {
        let mut scale = g.frame(*clock, true);
        let mut chosen = vec![scale];
        for _ in 0..frames {
            *clock += cost(scale);
            scale = g.frame(*clock, true);
            chosen.push(scale);
        }
        chosen
    }

    /// Like `drive`, but the cost also depends on whether the frame sorted (`sorted_cost` extra when it did).
    fn drive_sorting(g: &mut Governor, clock: &mut f64, frames: usize, cost: impl Fn(f32, bool) -> f64) -> (Vec<f32>, Vec<bool>) {
        let mut scale = g.frame(*clock, true);
        let mut allowed = g.sort_allowed();
        let (mut scales, mut sorts) = (vec![scale], vec![allowed]);
        for _ in 0..frames {
            *clock += cost(scale, allowed);
            scale = g.frame(*clock, true);
            allowed = g.sort_allowed();
            scales.push(scale);
            sorts.push(allowed);
        }
        (scales, sorts)
    }

    /// A GPU-bound machine: frame time follows the pixel count.
    fn gpu_bound(scale: f32) -> f64 {
        40.0 * f64::from(scale) * f64::from(scale)
    }

    #[test]
    fn a_fast_machine_stays_at_full_resolution() {
        let mut g = Governor::new(TARGET);
        let mut clock = 0.0;
        let chosen = drive(&mut g, &mut clock, 500, |_| 9.0);
        assert!(chosen.iter().all(|&s| s == 1.0));
    }

    #[test]
    fn a_gpu_bound_machine_steps_down_until_it_keeps_up() {
        let mut g = Governor::new(TARGET);
        let mut clock = 0.0;
        let chosen = drive(&mut g, &mut clock, 400, gpu_bound);
        let end = *chosen.last().unwrap();
        assert!(end < 1.0, "it should have stepped down");
        assert!(gpu_bound(end) <= 1.2 * TARGET, "and kept up at {end}: {} ms", gpu_bound(end));
        assert!(chosen.iter().all(|&s| s >= 0.5), "never below the lowest rung");
    }

    #[test]
    fn a_step_that_does_not_help_is_undone_and_not_repeated() {
        // The CPU is the limit: 30 ms whatever the resolution.
        let mut g = Governor::new(TARGET);
        let mut clock = 0.0;
        let chosen = drive(&mut g, &mut clock, 250, |_| 30.0);
        assert_eq!(*chosen.last().unwrap(), 1.0, "back at full resolution");
        let stepped = chosen.iter().filter(|&&s| s < 1.0).count();
        assert!(stepped <= 2 * WINDOW + 1, "tried once for one window, then held: {stepped} frames below 1");
        // It keeps holding for the rest of the hold period (the revert came about WINDOW frames into the 250).
        let more = drive(&mut g, &mut clock, 40, |_| 30.0);
        assert!(more.iter().all(|&s| s == 1.0));
        // And once the hold is over it tries again, in case the load changed.
        let later = drive(&mut g, &mut clock, HOLD_FRAMES as usize, |_| 30.0);
        assert!(later.iter().any(|&s| s < 1.0));
    }

    #[test]
    fn it_climbs_back_when_the_load_drops() {
        let mut g = Governor::new(TARGET);
        let mut clock = 0.0;
        drive(&mut g, &mut clock, 300, gpu_bound);
        assert!(g.moving_scale() < 1.0);
        let chosen = drive(&mut g, &mut clock, 400, |_| 8.0);
        assert_eq!(*chosen.last().unwrap(), 1.0, "a light scene is drawn at full resolution again");
    }

    #[test]
    fn a_failed_climb_waits_twice_as_long_before_the_next() {
        // Full resolution is too slow (30 ms), the rung below is fine (10 ms): the climb always fails.
        let cost = |s: f32| if s >= 1.0 { 30.0 } else { 10.0 };
        let mut g = Governor::new(TARGET);
        let mut clock = 0.0;
        let chosen = drive(&mut g, &mut clock, 1200, cost);
        let climbs: Vec<usize> = chosen.windows(2).enumerate().filter(|(_, w)| w[0] < 1.0 && w[1] == 1.0).map(|(i, _)| i).collect();
        assert!(climbs.len() >= 3, "it keeps trying: {climbs:?}");
        let gaps: Vec<usize> = climbs.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(gaps[1] > gaps[0], "each wait is longer than the last: {gaps:?}");
    }

    #[test]
    fn a_pause_between_gestures_is_not_a_slow_frame() {
        let mut g = Governor::new(TARGET);
        let mut clock = 0.0;
        // Fast frames, a long pause, fast frames, repeated: the pauses must not read as slow frames.
        for _ in 0..40 {
            drive(&mut g, &mut clock, 5, |_| 9.0);
            clock += 2000.0;
        }
        assert_eq!(g.moving_scale(), 1.0);
    }

    #[test]
    fn the_full_resolution_frame_comes_after_the_picture_stands_still() {
        let mut g = Governor::new(TARGET);
        let mut clock = 0.0;
        drive(&mut g, &mut clock, 300, gpu_bound);
        let low = g.moving_scale();
        assert!(low < 1.0);
        let last_move = clock;
        assert_eq!(g.settle_deadline(), Some(last_move + SETTLE_MS));
        // Standing still, but not for long enough: still the moving scale (a brief pause mid-drag).
        assert_eq!(g.frame(last_move + SETTLE_MS - 1.0, false), low);
        assert!(g.settle_deadline().is_some());
        // Long enough: full resolution, and nothing more to draw.
        assert_eq!(g.frame(last_move + SETTLE_MS, false), 1.0);
        assert_eq!(g.settle_deadline(), None);
        // The next gesture starts from what was learned, not from scratch.
        assert_eq!(g.frame(last_move + 5000.0, true), low);
    }

    #[test]
    fn nothing_is_pending_when_the_last_frame_was_already_full() {
        let mut g = Governor::new(TARGET);
        assert_eq!(g.settle_deadline(), None);
        g.frame(0.0, true);
        assert_eq!(g.settle_deadline(), None);
    }

    #[test]
    fn when_the_sort_is_the_cost_the_governor_throttles_it_and_not_the_resolution() {
        // 6 ms a frame, plus 18 ms when the frame sorts, whatever the resolution: the sort is the limit.
        let cost = |_: f32, sorted: bool| 6.0 + if sorted { 18.0 } else { 0.0 };
        let mut g = Governor::new(TARGET);
        let mut clock = 0.0;
        let (scales, sorts) = drive_sorting(&mut g, &mut clock, 200, cost);
        assert!(g.sort_throttled(), "the sort is throttled");
        assert_eq!(*scales.last().unwrap(), 1.0, "and the picture is not blurred for it");
        let late = &sorts[100..];
        let sorted = late.iter().filter(|&&s| s).count();
        assert!(sorted > 0 && sorted * 4 < late.len(), "a sort now and then, not every frame: {sorted} of {}", late.len());
    }

    #[test]
    fn a_throttle_that_does_not_help_is_lifted() {
        // 30 ms whatever is done.
        let mut g = Governor::new(TARGET);
        let mut clock = 0.0;
        drive_sorting(&mut g, &mut clock, 120, |_, _| 30.0);
        assert!(!g.sort_throttled());
    }

    #[test]
    fn the_throttle_is_lifted_when_the_load_drops() {
        let mut g = Governor::new(TARGET);
        let mut clock = 0.0;
        drive_sorting(&mut g, &mut clock, 120, |_, sorted| 6.0 + if sorted { 18.0 } else { 0.0 });
        assert!(g.sort_throttled());
        drive_sorting(&mut g, &mut clock, 300, |_, sorted| 4.0 + if sorted { 3.0 } else { 0.0 });
        assert!(!g.sort_throttled(), "a light scene sorts every frame again");
    }

    #[test]
    fn a_picture_that_stands_still_always_sorts() {
        let mut g = Governor::new(TARGET);
        let mut clock = 0.0;
        drive_sorting(&mut g, &mut clock, 120, |_, sorted| 6.0 + if sorted { 18.0 } else { 0.0 });
        assert!(g.sort_throttled());
        for k in 0..10 {
            g.frame(clock + 1.0 + f64::from(k), false);
            assert!(g.sort_allowed());
        }
        // A brief pause mid-gesture is not yet "still"; after the settle delay the order should be exact.
        g.frame(clock + SETTLE_MS - 1.0, false);
        assert!(!g.picture_settled());
        g.frame(clock + SETTLE_MS, false);
        assert!(g.picture_settled());
        g.frame(clock + SETTLE_MS + 5.0, true);
        assert!(!g.picture_settled(), "moving again");
    }

    #[test]
    fn a_pinned_governor_draws_moving_frames_at_its_scale_and_settles_to_full() {
        let mut g = Governor::pinned(TARGET, 0.5);
        let mut clock = 0.0;
        let chosen = drive(&mut g, &mut clock, 200, |_| 40.0);
        assert!(chosen.iter().all(|&s| s == 0.5), "slow frames do not move it");
        assert_eq!(g.settle_deadline(), Some(clock + SETTLE_MS));
        assert_eq!(g.frame(clock + SETTLE_MS, false), 1.0);
        assert_eq!(g.settle_deadline(), None);
    }

    #[test]
    fn the_minimum_scale_is_respected() {
        let mut g = Governor::new(TARGET).with_minimum_scale(0.7);
        let mut clock = 0.0;
        let chosen = drive(&mut g, &mut clock, 600, |s| 100.0 * f64::from(s));
        assert!(chosen.iter().all(|&s| s >= 0.7), "{:?}", chosen.iter().cloned().fold(1.0f32, f32::min));
    }
}
