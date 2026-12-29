#![allow(dead_code)]
//! A host with fixed answers, one scenario per set of flags. Switches a test uses are kept, as the real host does.

use remote_host_view::{Host, HostView, Msg, Op, Spawn};
use remote_ui::kumo::theme::Mode;
use remote_ui::kumo_native::ui::Ui;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

const REPORT: &str = "# Remote Connect report

What I was trying to do:

## Problem

This computer couldn't share its screen: The display was turned off or removed.

## Checks

- Failed: Find the dashboard. <address> can't be found.
- Passed: Streaming engine. Installed.

## Versions

- Remote Connect 0.4.2 (stable)
- Engine 0123456789ab
- Windows 11 Home 10.0.26200

## Last 3 log lines

- 18:20:04 stream started
- 18:24:11 stream ended: The display was turned off or removed.
- 18:24:12 dashboard connected";

pub struct Fixture {
    flags: Vec<String>,
    pub calls: Mutex<Vec<(String, Value)>>,
    /// What the window changed, laid over the status.
    pub changed: Mutex<Value>,
    /// The next change fails with this.
    pub refuse: Mutex<Option<String>>,
}

impl Fixture {
    pub fn new(scenario: &str) -> Self {
        Fixture { flags: scenario.split('+').map(String::from).collect(), calls: Mutex::new(vec![]), changed: Mutex::new(json!({})), refuse: Mutex::new(None) }
    }
    fn has(&self, f: &str) -> bool {
        self.flags.iter().any(|x| x == f)
    }
    pub fn status(&self) -> Value {
        let has = |f| self.has(f);
        let level = if has("admin") { "administrative" } else if has("view") { "view" } else { "control" };
        let mut status = json!({
            "device": { "name": "LIVING-ROOM-PC", "type": "desktop", "synced": true },
            "systemName": "LIVING-ROOM-PC",
            "running": has("running"),
            "setupComplete": !has("setup"),
            "connected": !has("offline"),
            "paired": !has("unpaired"),
            "availabilitySeconds": if has("running") && !has("offline") && !has("unpaired") && !has("closed") { json!(273_840) } else { Value::Null },
            "streaming": has("streaming"),
            "viewer": if has("streaming") { json!("Ada Lovelace") } else { Value::Null },
            "participants": if has("one") { json!([{ "id": "p1", "name": "Ada Lovelace", "seat": "control", "access": if has("admin") { "administrative" } else { "control" } }]) } else if has("many") {
                json!([{ "id": "p1", "name": "Grace Hopper", "seat": "view", "access": "view" },
                    { "id": "p2", "name": "Margarethe Featherstonehaugh of the night support team in Reykjavik", "seat": "view", "access": "view" },
                    { "id": "p3", "name": "Ada Lovelace", "seat": "control", "access": if has("admin") { "administrative" } else { "control" } }, { "id": "p4", "name": "wolfeschlegelsteinhausenbergerdorff.featherstonehaugh@example.com", "seat": "view", "access": "view" }])
            } else if has("participants") { json!([{ "id": "p1", "name": "Ada Lovelace", "seat": "control", "access": if has("admin") { "administrative" } else { "control" } }, { "id": "p2", "name": "Grace Hopper", "seat": "view", "access": "view" }]) } else { json!([]) },
            "startup": !has("setup"),
            "held": has("held"),
            "occupied": has("streaming") || has("consent"),
            "prompt": if has("consent") { json!({ "id": "c1", "viewer": "Ada Lovelace", "access": "control", "clipboard": true, "elevated": true, "expiresAt": self.unix_time() + 28.0 }) } else { Value::Null },
            "settings": {
                "stopShortcut": if has("bare") { Value::Null } else { json!("Ctrl+Alt+Shift+L") }, "allowConnections": !has("closed"), "keepAwake": false, "notifyViewers": true, "askBeforeConnect": false, "autoDisconnect": true, "lowerHidden": true, "shareHealth": true,
                "wakeOthers": true, "allow": { "input": !has("narrowed"), "elevated": true, "displays": true, "clipboard": true, "files": true, "audio": true }, "checkUpdates": !has("manual-updates")
            },
            "settingsProblem": null,
            "buildChannel": "stable",
            "powerSettings": { "editable": true, "allowed": ["restart"], "supported": ["restart", "sleep", "shutdown"] },
            "transfer": { "clipboardIn": true, "clipboardOut": true, "filesIn": false, "filesOut": true },
            "terminal": { "editable": true, "allowed": false, "supported": true, "elevated": false, "active": if has("terminal") { json!({ "owner": "Ada Lovelace", "since": 0 }) } else { Value::Null } },
            "wake": { "adapters": if has("nowake") { json!([]) } else { json!([{ "mac": "3C:7C:3F:1A:2B:4D", "media": "wired", "ipv4": "192.168.1.20", "prefix": 24, "magic": "enabled", "armed": true }]) }, "fastStartup": true },
            "engineProblem": if has("engine") { json!("The display was turned off or removed.") } else { Value::Null },
            "problem": if has("problem") { json!("Remote Server isn't running on this computer.") } else { Value::Null },
            "dashboard": if has("unpaired") { Value::Null } else if has("offline") && has("problem") {
                json!("https://localhost:5173")
            } else { json!("https://remote.example.com") },
            "dashboardFixed": false,
            "level": level,
            "levelSaved": if has("raised") { "administrative" } else { level },
            "levelUnlocked": has("unlocked"),
            "permissionPrompts": false,
            "permissionPromptsAvailable": true,
            "levelOffer": if has("offer") { json!("administrative") } else { Value::Null },
            "retrying": has("retrying"),
            "pendingLink": false,
            "askFirst": has("ask"),
            "temporary": has("temporary"),
            "levelNotice": if has("notice") { json!(["the remote terminal", "administrator windows"]) } else { json!([]) },
        });
        for (key, value) in self.changed.lock().unwrap().as_object().unwrap() {
            status[key] = value.clone();
        }
        status
    }
}

