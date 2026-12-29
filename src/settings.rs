//! This computer's own choices, kept beside device.json, and whether connections are stopped.
//!
//! Stopped fails closed. It is on from launch until the settings have been read and allow connections. While it is on,
//! no stream, terminal, file, transfer, power action or display change from the dashboard is accepted, whatever each
//! part believes. Waking other computers has a switch of its own. An unreadable settings file reads
//! as the most restrictive choices, not the defaults.
use crate::policy::Permissions;
use remote_ui::Appearance;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

static STOPPED: AtomicBool = AtomicBool::new(true);

/// Whether nobody may connect: Stop was chosen, or the settings aren't read yet.
pub fn stopped() -> bool {
    STOPPED.load(Ordering::SeqCst)
}

pub fn set_stopped(on: bool) {
    STOPPED.store(on, Ordering::SeqCst);
}

/// "Block all connections" of earlier versions, which kept a file of its own. It carries over as Stop. The file goes
/// only once that is saved.
pub fn carry_over_block(dir: Option<&Path>, saved: &mut Settings) {
    let Some(dir) = dir else { return };
    let file = dir.join("emergency-lock");
    if matches!(fs::symlink_metadata(&file), Err(e) if e.kind() == io::ErrorKind::NotFound) { return; }
    saved.allow_connections = false;
    if saved.save(Settings::path(Some(dir)).as_deref()).is_ok() {
        let _ = fs::remove_file(&file);
        let _ = fs::remove_file(dir.join("emergency-lock-events.json"));
    }
}

/// Held by every test that changes the process-wide flag.
#[cfg(test)]
static FLAG: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Dropping it stops connections again, as a fresh process starts, also when the test failed.
#[cfg(test)]
pub struct HeldFlag(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

#[cfg(test)]
impl Drop for HeldFlag {
    fn drop(&mut self) {
        set_stopped(true);
    }
}

#[cfg(test)]
pub fn hold_flag_for_test(on: bool) -> HeldFlag {
    let flag = HeldFlag(FLAG.lock().unwrap_or_else(|e| e.into_inner()));
    set_stopped(on);
    flag
}

/// Runs `test` with connections allowed, then stops them again, as a fresh process starts.
#[cfg(test)]
pub async fn started_for_test<T>(test: impl std::future::Future<Output = T>) -> T {
    let _flag = hold_flag_for_test(false);
    test.await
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

/// Whether nobody was told yet that closing the window keeps the app running. True once ever for this user.
pub fn first_close(dir: Option<&Path>) -> bool {
    dir.is_some_and(|dir| fs::OpenOptions::new().write(true).create_new(true).open(dir.join("closed-once")).is_ok())
}

/// Saved as settings.json. Each field has a default, so settings from older versions still read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Started: people the dashboard lets in can start a stream. Kept after a restart.
    #[serde(alias = "autoEngine")]
    pub allow_connections: bool,
    /// Works in any app, like Stop. Earlier versions had it for Block all connections.
    #[serde(alias = "lockShortcut")]
    pub stop_shortcut: Option<String>,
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
    /// Let the dashboard end or pause a session here after its time without input or with the viewer's tab hidden.
    pub auto_disconnect: bool,
    /// Let the dashboard lower the picture quality while the viewer's tab is hidden.
    pub lower_hidden: bool,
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
            stop_shortcut: None,
            keep_awake: false,
            notify_viewers: true,
            share_health: true,
            wake_others: true,
            allow: Permissions::ALL,
            ask_before_connect: false,
            auto_disconnect: true,
            lower_hidden: true,
            check_updates: true,
            appearance: Appearance::System,
        }
    }
}

impl Settings {
    /// What an unreadable settings file means: nothing starts by itself and a viewer may only watch.
    pub const RESTRICTED: Self = Self {
        allow_connections: false,
        stop_shortcut: None,
        keep_awake: false,
        notify_viewers: true,
        share_health: false,
        wake_others: false,
        allow: Permissions { input: false, elevated: false, displays: false, clipboard: false, files: false, audio: false },
        ask_before_connect: true,
        auto_disconnect: true,
        lower_hidden: true,
        check_updates: true,
        appearance: Appearance::System,
    };

