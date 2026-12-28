//! This computer's own choices, kept beside device.json, and the emergency lock.
//!
//! The lock fails closed. It is on from launch until its file has been read and found absent. While it is on,
//! the app keeps the streaming link down and cannot run the engine or pair. Only lock audit events can be sent.
//! Any file at its path, readable or not,
//! keeps it on, and only Unlock in the window removes it. An unreadable settings file reads as the most
//! restrictive choices, not the defaults.
use crate::policy::Permissions;
use remote_ui::Appearance;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

static LOCKED: AtomicBool = AtomicBool::new(true);

/// Whether the emergency lock is on. True until `load_lock` has found no lock file.
pub fn locked() -> bool {
    LOCKED.load(Ordering::SeqCst)
}

/// The lock file beside device.json. None when the settings folder is unknown, which keeps the lock on.
pub fn lock_path(dir: Option<&Path>) -> Option<PathBuf> {
    dir.map(|d| d.join("emergency-lock"))
}

/// Reads the lock at launch. Only a confirmed absent file turns it off.
pub fn load_lock(path: Option<&Path>) -> bool {
    let on = match path.map(fs::symlink_metadata) {
        Some(Err(e)) if e.kind() == io::ErrorKind::NotFound => false,
        _ => true,
    };
    LOCKED.store(on, Ordering::SeqCst);
    on
}

/// Turns the lock on at once, then records it. A failed write still leaves it on for this run.
pub fn engage(path: Option<&Path>) -> Result<(), String> {
    LOCKED.store(true, Ordering::SeqCst);
    crate::changed();
    let path = path.ok_or("The lock is on for now, but Remote Connect cannot locate its settings to keep it on after a restart.")?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("The lock is on for now, but couldn't be saved: {e}"))?;
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    fs::write(path, format!("{{\"locked\":true,\"since\":{stamp}}}\n")).map_err(|e| format!("The lock is on for now, but couldn't be saved: {e}"))
}

/// Removes the lock record first. The lock goes off only once the record is gone.
pub fn release(path: Option<&Path>) -> Result<(), String> {
    let path = path.ok_or("Remote Connect cannot locate its settings, so the lock stays on.")?;
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Couldn't remove the lock, so it stays on: {e}")),
    }
    LOCKED.store(false, Ordering::SeqCst);
    crate::changed();
    Ok(())
}

/// Held by every test that changes the process-wide lock flag.
#[cfg(test)]
static LOCK_FLAG: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Dropping it puts the lock back on, as a fresh process starts, also when the test failed.
#[cfg(test)]
pub struct HeldFlag(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

#[cfg(test)]
impl Drop for HeldFlag {
    fn drop(&mut self) {
        set_locked_for_test(true);
    }
}

#[cfg(test)]
pub fn hold_flag_for_test(on: bool) -> HeldFlag {
    let flag = HeldFlag(LOCK_FLAG.lock().unwrap_or_else(|e| e.into_inner()));
    set_locked_for_test(on);
    flag
}

/// Runs `test` with the lock off, then puts it back on, as a fresh process starts.
#[cfg(test)]
pub async fn unlocked_for_test<T>(test: impl std::future::Future<Output = T>) -> T {
    let _flag = hold_flag_for_test(false);
    test.await
}

#[cfg(test)]
pub fn set_locked_for_test(on: bool) {
    LOCKED.store(on, Ordering::SeqCst);
}

const SETUP_FILE: &str = "setup.json";

pub fn setup_complete(dir: Option<&Path>) -> bool {
    dir.and_then(|dir| fs::read(dir.join(SETUP_FILE)).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|value| value["setupComplete"].as_bool())
        .unwrap_or(false)
}

pub fn finish_setup(dir: Option<&Path>) -> Result<(), String> {
    use std::io::Write;

    let dir = dir.ok_or("Remote Connect cannot locate its settings.")?;
    let save = || -> io::Result<()> {
        fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(b"{\"setupComplete\":true}\n")?;
        temp.persist(dir.join(SETUP_FILE))?;
        Ok(())
    };
    save().map_err(|e| format!("Couldn't save setup: {e}"))
}

/// Saved as settings.json. Each field has a default, so settings from older versions still read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Started: people the dashboard lets in can start a stream. Kept after a restart.
    #[serde(alias = "autoEngine")]
    pub allow_connections: bool,
    pub lock_shortcut: Option<String>,
    /// Keep this computer from sleeping while it is plugged in and takes connections (awake.rs).
    pub keep_awake: bool,
    /// A Windows notification when someone starts or ends a stream.
    pub notify_viewers: bool,
    /// CPU, memory, uptimes and the Windows edition in the dashboard's health reports.
    pub share_health: bool,
    /// Lets the dashboard's owner ask this computer to send Wake-on-LAN packets to others on its network (wake.rs).
    pub wake_others: bool,
    /// The most a viewer may do here, whatever the dashboard grants. Clipboard and files are ignored: transfer.rs owns them.
    pub allow: Permissions,
    /// Ask me before each connection (consent.rs). A temporary pairing asks whatever this says.
    pub ask_before_connect: bool,
    /// Look for updates at start and once a day (view/). They are never installed without asking.
    pub check_updates: bool,
    /// The window's theme. Only a look, so it isn't part of what `narrows_to` weighs, and the dashboard never sees it.
    #[serde(serialize_with = "appearance_name", deserialize_with = "lenient_appearance")]
    pub appearance: Appearance,
}

