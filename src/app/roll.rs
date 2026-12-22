//! Smooth roll-up and open: the timing only (pure, tested). The box's window changes size once
//! (full size before it opens, small size after it has closed); only the part that is drawn grows
//! or shrinks in between.

use std::time::{Duration, Instant};

/// How long a whole roll-up or opening takes.
pub(super) const ROLL: Duration = Duration::from_millis(150);
/// Longest wait for the window to get its full size before the animation starts anyway.
const WINDOW_WAIT: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug)]
pub(super) struct Roll {
    /// Where the box is heading: open, or rolled up.
    pub open: bool,
    /// How open it was (0 rolled up, 1 open) when it last turned.
    from: f32,
    /// When the movement began (None = none, or still waiting for the window).
    start: Option<Instant>,
    /// Opening, and the window is not at its full size yet.
    waiting: Option<Instant>,
    /// The movement still has to be played (false = jump there).
    animate: bool,
    /// Height drawn at the last frame (points).
    pub drawn: f32,
    /// The last frame drawn was still on its way (the last step may not have been drawn yet).
    pub busy: bool,
}

impl Roll {
    pub fn settled(open: bool) -> Roll {
        Roll { open, from: if open { 1.0 } else { 0.0 }, start: None, waiting: None, animate: false, drawn: f32::MAX, busy: false }
    }

    fn target(&self) -> f32 {
        if self.open {
            1.0
        } else {
            0.0
        }
    }

    /// The time the rest of the way takes: the same speed wherever it turned round.
    fn length(&self) -> Duration {
        ROLL.mul_f32((self.target() - self.from).abs().clamp(0.0, 1.0))
    }

    /// How open the box is now (0..1), easing out.
    pub fn openness(&self, now: Instant) -> f32 {
        if self.waiting.is_some() {
            return if self.animate { self.from } else { self.target() };
        }
        let Some(start) = self.start else { return self.target() };
        let len = self.length().as_secs_f32();
        let t = if len > 0.0 { (now.saturating_duration_since(start).as_secs_f32() / len).clamp(0.0, 1.0) } else { 1.0 };
        let eased = 1.0 - (1.0 - t).powi(3);
        self.from + (self.target() - self.from) * eased
    }

    /// Something is moving, so frames are needed.
    pub fn moving(&self, now: Instant) -> bool {
        (self.animate && self.waiting.is_some()) || self.start.is_some_and(|s| now.saturating_duration_since(s) < self.length())
    }

    /// Moving, or the window does not have its final size yet (its height must not be saved).
    pub fn unsettled(&self, now: Instant) -> bool {
        self.waiting.is_some() || self.moving(now)
    }

    /// Head for `open` from wherever the box is now. `animate` false = jump there.
    pub fn turn(&mut self, open: bool, animate: bool, now: Instant) {
        if open == self.open {
            return;
        }
        let at = self.openness(now);
        self.open = open;
        self.from = at;
        self.animate = animate;
        self.start = (animate && !open).then_some(now);
        // Opening waits for the window to grow first.
        self.waiting = open.then_some(now);
    }

    /// Called each frame while waiting: the movement starts once the window is full size.
    pub fn window_full(&mut self, full: bool, now: Instant) {
        if let Some(since) = self.waiting {
            if full || now.saturating_duration_since(since) > WINDOW_WAIT {
                self.waiting = None;
                self.start = self.animate.then_some(now);
            }
        }
    }

    /// The height to draw, between `rolled` and `full`.
    pub fn height(&self, rolled: f32, full: f32, now: Instant) -> f32 {
        rolled + (full - rolled).max(0.0) * self.openness(now)
    }
}

/// The short pause before a rolled-up box opens (the "After a short pause" choice, and files
/// held over it).
pub(super) const HOVER_PAUSE: Duration = Duration::from_millis(300);

/// How the mouse opens a rolled-up box (Settings > Box behaviour).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum HoverOpen {
    AtOnce,
    Pause,
    Click,
    /// Only a double-click on the title.
    Off,
}

impl HoverOpen {
    /// From the saved settings: the on/off switch of earlier versions, and how it opens when on.
    pub(super) fn from_settings(on: bool, how: u8) -> HoverOpen {
        match (on, how) {
            (false, _) => HoverOpen::Off,
            (true, 1) => HoverOpen::Pause,
            (true, 2) => HoverOpen::Click,
            (true, _) => HoverOpen::AtOnce,
        }
    }
}

/// What the mouse does to a rolled-up box in this frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum HoverStep {
    /// Leave it as it is (no pause running).
    Stay,
    Open,
    /// No longer held open by the mouse (no pause running).
    Close,
    /// The pause is running: look again after this long.
    Wait(Duration),
}

/// `open` = already held open; `files` = files are being dragged over it (that opens it in the
/// click mode too); `waited` = how long the pause has been running.
pub(super) fn hover_step(how: HoverOpen, open: bool, inside: bool, button_down: bool, files: bool, waited: Option<Duration>) -> HoverStep {
    if how == HoverOpen::Off {
        return HoverStep::Close;
    }
    if !inside && !files {
        // (A drag that started in the box keeps it open.)
        return if button_down { HoverStep::Stay } else { HoverStep::Close };
    }
    if open {
        return HoverStep::Stay;
    }
    if how == HoverOpen::AtOnce {
        return HoverStep::Open;
    }
    // A held button (the box is being dragged by its title) does not start the pause.
    if files || (how == HoverOpen::Pause && !button_down) {
        return match HOVER_PAUSE.checked_sub(waited.unwrap_or_default()) {
            Some(left) if !left.is_zero() => HoverStep::Wait(left),
            _ => HoverStep::Open,
        };
    }
    HoverStep::Stay
}