impl Host for Fixture {
    fn invoke(&self, cmd: &str, args: Value) -> Result<Value, String> {
        self.calls.lock().unwrap().push((cmd.to_string(), args.clone()));
        let change = match cmd {
            "save_settings" => Some(("settings", args["settings"].clone())),
            "set_transfer_policy" => Some(("transfer", args["policy"].clone())),
            "set_permission_prompts" => Some(("permissionPrompts", args["enabled"].clone())),
            "set_lock_screen" => Some(("lockScreen", args["enabled"].clone())),
            "set_connections" => {
                let mut settings = self.status()["settings"].clone();
                settings["allowConnections"] = args["enabled"].clone();
                if args["enabled"] == true {
                    self.changed.lock().unwrap()["held"] = json!(false);
                }
                Some(("settings", settings))
            }
            "set_startup" => Some(("startup", args["enabled"].clone())),
            "finish_setup" => Some(("setupComplete", json!(true))),
            _ => None,
        };
        if let Some((key, value)) = change {
            if let Some(e) = self.refuse.lock().unwrap().take() {
                return Err(e);
            }
            self.changed.lock().unwrap()[key] = value;
        }
        Ok(match cmd {
            "status" | "finish_setup" | "edit_device" | "save_settings" | "set_startup" | "set_permission_prompts" | "set_lock_screen" | "set_transfer_policy" | "set_connections" | "set_power_permission" | "set_terminal_permission" => self.status(),
            "report" => json!(REPORT),
            "check_update" => json!({
                "current": "0.4.2", "buildChannel": "stable", "installable": true, "check": 1,
                "releases": if self.has("update") { json!([{ "version": "0.5.0", "name": "Remote 0.5.0", "url": "https://example.com", "publishedAt": "2026-12-10T10:00:00Z",
                    "notes": "## Changes\n\n- Faster pairing\n- Clearer `consent` prompts\n\nFixes a crash when the display changes." }]) } else { json!([]) },
            }),
            "virtual_display_status" | "set_virtual_display_dashboard" => json!({ "dashboard": true, "supported": true }),
            "vdd_status" => json!("installed"),
            "take_pair_link" => Value::Null,
            "check_pairing_code" if self.has("here") => json!({ "source": "https://remote.example.com", "origin": "http://127.0.0.1:5173", "host": "localhost:5173", "confirmation": "x", "pinned": false }),
            "check_pairing_code" => json!({ "origin": "https://remote.example.com", "host": "remote.example.com", "confirmation": "x", "pinned": false }),
            "run_checks" if self.has("offline") && self.has("problem") => json!([
                { "id": "dashboard-tcp", "area": "Dashboard", "title": "Connect to the dashboard", "status": "fail",
                    "detail": self.status()["problem"], "log": ["Look up <address>: 1 address, 2 ms", "Connect to <address>, port 5173: no answer in 600 ms", "Result: The server's computer didn't answer"], "fix": { "id": "reconnect", "label": "Reconnect" } },
                { "id": "credential", "area": "Pairing", "title": "Paired", "status": "pass", "detail": "This computer has its credential for the dashboard." },
            ]),
            "run_checks" if self.has("raised") => json!([
                { "id": "level", "area": "Access", "title": "What people may do here", "status": "warn", "detail": "Control now. Restart Remote Connect to apply the level an administrator chose.",
                    "fix": { "id": "restart", "label": "Restart now", "needsConfirmation": true, "needsAdmin": false } },
            ]),
            "run_checks" => json!([
                { "id": "dashboard", "area": "link", "title": "Dashboard reachable", "status": "pass", "detail": "https://remote.example.com answered in 42 ms",
                    "log": ["Ask Windows about the network: internet access", "Look up <address>: 1 address, 2 ms", "Connect to <address>, port 443: open, 12 ms", "GET /api/auth/session from <address>: HTTP 200, 42 ms", "Result: <address> answered in 42 ms"] },
                { "id": "credential", "area": "link", "title": "Device credential", "status": "pass", "detail": "Saved in Windows Credential Manager" },
                { "id": "engine", "area": "host", "title": "Streaming engine", "status": "warn", "detail": "The engine is older than this app",
                    "log": ["Look for remote-engine.exe: found", "$ remote-engine.exe probe", "  Run once when Remote Connect started, not in this test. It found a video encoder", "Result: The engine is older than this app"], "fix": { "id": "update-engine", "label": "Update", "needsConfirmation": false, "needsAdmin": false } },
                { "id": "vdd", "area": "host", "title": "Virtual display driver", "status": "fail", "detail": "Windows stopped the driver", "fix": { "id": "restart-vdd", "label": "Restart", "needsConfirmation": false, "needsAdmin": true } },
                { "id": "firewall", "area": "host", "title": "Firewall", "status": "skip", "detail": "Not needed: this computer connects out", "log": ["Nothing was run", "Result: Not needed: this computer connects out"] }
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
        if h.host.has("settings") {
            h.send(Msg::OpenSettings);
        }
        h
    }
    /// Deliver an answer to something the window asked just now.
    pub fn reply(&mut self, op: Op, r: Result<Value, String>) {
        let shown = self.ui.app.shown();
        self.ui.send(Msg::Reply(shown, op, r));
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
    /// The same at another window size.
    pub fn png_at(&mut self, w: u32, h: u32) -> Vec<u8> {
        self.ui.resize((w as f32, h as f32), 1.0);
        let mut pm = remote_ui::kumo_native::tiny_skia::Pixmap::new(w, h).unwrap();
        self.ui.render(&mut pm);
        pm.encode_png().unwrap()
    }
}
