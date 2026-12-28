//! Whether remote input may reach the engine now, and every reason it may not.
//!
//! A pause under a running engine begins only through `look` (one of Windows' own screens), `ask` (the person here is
//! asked about a connection) and `narrowed` (the dashboard takes input away). All release what the viewer holds, so no
//! key stays down behind it, and end an engine that won't take the release. Disconnect and the emergency lock end the
//! stream as well, and an access change or a limit set here replaces the engine: closing its input releases everything.
use super::engine::Engine;
use crate::{policy::Permissions, secure_desktop::{Reason, Source, Watch}};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// How long remote input still waits after a consent prompt closed, so a click meant for it lands nowhere.
pub(super) const CONSENT_QUIET: Duration = Duration::from_millis(500);

/// The stream whose engine took no more input, and was ended.
#[derive(Debug, PartialEq)]
pub(super) struct Stuck(pub(super) String);

pub(super) struct Gate<S> {
    /// Windows' own secure screens, which remote input can't reach, and what the viewer holds (secure_desktop.rs).
    desktop: Watch<S>,
    /// True while this computer keeps the link down (Bridge::hold).
    hold: watch::Receiver<bool>,
    /// While the person here is asked about a connection, and for a moment after, remote input waits: whoever is
    /// already connected could answer for them.
    asking: bool,
    quiet_until: Option<Instant>,
}

impl<S: Source> Gate<S> {
    pub(super) fn new(desktop: S, hold: watch::Receiver<bool>) -> Self {
        Self { desktop: Watch::new(desktop), hold, asking: false, quiet_until: None }
    }

    /// Passes a line to the engine if a stream with these permissions may send it now, and drops it otherwise.
    pub(super) async fn pass(&mut self, line: &str, allowed: Permissions, engine: &mut Engine) {
        if !self.admits(line, allowed) { return; }
        if line.len() <= 64 && !line.contains(['\n', '\r']) && engine.write(line).await { self.desktop.sent(line); } else { engine.give_up(); }
    }

    fn admits(&self, line: &str, allowed: Permissions) -> bool {
        let waits = self.desktop.blocked() || self.asking || self.quiet_until.is_some_and(|until| Instant::now() < until);
        // Choosing a display isn't input for a screen or a prompt, so it needn't wait for one.
        allowed.allows_line(line) && !self.shut() && (!waits || line.starts_with("display "))
    }

    /// Disconnect or the emergency lock: this computer takes nothing more from the dashboard.
    pub(super) fn shut(&self) -> bool {
        self.held() || crate::settings::locked()
    }

    pub(super) fn held(&self) -> bool {
        *self.hold.borrow()
    }

    /// Waits until the desktop should be looked at again.
    pub(super) async fn due(&self) {
        self.desktop.due().await;
    }

    /// Looks at the desktop that receives input. Some when the reason to tell the dashboard changed, None in it when
    /// input goes on.
    pub(super) async fn look(&mut self, engine: &mut Option<Engine>) -> Result<Option<Option<Reason>>, Stuck> {
        let was = self.desktop.blocked();
        let change = self.desktop.look();
        // On both sides of the pause: Windows may have ignored the first release.
        if self.desktop.blocked() != was { self.release(engine).await?; }
        Ok(change)
    }

    /// The person here is about to be asked. Input waits from now until `answered`, and a moment longer.
    pub(super) async fn ask(&mut self, engine: &mut Option<Engine>) -> Result<(), Stuck> {
        self.release(engine).await?;
        self.asking = true;
        Ok(())
    }

    /// The stream just lost keys or buttons it could send, so it can't let go of them itself any more.
    pub(super) async fn narrowed(&mut self, engine: &mut Option<Engine>) -> Result<(), Stuck> {
        self.release(engine).await
    }

    /// Nobody is asked any more.
    pub(super) fn answered(&mut self) {
        if std::mem::take(&mut self.asking) { self.quiet_until = Some(Instant::now() + CONSENT_QUIET); }
    }

    /// The Windows screen the dashboard was told about.
    pub(super) fn shown(&self) -> Option<Reason> {
        self.desktop.shown()
    }