/// Whether the mouse at height `y` counts as over the box. While it closes (and once closed),
/// only what was last drawn counts, so the empty part of the window does not pull it open again.
pub(super) fn pointer_counts(y: f32, roll: Option<&Roll>) -> bool {
    match roll {
        Some(r) if !r.open => y <= r.drawn,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn opens_after_the_window_grew_and_eases_out() {
        let t = Instant::now();
        let mut r = Roll::settled(false);
        r.turn(true, true, t);
        assert!(r.unsettled(t) && r.moving(t));
        assert_eq!(r.openness(t + ms(50)), 0.0, "waits for the window");
        r.window_full(true, t);
        let (a, b) = (r.openness(t + ms(50)), r.openness(t + ms(100)));
        assert!(a > 0.5 && b > a && b < 1.0, "fast first, then slower: {a} {b}");
        assert_eq!(r.openness(t + ms(150)), 1.0);
        assert!(!r.moving(t + ms(150)) && !r.unsettled(t + ms(150)));
        assert_eq!(r.height(30.0, 230.0, t + ms(150)), 230.0);
    }

    #[test]
    fn turns_round_from_where_it_is() {
        let t = Instant::now();
        let mut r = Roll::settled(true);
        r.turn(false, true, t);
        let at = r.openness(t + ms(40));
        r.turn(true, true, t + ms(40));
        r.window_full(true, t + ms(40));
        assert!((r.openness(t + ms(40)) - at).abs() < 1e-4);
        // Less far to go, so less time.
        assert_eq!(r.openness(t + ms(40) + ROLL.mul_f32(1.0 - at) + ms(1)), 1.0);
        // Asking for the same again changes nothing.
        let before = r.openness(t + ms(60));
        r.turn(true, true, t + ms(60));
        assert_eq!(r.openness(t + ms(60)), before);
    }

    #[test]
    fn without_animation_it_jumps() {
        let t = Instant::now();
        let mut r = Roll::settled(true);
        r.turn(false, false, t);
        assert_eq!(r.openness(t), 0.0);
        assert!(!r.moving(t) && !r.unsettled(t));
        r.turn(true, false, t);
        assert_eq!(r.openness(t), 1.0);
        assert!(r.unsettled(t) && !r.moving(t), "the window still has to grow");
        r.window_full(true, t);
        assert!(!r.unsettled(t));
    }

    #[test]
    fn a_window_that_never_grows_is_not_waited_for() {
        let t = Instant::now();
        let mut r = Roll::settled(false);
        r.turn(true, false, t);
        r.window_full(false, t + ms(100));
        assert!(r.unsettled(t + ms(100)));
        r.window_full(false, t + ms(600));
        assert!(!r.unsettled(t + ms(600)));
    }

    #[test]
    fn hover_opens_as_chosen() {
        use HoverOpen::*;
        use HoverStep::*;
        let step = |how, inside, down, files, waited: Option<u64>| hover_step(how, false, inside, down, files, waited.map(ms));
        assert_eq!(step(AtOnce, true, false, false, None), Open);
        assert_eq!(step(Pause, true, false, false, None), Wait(HOVER_PAUSE));
        assert_eq!(step(Pause, true, false, false, Some(100)), Wait(ms(200)));
        assert_eq!(step(Pause, true, false, false, Some(300)), Open);
        // Leaving before the pause is over cancels it.
        assert_eq!(step(Pause, false, false, false, Some(100)), Close);
        // Dragging the title does not open the box.
        assert_eq!(step(Pause, true, true, false, Some(400)), Stay);
        assert_eq!(step(Click, true, false, false, None), Stay);
        // Files held over it open it after the pause, in click mode too.
        assert_eq!(step(Click, false, false, true, None), Wait(HOVER_PAUSE));
        assert_eq!(step(Click, true, false, true, Some(300)), Open);
        assert_eq!(step(AtOnce, false, false, true, None), Open);
        assert_eq!(step(Off, true, false, true, Some(900)), Close);
        // Once open it stays while the mouse is over it, and closes when it leaves.
        assert_eq!(hover_step(Click, true, true, false, false, None), Stay);
        assert_eq!(hover_step(Click, true, false, false, false, None), Close);
        assert_eq!(hover_step(Click, true, false, true, false, None), Stay);
        assert_eq!(HoverOpen::from_settings(true, 0), AtOnce);
        assert_eq!(HoverOpen::from_settings(true, 2), Click);
        assert_eq!(HoverOpen::from_settings(false, 2), Off);
    }

    #[test]
    fn closing_counts_the_mouse_only_on_what_is_drawn() {
        let t = Instant::now();
        let mut r = Roll::settled(true);
        r.turn(false, true, t);
        r.drawn = 80.0;
        assert!(pointer_counts(50.0, Some(&r)));
        assert!(!pointer_counts(120.0, Some(&r)));
        r.turn(true, true, t + ms(10));
        assert!(pointer_counts(120.0, Some(&r)));
        assert!(pointer_counts(120.0, Some(&Roll::settled(false))));
        assert!(pointer_counts(120.0, None));
    }
}