    pub fn path(dir: Option<&Path>) -> Option<PathBuf> {
        dir.map(|d| d.join("settings.json"))
    }

    /// Whether `next` gives nobody more than these settings do, hides nothing, still looks for updates and leaves the
    /// shortcut alone. Such a change may be made while someone is connected; any other one could be theirs.
    pub fn narrows_to(&self, next: &Self) -> bool {
        self.allow.intersect(next.allow) == next.allow
            && next.ask_before_connect >= self.ask_before_connect
            && next.auto_disconnect >= self.auto_disconnect
            && next.notify_viewers >= self.notify_viewers
            && next.share_health <= self.share_health
            && next.wake_others <= self.wake_others
            && next.stop_shortcut == self.stop_shortcut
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

    #[test]
    fn closing_the_window_is_explained_once() {
        let dir = tempfile::tempdir().unwrap();
        assert!(first_close(Some(dir.path())));
        assert!(!first_close(Some(dir.path())), "also not after a restart");
        assert!(!first_close(None) && !first_close(Some(&dir.path().join("gone"))), "never again and again when it can't be kept");
    }

    /// "Block all connections" of an earlier version stays in force as Stop, and its file goes once that is saved.
    #[test]
    fn an_earlier_block_carries_over_as_stop() {
        let dir = tempfile::tempdir().unwrap();
        let path = Settings::path(Some(dir.path()));
        let file = dir.path().join("emergency-lock");
        let mut saved = Settings::default();
        carry_over_block(Some(dir.path()), &mut saved);
        assert!(saved.allow_connections && !path.as_ref().unwrap().exists(), "nothing was blocked");
        fs::write(&file, b"\xff not json").unwrap();
        carry_over_block(Some(dir.path()), &mut saved);
        assert!(!saved.allow_connections && !file.exists());
        assert!(!Settings::load(path.as_deref()).0.allow_connections, "kept after a restart");
        // Not saved: stopped now, and the file is still there for the next start.
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("settings.json")).unwrap();
        fs::write(dir.path().join("emergency-lock"), "{}").unwrap();
        let mut saved = Settings::default();
        carry_over_block(Some(dir.path()), &mut saved);
        assert!(!saved.allow_connections && dir.path().join("emergency-lock").exists());
    }

    #[test]
    fn settings_default_read_back_and_fail_restricted() {
        let dir = tempfile::tempdir().unwrap();
        let path = Settings::path(Some(dir.path()));
        assert_eq!(Settings::load(path.as_deref()), (Settings::default(), None));
        assert!(Settings::default().wake_others && Settings::default().allow_connections);
        let mine = Settings { allow_connections: false, wake_others: false, stop_shortcut: Some("Ctrl+Alt+Shift+L".into()), share_health: false, allow: Permissions { audio: false, ..Permissions::ALL }, ..Settings::default() };
        mine.save(path.as_deref()).unwrap();
        assert_eq!(Settings::load(path.as_deref()).0, mine);
        fs::write(path.as_ref().unwrap(), r#"{"autoEngine":false,"keepInTray":false}"#).unwrap();
        let older = Settings::load(path.as_deref()).0;
        assert!(!older.allow_connections && older.notify_viewers && older.auto_disconnect && older.lower_hidden && older.allow == Permissions::ALL, "missing fields take defaults");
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
        let others: [fn(&mut Settings); 4] = [|s| s.auto_disconnect = false, |s| s.notify_viewers = false, |s| s.stop_shortcut = Some("Ctrl+Alt+L".into()), |s| s.check_updates = false];
        assert!(off(|s| s.auto_disconnect = false).narrows_to(&now), "ending inactive sessions again gives nobody more");
        for change in [true, false] { assert!(now.narrows_to(&Settings { lower_hidden: change, ..now.clone() }), "only the picture"); }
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