    /// Whether Windows says now that this computer is locked.
    pub(super) fn locked(&self) -> bool {
        self.desktop.locked()
    }

    /// Whether the desktop shows something at this moment that no viewer may see.
    pub(super) fn private(&self) -> bool {
        self.desktop.private()
    }

    /// The engine is gone, which released everything. True when a Windows screen was reported and no longer is.
    pub(super) fn stream_ended(&mut self) -> bool {
        self.desktop.stream_ended()
    }

    /// Releases what the viewer holds down. An engine that doesn't take it is ended, which releases it too: closing its
    /// input does, and it is killed if it hangs.
    async fn release(&mut self, engine: &mut Option<Engine>) -> Result<(), Stuck> {
        let lines = self.desktop.releases();
        let Some(running) = engine.as_mut().filter(|_| !lines.is_empty()) else { return Ok(()) };
        if running.release(&lines).await {
            self.desktop.released();
            return Ok(());
        }
        let stuck = Stuck(running.id.clone());
        *engine = None;
        Err(stuck)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secure_desktop::{Look, tests::Fake};
    use Why::*;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Why { Permission, Hold, Lock, Screen, Asked, Quiet }

    /// A gate, and all that can close it. Without an engine: these tests are about the answer.
    struct Rig { gate: Gate<Fake>, desktop: Fake, hold: watch::Sender<bool>, allowed: Permissions }

    impl Rig {
        fn new() -> Self {
            let (hold, held) = watch::channel(false);
            let desktop = Fake::new();
            Self { gate: Gate::new(desktop.clone(), held), desktop, hold, allowed: Permissions::ALL }
        }

        fn admits(&self, line: &str) -> bool { self.gate.admits(line, self.allowed) }

        async fn close(&mut self, why: Why) {
            match why {
                Permission => self.allowed = Permissions::NONE,
                Hold => { self.hold.send_replace(true); }
                Lock => crate::settings::set_locked_for_test(true),
                Screen => { self.desktop.show(Look::Secure(Reason::Uac)); self.gate.look(&mut None).await.unwrap(); }
                Asked => self.gate.ask(&mut None).await.unwrap(),
                Quiet => self.gate.quiet_until = Some(Instant::now() + Duration::from_secs(60)),
            }
        }

        async fn open(&mut self, why: Why) {
            match why {
                Permission => self.allowed = Permissions::ALL,
                Hold => { self.hold.send_replace(false); }
                Lock => crate::settings::set_locked_for_test(false),
                Screen => { self.desktop.show(Look::Default); self.gate.look(&mut None).await.unwrap(); }
                // Without the quiet moment it starts, which has its own test.
                Asked => { let quiet = self.gate.quiet_until; self.gate.answered(); self.gate.quiet_until = quiet; }
                Quiet => self.gate.quiet_until = Some(Instant::now()),
            }
        }
    }

    #[tokio::test]
    async fn every_reason_closes_the_gate_until_the_last_one_ends() {
        crate::settings::unlocked_for_test(async {
            let reasons = [Permission, Hold, Lock, Screen, Asked, Quiet];
            for first in reasons {
                let mut rig = Rig::new();
                assert!(rig.admits("down 65") && rig.admits("display 1"));
                rig.close(first).await;
                for line in ["down 65", "up 65", "move 5 5", "press 1"] { assert!(!rig.admits(line), "{first:?} {line}"); }
                assert_eq!(rig.admits("display 1"), matches!(first, Screen | Asked | Quiet), "{first:?}");
                rig.open(first).await;
                assert!(rig.admits("down 65"), "{first:?} ended");
                for second in reasons.into_iter().filter(|&s| s != first) {
                    rig.close(first).await;
                    rig.close(second).await;
                    rig.open(first).await;
                    assert!(!rig.admits("down 65"), "{first:?} ended, {second:?} goes on");
                    rig.open(second).await;
                    assert!(rig.admits("down 65"), "{first:?}, then {second:?} ended");
                }
            }
        }).await;
    }

    #[tokio::test]
    async fn input_stays_out_for_a_moment_after_the_prompt() {
        crate::settings::unlocked_for_test(async {
            let mut rig = Rig::new();
            rig.gate.answered();
            assert!(rig.admits("press 1"), "nobody was asked");
            rig.close(Asked).await;
            rig.gate.answered();
            assert!(!rig.admits("press 1"));
            rig.gate.answered();
            tokio::time::sleep(CONSENT_QUIET + Duration::from_millis(50)).await;
            assert!(rig.admits("press 1"), "said again, it doesn't start over");
        }).await;
    }

    #[cfg(windows)]
    use super::super::{engine::Frame, tests::{OPTIONS, STREAM}};

    #[cfg(windows)]
    async fn engine(script: &str) -> (tempfile::TempDir, Option<Engine>, tokio::sync::mpsc::Receiver<Frame>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("engine.cmd");
        std::fs::write(&path, script).unwrap();
        let (out, frames) = tokio::sync::mpsc::channel(4);
        let engine = Engine::launch(&path, STREAM, "full", OPTIONS, out).await.unwrap();
        (dir, Some(engine), frames)
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn held_keys_go_up_before_each_pause_and_nothing_follows() {
        crate::settings::unlocked_for_test(async {
            let (dir, mut engine, _frames) = engine("@findstr \"^\" > \"%~dp0lines.txt\"\r\n").await;
            let mut rig = Rig::new();
            for line in ["down 17", "press 1"] { rig.gate.pass(line, rig.allowed, engine.as_mut().unwrap()).await; }
            // Asked first, then a Windows screen on top of it.
            rig.gate.ask(&mut engine).await.unwrap();
            rig.gate.pass("down 65", rig.allowed, engine.as_mut().unwrap()).await;
            rig.gate.answered();
            rig.gate.quiet_until = None;
            rig.gate.pass("down 18", rig.allowed, engine.as_mut().unwrap()).await;
            rig.desktop.show(Look::Secure(Reason::Uac));
            assert_eq!(rig.gate.look(&mut engine).await, Ok(None), "released at the first look, before it is told");
            rig.gate.pass("down 66", rig.allowed, engine.as_mut().unwrap()).await;
            // A Windows screen first, then asked behind it.
            rig.gate.ask(&mut engine).await.unwrap();
            rig.desktop.show(Look::Default);
            rig.gate.look(&mut engine).await.unwrap();
            rig.gate.pass("down 67", rig.allowed, engine.as_mut().unwrap()).await;
            rig.gate.answered();
            rig.gate.pass("down 68", rig.allowed, engine.as_mut().unwrap()).await;
            rig.gate.quiet_until = None;
            rig.gate.pass("wheel 120", rig.allowed, engine.as_mut().unwrap()).await;
            drop(engine);
            let lines = loop {
                let lines = std::fs::read_to_string(dir.path().join("lines.txt")).unwrap_or_default();
                if lines.contains("wheel 120") { break lines; }
                tokio::time::sleep(Duration::from_millis(20)).await;
            };
            assert_eq!(lines.lines().skip(1).collect::<Vec<_>>(),
                ["down 17", "press 1", "release 1", "up 17", "down 18", "up 18", "up 18", "up 18", "wheel 120"]);
        }).await;
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn an_engine_that_takes_no_release_is_ended() {
        for screen in [false, true] {
            let (_dir, mut engine, mut frames) = engine("@exit 3\r\n").await;
            assert!(frames.recv().await.unwrap().1.is_err(), "it exited");
            let mut rig = Rig::new();
            assert!(rig.gate.release(&mut engine).await.is_ok() && engine.is_some(), "nothing held, nothing to write");
            rig.gate.desktop.sent("down 17");
            let stuck = Err(Stuck(STREAM.into()));
            if screen {
                rig.desktop.show(Look::Secure(Reason::Uac));
                assert_eq!(rig.gate.look(&mut engine).await, stuck.map(|()| None));
            } else {
                assert_eq!(rig.gate.ask(&mut engine).await, stuck);
                assert!(!rig.gate.asking, "nobody is asked");
            }
            assert!(engine.is_none());
            assert_eq!(rig.gate.desktop.releases(), ["up 17"], "not forgotten, since it was never written");
        }
    }
}
