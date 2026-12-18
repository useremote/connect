//! Credentials and approvals for one attended session, scoped to this process.
use crate::{bridge, dashboard, level::Level, policy::Permissions, settings, Host};
use serde::Serialize;
use serde_json::{json, Value};
use std::{sync::Mutex, time::{Duration, SystemTime, UNIX_EPOCH}};
use tauri::{AppHandle, Manager, State};
use tokio::{sync::{oneshot, watch}, time::{timeout, Instant}};

pub const WAIT: Duration = Duration::from_secs(60);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    helper: String,
    access: &'static str,
    expires_at: u64,
}

#[derive(Clone, Serialize)]
pub struct Prompt {
    id: String,
    access: &'static str,
    elevated: bool,
}

#[derive(Clone, Default, Serialize)]
pub struct Status {
    offer: Option<Offer>,
    prompt: Option<Prompt>,
    active: bool,
    waiting: bool,
}

type Decision = (String, Option<Permissions>);
struct Approval {
    send: oneshot::Sender<Decision>,
    deadline: Instant,
    allowed: Permissions,
}

struct Current {
    status: Status,
    stop: watch::Sender<bool>,
    approval: Option<Approval>,
    deadline: Option<Instant>,
    restore_running: bool,
}

impl Current {
    fn stop_hosting(&mut self) {
        self.restore_running = false;
        self.stop.send_replace(true);
    }
}

static CURRENT: Mutex<Option<Current>> = Mutex::new(None);

pub fn busy() -> bool {
    CURRENT.lock().unwrap().is_some()
}

pub fn live() -> bool {
    !settings::locked() && CURRENT.lock().unwrap().as_ref().is_some_and(|s|
        !*s.stop.borrow() && s.deadline.is_some_and(|deadline| Instant::now() < deadline))
}

#[tauri::command]
pub fn support_status() -> Status {
    CURRENT.lock().unwrap().as_ref().map(|s| s.status.clone()).unwrap_or_default()
}

#[tauri::command]
pub fn support_end() {
    if let Some(current) = CURRENT.lock().unwrap().as_ref() {
        current.stop.send_replace(true);
    }
}

pub fn stop_hosting() {
    if let Some(current) = CURRENT.lock().unwrap().as_mut() {
        current.stop_hosting();
    }
}

pub fn stream_stopped(id: &str) {
    if let Some(current) = CURRENT.lock().unwrap().as_mut() {
        if current.status.prompt.as_ref().is_some_and(|prompt| prompt.id == id) {
            current.status.prompt = None;
            current.approval = None;
        }
        current.status.active = false;
        current.status.waiting = true;
    }
}

pub fn active() -> bool { support_status().active }

pub fn streaming() {
    if let Some(current) = CURRENT.lock().unwrap().as_mut() {
        current.status.active = true;
        current.status.waiting = false;
    }
}

fn prompt(id: &str, mode: Option<&str>, local: Permissions) -> (Prompt, Permissions) {
    let input = mode == Some("user") && local.input;
    let elevated = input && local.elevated && crate::level::current() == Level::Administrative;
    (Prompt { id: id.into(), access: if input { "user" } else { "view" }, elevated },
        Permissions { input, clipboard: input && local.clipboard, elevated, ..Permissions::NONE })
}

pub fn request(id: &str, mode: Option<&str>, local: Permissions) -> oneshot::Receiver<Decision> {
    let (send, recv) = oneshot::channel();
    if !live() { return recv; }
    let mut slot = CURRENT.lock().unwrap();
    let Some(current) = slot.as_mut() else { return recv };
    if current.approval.is_some() || current.status.active { return recv; }
    let (prompt, allowed) = prompt(id, mode, local);
    current.status.prompt = Some(prompt);
    current.approval = Some(Approval { send, deadline: Instant::now() + WAIT, allowed });
    drop(slot);
    if let Some(app) = crate::APP.get() { crate::tray::show_main(app); }
    recv
}

#[tauri::command]
pub fn support_answer(id: String, allow: bool, clipboard: bool, elevated: bool) -> Result<(), String> {
    let mut slot = CURRENT.lock().unwrap();
    let current = slot.as_mut().ok_or("This request ended.")?;
    if current.status.prompt.as_ref().is_none_or(|prompt| prompt.id != id) {
        return Err("This request ended.".into());
    }
    let approval = current.approval.take().ok_or("This request ended.")?;
    current.status.prompt = None;
    let granted = decide(approval.allowed, allow, clipboard, elevated,
        Instant::now() < approval.deadline && !*current.stop.borrow() && !settings::locked());
    approval.send.send((id, granted)).map_err(|_| "This request ended.".into())
}

fn decide(mut allowed: Permissions, allow: bool, clipboard: bool, elevated: bool, valid: bool) -> Option<Permissions> {
    allowed.clipboard &= clipboard;
    allowed.elevated &= elevated;
    (allow && valid).then_some(allowed)
}

pub fn confirmation(code: dashboard::PairingCode) -> Result<Value, String> {
    let origin = code.origin.clone().ok_or("Paste the whole support code, including the dashboard address.")?;
    Ok(json!({ "origin": origin, "confirmation": dashboard::hold_support(code)?, "support": true }))
}

#[tauri::command]
pub fn support_code(code: String) -> Result<Value, String> {
    confirmation(dashboard::parse_code(&code).map_err(|_| "Paste the whole code from Help someone, including the dashboard address.")?)
}

