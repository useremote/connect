//! Whether the engine's picture and sound may leave this computer now.
//!
//! An engine for an Administrative stream keeps capturing while the computer is locked, and Windows draws the clock of the
//! lock screen, with its notifications, where the engine can see it. So Remote Connect asks Windows before it passes on
//! each packet, and keeps back everything from the first one after the lock. The engine goes on, and with it the
//! stream's transfers. After the unlock, what the engine captured before has to run out first. Then it is asked for a
//! keyframe, and the stream goes on from that: a viewer can't decode anything else after a gap.
//!
//! A permission prompt keeps nothing back. The engine can't see it.
use std::time::{Duration, Instant};

/// How long a picture may take from the capture to here.
const DRAIN: Duration = Duration::from_millis(300);
/// How often to ask for a keyframe that doesn't come.
const AGAIN: Duration = Duration::from_secs(1);

const KEYFRAME: u8 = 1;
const DELTA: u8 = 2;
const AUDIO: u8 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    #[default]
    Open,
    /// The lock screen or another security screen is shown.
    Held,
    /// The ordinary desktop is back. Pictures from before may still arrive until then.
    Draining(Instant),
    /// Asked for a keyframe at this time.
    Asked(Instant),
}

#[derive(Default)]
pub(super) struct Withhold(State);

impl Withhold {
    /// For a new engine. `private`: whether the desktop shows something no viewer may see (Gate::private).
    pub(super) fn begin(&mut self, private: bool) {
        self.0 = if private { State::Held } else { State::Open };
    }

    /// Whether a packet of this kind may be passed on.
    pub(super) fn passes(&mut self, kind: Option<u8>, private: impl FnOnce() -> bool, now: Instant) -> bool {
        let Some(kind @ (KEYFRAME | DELTA | AUDIO)) = kind else { return true };
        self.see(private(), now);
        if matches!(self.0, State::Asked(_)) && kind == KEYFRAME { self.0 = State::Open; }
        self.0 == State::Open
    }

    /// Call at each look at the desktop. True when the engine should be asked for a keyframe now.
    pub(super) fn wants_keyframe(&mut self, private: bool, now: Instant) -> bool {
        self.see(private, now);
        let due = match self.0 {
            State::Draining(until) => now >= until,
            State::Asked(at) => now >= at + AGAIN,
            _ => false,
        };
        if due { self.0 = State::Asked(now); }
        due
    }

    /// Whether anything is kept back. Viewers can't ask for a keyframe meanwhile.
    pub(super) fn holds(&self) -> bool {
        self.0 != State::Open
    }

    fn see(&mut self, private: bool, now: Instant) {
        if private { self.0 = State::Held; } else if self.0 == State::Held { self.0 = State::Draining(now + DRAIN); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_leaves_from_the_lock_until_a_keyframe_asked_for_after_it() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut held = Withhold::default();
        let all = |held: &mut Withhold, private, ms| [1, 2, 3].map(|kind| held.passes(Some(kind), || private, at(ms)));
        assert_eq!(all(&mut held, false, 0), [true; 3]);
        assert!(!held.wants_keyframe(false, at(0)));
        assert_eq!(all(&mut held, true, 10), [false; 3]);
        // Its format, display and statistics show nothing.
        assert!([4, 5, 6].iter().all(|&kind| held.passes(Some(kind), || true, at(11))) && held.passes(None, || true, at(11)));
        assert!(!held.wants_keyframe(true, at(400)) && held.holds());
        // Unlocked: captured before that, however whole the picture is.
        assert_eq!(all(&mut held, false, 1_000), [false; 3]);
        assert!(!held.wants_keyframe(false, at(1_200)));
        // Locked again meanwhile, so it starts over.
        assert!(!held.passes(Some(1), || true, at(1_250)));
        assert!(!held.wants_keyframe(false, at(1_400)));
        assert_eq!(all(&mut held, false, 1_650), [false; 3]);
        assert!(held.wants_keyframe(false, at(1_700)));
        assert!(!held.wants_keyframe(false, at(2_600)), "once a second");
        assert!(held.wants_keyframe(false, at(2_700)));
        assert_eq!([2, 3, 1, 2, 3].map(|kind| held.passes(Some(kind), || false, at(2_750))), [false, false, true, true, true]);
        assert!(!held.holds());
    }

    #[test]
    fn a_new_engine_starts_from_what_is_shown() {
        let mut held = Withhold::default();
        held.begin(true);
        assert!(!held.passes(Some(1), || false, Instant::now()), "captured while it was locked");
        held.begin(false);
        assert!(held.passes(Some(1), || false, Instant::now()));
    }
}
