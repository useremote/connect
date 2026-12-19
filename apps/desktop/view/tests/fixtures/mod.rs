//! A host with fixed answers, one scenario per set of flags, the same as the reference harness for the web window.

use remote_host_view::{Host, HostView, Msg, Spawn};
use remote_ui::kumo::theme::Mode;
use remote_ui::kumo_native::ui::Ui;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub struct Fixture {
    flags: Vec<String>,
    pub calls: Mutex<Vec<(String, Value)>>,
}

impl Fixture {
    pub fn new(scenario: &str) -> Self {
        Fixture { flags: scenario.split('+').map(String::from).collect(), calls: Mutex::new(vec![]) }
    }
    fn has(&self, f: &str) -> bool {
        self.flags.iter().any(|x| x == f)
    }
    pub fn status(&self) -> Value {
        let has = |f| self.has(f);
        json!({
            "device": { "name": "LIVING-ROOM-PC", "type": "desktop", "synced": true },
            "systemName": "LIVING-ROOM-PC",
            "running": has("running"),
            "setupComplete": !has("setup"),
            "connected": !has("offline"),
            "paired": !has("unpaired"),
            "streaming": has("streaming"),
            "viewer": if has("streaming") { json!("Ada Lovelace") } else { Value::Null },
            "participants": if has("participants") { json!([{ "id": "p1", "name": "Ada Lovelace", "seat": "control" }, { "id": "p2", "name": "Grace Hopper", "seat": "view" }]) } else { json!([]) },
            "startup": true,
            "startupMinimized": true,
            "locked": has("locked"),
            "held": has("locked"),
            "settings": {
                "lockShortcut": "Ctrl+Alt+Shift+L", "autoEngine": false, "keepInTray": true, "notifyViewers": true, "askBeforeConnect": false, "shareHealth": true,
                "wakeOthers": true, "allow": { "input": true, "elevated": true, "displays": true, "clipboard": true, "files": true, "audio": true }, "updateChannel": "stable"
            },
            "settingsProblem": null,
            "buildChannel": "stable",
            "powerSettings": { "editable": true, "allowed": ["restart"], "supported": ["restart", "sleep", "shutdown"] },
            "terminal": { "editable": true, "allowed": false, "supported": true, "elevated": false, "active": if has("terminal") { json!({ "owner": "Ada Lovelace", "since": 0 }) } else { Value::Null } },
            "wake": { "adapters": [{ "mac": "3C:7C:3F:1A:2B:4D", "media": "wired", "ipv4": "192.168.1.20", "prefix": 24, "magic": "enabled", "armed": true }], "fastStartup": true },
            "engineVersion": "af3791dc4e2b9a7c1d0e",
            "problem": if has("problem") { json!("Can't reach the dashboard. Remote Host keeps trying every few seconds.") } else { Value::Null },
            "dashboard": if has("unpaired") { Value::Null } else { json!("https://remote.example.com") },
            "dashboardFixed": false,
            "level": "control",
            "levelSaved": "control",
            "levelUnlocked": has("unlocked"),
            "levelOffer": if has("offer") { json!("administrative") } else { Value::Null },
            "pendingLink": false,
            "askFirst": has("ask"),
            "temporary": has("temporary"),
            "levelNotice": if has("notice") { json!(["the remote terminal", "administrator windows"]) } else { json!([]) },
        })
    }
}