fn appearance_name<S: serde::Serializer>(a: &Appearance, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(a.name())
}

/// A value this build doesn't know follows Windows.
fn lenient_appearance<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Appearance, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_str().map_or(Appearance::System, Appearance::parse))
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            allow_connections: true,
            lock_shortcut: None,
            keep_awake: false,
            notify_viewers: true,
            share_health: true,
            wake_others: true,
            allow: Permissions::ALL,
            ask_before_connect: false,
            check_updates: true,
            appearance: Appearance::System,
        }
    }
}

impl Settings {
    /// What an unreadable settings file means: nothing starts by itself and a viewer may only watch.
    pub const RESTRICTED: Self = Self {
        allow_connections: false,
        lock_shortcut: None,
        keep_awake: false,
        notify_viewers: true,
        share_health: false,
        wake_others: false,
        allow: Permissions { input: false, elevated: false, displays: false, clipboard: false, files: false, audio: false },
        ask_before_connect: true,
        check_updates: true,
        appearance: Appearance::System,
    };

    pub fn path(dir: Option<&Path>) -> Option<PathBuf> {
        dir.map(|d| d.join("settings.json"))
    }

    /// Whether `next` gives nobody more than these settings do, hides nothing, still looks for updates and leaves the
    /// lock shortcut alone. Such a change may be made while someone is connected; any other one could be theirs.
    pub fn narrows_to(&self, next: &Self) -> bool {
        self.allow.intersect(next.allow) == next.allow
            && next.ask_before_connect >= self.ask_before_connect
            && next.notify_viewers >= self.notify_viewers
            && next.share_health <= self.share_health
            && next.wake_others <= self.wake_others
            && next.lock_shortcut == self.lock_shortcut
            && next.check_updates >= self.check_updates
    }

    /// Defaults when there is no file. RESTRICTED, and a problem to show, when one exists but can't be read.
    pub fn load(path: Option<&Path>) -> (Self, Option<String>) {
        let Some(path) = path else { return (Self::RESTRICTED, Some("Remote Connect cannot locate its settings.".into())) };
        match fs::read(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => (Self::default(), None),
            Err(_) => (Self::RESTRICTED, Some("Remote Connect couldn't read its settings, so it uses the most restrictive ones. Change any setting to save new ones.".into())),
            Ok(bytes) => match serde_json::from_slice::<Self>(&bytes) {
                Ok(s) => (s, None),
                Err(_) => (Self::RESTRICTED, Some("Remote Connect's settings file is damaged, so it uses the most restrictive settings. Change any setting to save new ones.".into())),
            },
        }
    }