#[tauri::command]
pub async fn support_begin(app: AppHandle, host: State<'_, Host>, confirmation: String) -> Result<(), String> {
    let code = dashboard::confirmed_support(&confirmation).ok_or("This confirmation expired. Enter the support code again.")?;
    if settings::locked() || host.link().streaming {
        return Err("Unlock Remote Host and end any current viewing before starting support.".into());
    }
    bridge::engine_path()?;
    let origin = code.origin.ok_or("This code needs a dashboard address.")?;
    let saved = host.current();
    let (stop, mut cancelled) = watch::channel(false);
    {
        let mut slot = CURRENT.lock().unwrap();
        if slot.is_some() { return Err("End the current support session first.".into()); }
        *slot = Some(Current { status: Status { waiting: true, ..Status::default() }, stop, approval: None, deadline: None, restore_running: true });
    }
    let restore = saved.as_ref().is_some_and(|b| !b.held());
    let running = saved.as_ref().is_some_and(|b| b.state().running);
    if let Some(b) = &saved { b.hold(true); }
    let policy = host.policy().allow;
    let result = tokio::select! {
        biased;
        _ = cancelled.wait_for(|stop| *stop) => Ok(()),
        result = async {
            if let Some(b) = &saved {
                timeout(Duration::from_secs(12), async {
                    while b.state().connected {
                        tokio::time::sleep(Duration::from_millis(25)).await;
                    }
                }).await.map_err(|_| "The saved dashboard connection did not pause.")?;
            }
            run(&origin, code.code, code.pin, policy).await
        } => result,
    };
    // Dropping the link above stops the engine and closes the socket before the saved pairing resumes.
    let host = app.state::<Host>();
    let bridge = host.current();
    let mut slot = CURRENT.lock().unwrap();
    if let Some(b) = &saved {
        if restore && bridge.is_some_and(|active| std::sync::Arc::ptr_eq(&active, b))
            && !host.paused.load(std::sync::atomic::Ordering::SeqCst) && !settings::locked() {
            b.resume_after_support(running && slot.as_ref().is_some_and(|current| current.restore_running));
        }
    }
    *slot = None;
    result
}

async fn run(origin: &str, code: String, pin: Option<String>, local: Permissions) -> Result<(), String> {
    let (credential, pin, data) = bridge::redeem_code(origin, "Support session", "desktop", &code, pin.as_deref(), true)
        .await.map_err(|reason| reason.replace("the dashboard's Add device", "the dashboard's Help someone"))?;
    let helper = data["helper"].as_str().filter(|name| !name.is_empty() && name.len() <= 256)
        .ok_or("The dashboard did not identify the helper.")?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Check this computer's clock.")?.as_millis() as u64;
    let remaining = remaining_ms(&data).ok_or("The support invitation expired or the dashboard sent an invalid end time.")?;
    let expires_at = now + remaining;
    let mode = match data["access"].as_str() {
        Some("view") => "view",
        Some("user") => "user",
        _ => return Err("The dashboard sent an unknown access level.".into()),
    };
    let deadline = Instant::now() + Duration::from_millis(remaining);
    let (send, recv) = oneshot::channel();
    {
        let (prompt, allowed) = prompt("invitation", Some(mode), local);
        let mut slot = CURRENT.lock().unwrap();
        let current = slot.as_mut().ok_or("This request ended.")?;
        current.deadline = Some(deadline);
        current.status.offer = Some(Offer { helper: helper.into(), access: prompt.access, expires_at });
        current.status.prompt = Some(prompt);
        current.approval = Some(Approval { send, deadline: Instant::now() + WAIT, allowed });
    }
    let initial = timeout(WAIT, recv).await.ok().and_then(Result::ok).and_then(|(_, answer)| answer);
    let Some(initial) = initial else {
        bridge::decline_support(origin, &credential, pin.as_deref()).await;
        return Ok(());
    };
    let stopped = CURRENT.lock().unwrap().as_ref().ok_or("This request ended.")?.stop.subscribe();
    let allowed = Permissions { input: initial.input, elevated: initial.input && local.elevated,
        clipboard: initial.input && local.clipboard, ..Permissions::NONE };
    let _ = tokio::time::timeout_at(deadline, bridge::support_link(origin, &credential, pin.as_deref(), stopped, allowed)).await;
    Ok(())
}

fn remaining_ms(data: &Value) -> Option<u64> {
    let remaining = data["expiresAt"].as_u64()?.checked_sub(data["serverTime"].as_u64()?)?;
    (remaining > 0 && remaining <= 8 * 3_600_000).then_some(remaining)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopping_hosting_cancels_support_and_prevents_a_running_bridge_from_restarting() {
        let (stop, stopped) = watch::channel(false);
        let mut current = Current { status: Status::default(), stop, approval: None, deadline: None, restore_running: true };
        assert!(current.restore_running);
        current.stop_hosting();
        assert!(*stopped.borrow());
        assert!(!current.restore_running);
    }

    #[test]
    fn deadlines_use_the_servers_remaining_time_and_have_a_ceiling() {
        assert_eq!(remaining_ms(&json!({ "serverTime": 1_000, "expiresAt": 61_000 })), Some(60_000));
        assert_eq!(remaining_ms(&json!({ "serverTime": 1_000, "expiresAt": 1_000 })), None);
        assert_eq!(remaining_ms(&json!({ "serverTime": 1_000, "expiresAt": 900 })), None);
        assert_eq!(remaining_ms(&json!({ "serverTime": 1_000, "expiresAt": 40_000_000 })), None);
    }

    #[test]
    fn decisions_deny_by_default_and_never_raise_permissions() {
        let control = Permissions { input: true, clipboard: true, ..Permissions::NONE };
        assert_eq!(decide(control, true, true, true, false), None);
        assert_eq!(decide(control, false, true, true, true), None);
        let allowed = decide(control, true, false, true, true).unwrap();
        assert!(allowed.input);
        assert!(!allowed.elevated && !allowed.clipboard && !allowed.files && !allowed.displays);
    }
}