impl Host for Fixture {
    fn invoke(&self, cmd: &str, args: Value) -> Result<Value, String> {
        self.calls.lock().unwrap().push((cmd.to_string(), args));
        Ok(match cmd {
            "status" | "finish_setup" | "edit_device" | "save_settings" | "set_startup" => self.status(),
            "consent_status" => {
                if self.has("consent") {
                    json!({ "id": "c1", "viewer": "Ada Lovelace", "access": "control", "clipboard": true, "elevated": true, "expiresAt": self.unix_time() + 28.0 })
                } else {
                    Value::Null
                }
            }
            "check_update" => json!({
                "current": "0.4.2", "buildChannel": "stable", "installable": true, "check": 1,
                "releases": if self.has("update") { json!([{ "version": "0.5.0", "name": "Remote 0.5.0", "url": "https://example.com", "publishedAt": "2026-12-10T10:00:00Z",
                    "notes": "## Changes\n\n- Faster pairing\n- Clearer `consent` prompts\n\nFixes a crash when the display changes." }]) } else { json!([]) },
            }),
            "transfer_status" | "set_transfer_policy" => json!({ "policy": { "clipboardIn": true, "clipboardOut": true, "filesIn": false, "filesOut": true } }),
            "virtual_display_status" | "set_virtual_display_dashboard" => json!({ "dashboard": true, "supported": true }),
            "vdd_status" => json!("installed"),
            "take_settings_request" => json!(self.has("settings")),
            "take_pair_link" => Value::Null,
            "check_pairing_code" => json!({ "origin": "https://remote.example.com", "host": "remote.example.com", "confirmation": "x", "pinned": false }),
            "run_checks" => json!([
                { "id": "dashboard", "area": "link", "title": "Dashboard reachable", "status": "pass", "detail": "https://remote.example.com answered in 42 ms" },
                { "id": "credential", "area": "link", "title": "Device credential", "status": "pass", "detail": "Saved in Windows Credential Manager" },
                { "id": "engine", "area": "host", "title": "Streaming engine", "status": "warn", "detail": "The engine is older than this app", "fix": { "id": "update-engine", "label": "Update", "needsConfirmation": false, "needsAdmin": false } },
                { "id": "vdd", "area": "host", "title": "Virtual display driver", "status": "fail", "detail": "Windows stopped the driver", "fix": { "id": "restart-vdd", "label": "Restart", "needsConfirmation": false, "needsAdmin": true } },
                { "id": "firewall", "area": "host", "title": "Firewall", "status": "skip", "detail": "Not needed: Remote Host connects out" }
            ]),
            _ => Value::Null,
        })
    }
    fn version(&self) -> String {
        "0.4.2".into()
    }
    fn clock(&self) -> (u32, u32) {
        (18, 24)
    }
    fn unix_time(&self) -> f64 {
        1_800_000_000.0
    }
    fn min_busy(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
}

/// Runs jobs at once and keeps their messages for [`settle`].
pub struct Inline(pub Rc<RefCell<Vec<Msg>>>);

impl Spawn for Inline {
    fn spawn(&self, job: Box<dyn FnOnce() -> Msg + Send>) {
        self.0.borrow_mut().push(job());
    }
}

pub struct Harness {
    pub ui: Ui<HostView>,
    pub queue: Rc<RefCell<Vec<Msg>>>,
    pub host: Arc<Fixture>,
}

impl Harness {
    pub fn new(scenario: &str) -> Self {
        remote_ui::init();
        let host = Arc::new(Fixture::new(scenario));
        let queue = Rc::new(RefCell::new(vec![]));
        let view = HostView::new(host.clone(), Box::new(Inline(queue.clone())));
        let mut h = Harness { ui: Ui::new(view, Mode::Dark, (960.0, 680.0), 1.0), queue, host };
        h.ui.set_reduced_motion(true);
        h.send(Msg::Start);
        h
    }
    /// Deliver a message and every answer it leads to.
    pub fn send(&mut self, msg: Msg) {
        self.ui.send(msg);
        self.settle();
    }
    pub fn settle(&mut self) {
        for _ in 0..50 {
            let next: Vec<Msg> = std::mem::take(&mut *self.queue.borrow_mut());
            if next.is_empty() {
                break;
            }
            for m in next {
                self.ui.send(m);
            }
        }
    }
    pub fn png(&mut self) -> Vec<u8> {
        let mut pm = remote_ui::kumo_native::tiny_skia::Pixmap::new(960, 680).unwrap();
        self.ui.render(&mut pm);
        pm.encode_png().unwrap()
    }
}