    pub fn save(&self, path: Option<&Path>) -> Result<(), String> {
        let path = path.ok_or("Cannot locate host settings.")?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("Couldn't save the setting: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        // Written beside and renamed, so a crash leaves the old file or the new one, never half of one.
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, json).and_then(|()| fs::rename(&temp, path)).map_err(|e| format!("Couldn't save the setting: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_completion_persists_and_defaults_to_incomplete() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!setup_complete(Some(dir.path())));
        fs::write(dir.path().join(SETUP_FILE), "{}").unwrap();
        assert!(!setup_complete(Some(dir.path())));
        finish_setup(Some(dir.path())).unwrap();
        finish_setup(Some(dir.path())).unwrap();
        assert!(setup_complete(Some(dir.path())));
    }

    /// Tests that change the process-wide lock flag hold LOCK_FLAG, so they never see each other's state.
    #[test]
    fn lock_fails_closed_and_persists() {
        let _flag = hold_flag_for_test(true);
        let dir = tempfile::tempdir().unwrap();
        let path = lock_path(Some(dir.path()));
        assert!(locked());
        assert!(load_lock(None), "no settings folder keeps it on");
        assert!(release(None).is_err() && locked());
        assert!(!load_lock(path.as_deref()), "no file means off");
        engage(path.as_deref()).unwrap();
        assert!(locked());
        assert!(load_lock(path.as_deref()), "kept after a restart");
        fs::write(path.as_ref().unwrap(), b"\xff not json").unwrap();
        assert!(load_lock(path.as_deref()), "any file keeps it on, whatever it holds");
        release(path.as_deref()).unwrap();
        assert!(!locked() && !path.as_ref().unwrap().exists());
        assert!(!load_lock(path.as_deref()));
        // A folder where the file should be cannot be removed as a file: the lock stays on.
        fs::create_dir(path.as_ref().unwrap()).unwrap();
        assert!(load_lock(path.as_deref()));
        assert!(release(path.as_deref()).is_err() && locked());
    }

    #[test]
    fn settings_default_read_back_and_fail_restricted() {
        let dir = tempfile::tempdir().unwrap();
        let path = Settings::path(Some(dir.path()));
        assert_eq!(Settings::load(path.as_deref()), (Settings::default(), None));
        assert!(Settings::default().wake_others && Settings::default().allow_connections);
        let mine = Settings { allow_connections: false, wake_others: false, lock_shortcut: Some("Ctrl+Alt+Shift+L".into()), share_health: false, allow: Permissions { audio: false, ..Permissions::ALL }, ..Settings::default() };
        mine.save(path.as_deref()).unwrap();
        assert_eq!(Settings::load(path.as_deref()).0, mine);
        fs::write(path.as_ref().unwrap(), r#"{"autoEngine":false,"keepInTray":false}"#).unwrap();
        let older = Settings::load(path.as_deref()).0;
        assert!(!older.allow_connections && older.notify_viewers && older.allow == Permissions::ALL, "missing fields take defaults");
        fs::write(path.as_ref().unwrap(), "{not json").unwrap();
        let (damaged, problem) = Settings::load(path.as_deref());
        assert_eq!(damaged, Settings::RESTRICTED);
        assert!(problem.is_some() && !damaged.allow_connections && !damaged.allow.input);
        assert_eq!(Settings::load(None).0, Settings::RESTRICTED);
    }

    #[test]
    fn only_narrowing_changes_are_safe_while_someone_is_connected() {
        let now = Settings::default();
        let off = |change: fn(&mut Settings)| { let mut s = now.clone(); change(&mut s); s };
        assert!(now.narrows_to(&off(|s| s.appearance = Appearance::Dark)), "a look gives nobody anything");
        let narrower: [fn(&mut Settings); 6] = [|s| s.allow.audio = false, |s| s.allow.input = false, |s| s.ask_before_connect = true,
            |s| s.share_health = false, |s| s.wake_others = false, |s| s.keep_awake = true];
        for change in narrower {
            let next = off(change);
            assert!(now.narrows_to(&next), "{next:?}");
            if next.keep_awake == now.keep_awake { assert!(!next.narrows_to(&now), "and back again gives more: {next:?}"); }
        }
        let others: [fn(&mut Settings); 3] = [|s| s.notify_viewers = false, |s| s.lock_shortcut = Some("Ctrl+Alt+L".into()), |s| s.check_updates = false];
        for change in others { assert!(!now.narrows_to(&off(change))); }
        assert!(!now.narrows_to(&off(|s| { s.allow.audio = false; s.notify_viewers = false; })), "one narrower choice doesn't carry another");
    }

    #[test]
    fn the_appearance_is_kept_and_unknown_values_follow_windows() {
        let dir = tempfile::tempdir().unwrap();
        let path = Settings::path(Some(dir.path()));
        for appearance in Appearance::ALL {
            let mine = Settings { appearance, ..Settings::default() };
            mine.save(path.as_deref()).unwrap();
            assert!(fs::read_to_string(path.as_ref().unwrap()).unwrap().contains(&format!("\"appearance\": \"{}\"", appearance.name())));
            assert_eq!(Settings::load(path.as_deref()), (mine, None));
        }
        for odd in ["", r#","appearance":"sepia""#, r#","appearance":null"#, r#","appearance":{"mode":1}"#] {
            fs::write(path.as_ref().unwrap(), format!(r#"{{"shareHealth":false{odd}}}"#)).unwrap();
            let (loaded, problem) = Settings::load(path.as_deref());
            assert_eq!((loaded.appearance, loaded.share_health, problem), (Appearance::System, false, None), "{odd}");
        }
    }

    #[test]
    fn a_saved_update_channel_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = Settings::path(Some(dir.path()));
        // Versions up to 1.0.0 let people choose one. The build's own counts now (channel.rs).
        for channel in ["dev", "stable", "beta", "nightly"] {
            fs::write(path.as_ref().unwrap(), serde_json::json!({ "updateChannel": channel, "shareHealth": false }).to_string()).unwrap();
            let (loaded, problem) = Settings::load(path.as_deref());
            assert_eq!((&loaded, problem), (&Settings { share_health: false, ..Settings::default() }, None), "{channel}");
            loaded.save(path.as_deref()).unwrap();
            assert!(!fs::read_to_string(path.as_ref().unwrap()).unwrap().contains("updateChannel"));
        }
    }

    #[test]
    fn looking_for_updates_is_on_until_switched_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = Settings::path(Some(dir.path()));
        fs::write(path.as_ref().unwrap(), "{}").unwrap();
        assert!(Settings::load(path.as_deref()).0.check_updates, "settings from before it had the choice");
        let off = Settings { check_updates: false, ..Settings::default() };
        off.save(path.as_deref()).unwrap();
        assert_eq!(Settings::load(path.as_deref()), (off, None));
    }
}
