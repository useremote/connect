//! "Ask me before each connection": the person at this computer allows or refuses each stream before it starts.
//!
//! The dashboard sends `consent-request` when this computer's health report says it asks first (bridge.rs), and the
//! window shows the prompt. This side enforces it: a stream starts only for the id the person allowed, within WAIT,
//! never under the emergency lock, and with no more than they chose (clipboard and elevated input are theirs to
//! leave off). A temporary pairing always asks (main.rs Host::policy); the dashboard can't turn it off.
use crate::{level::Level, policy::Permissions, settings};
use serde::Serialize;
use std::{sync::Mutex, time::Duration};
use tokio::{sync::oneshot, time::Instant};

/// How long the prompt waits. The dashboard waits a little longer, so the refusal comes from here.
pub const WAIT: Duration = Duration::from_secs(60);

/// What the window shows: who, how, and the choices it may offer.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    pub id: String,
    pub viewer: String,
    /// "view" or "control".
    pub access: &'static str,
    /// Offer Allow clipboard: the dashboard and this computer would allow it.
    pub clipboard: bool,
    /// Offer Allow administrator input: as above, and this computer's level is Administrative.
    pub elevated: bool,
    /// Seconds since the Unix epoch when the request is refused unanswered.
    pub expires_at: u64,
}

pub type Decision = Option<Permissions>;

struct Waiting {
    prompt: Prompt,
    allowed: Permissions,
    deadline: Instant,
    send: oneshot::Sender<Decision>,
}

static WAITING: Mutex<Option<Waiting>> = Mutex::new(None);

/// What the window shows now, if a request waits.
pub fn consent_status() -> Option<Prompt> {
    WAITING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|w| w.prompt.clone())
}

/// The most a request may get: the access it asks for, within this computer's limits and the dashboard's grant.
fn offer(id: &str, viewer: &str, data: &serde_json::Value, local: Permissions) -> (Prompt, Permissions) {
    let input = matches!(data["access"].as_str(), Some("user" | "full")) && local.input;
    let clipboard = input && local.clipboard && data["clipboard"] == true;
    let elevated = input && local.elevated && data["elevated"] == true && crate::level::current() == Level::Administrative;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let prompt = Prompt { id: id.into(), viewer: viewer.chars().filter(|c| !c.is_control()).take(80).collect(), access: if input { "control" } else { "view" },
        clipboard, elevated, expires_at: now + WAIT.as_secs() };
    (prompt, Permissions { input, clipboard, elevated, ..local })
}

/// Asks the person. The receiver gets their answer, or None when it ends unanswered, is replaced or the lock is on.
/// One request at a time: a second one while another waits is refused at once.
pub fn request(id: &str, data: &serde_json::Value, local: Permissions) -> oneshot::Receiver<Decision> {
    let (send, recv) = oneshot::channel();
    let viewer = data["viewer"].as_str().unwrap_or("Someone");
    crate::redact::remember(viewer, crate::redact::PERSON);
    let mut slot = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    if settings::locked() || slot.as_ref().is_some_and(|w| Instant::now() < w.deadline) {
        let _ = send.send(None);
        return recv;
    }
    let (prompt, allowed) = offer(id, viewer, data, local);
    *slot = Some(Waiting { prompt, allowed, deadline: Instant::now() + WAIT, send });
    drop(slot);
    crate::changed();
    crate::shell::show_main();
    recv
}

/// The request with this id ended before an answer: withdrawn by the dashboard, timed out or the link dropped.
pub fn withdraw(id: &str) {
    let mut slot = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_some_and(|w| w.prompt.id == id) {
        if let Some(w) = slot.take() { let _ = w.send.send(None); }
        crate::changed();
    }
}

/// The person's answer from the window. Only ever narrows what the request was offered.
pub fn consent_answer(id: String, allow: bool, clipboard: bool, elevated: bool) -> Result<(), String> {
    let waiting = {
        let mut slot = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_none_or(|w| w.prompt.id != id) { return Err("This request ended.".into()); }
        crate::changed();
        slot.take().unwrap()
    };
    let valid = Instant::now() < waiting.deadline && !settings::locked();
    waiting.send.send(decide(waiting.allowed, allow, clipboard, elevated, valid)).map_err(|_| "This request ended.".into())
}

fn decide(mut allowed: Permissions, allow: bool, clipboard: bool, elevated: bool, valid: bool) -> Decision {
    allowed.clipboard &= clipboard;
    allowed.elevated &= elevated;
    (allow && valid).then_some(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prompt_round_trips_into_the_window() {
        let prompt = Prompt {
            id: "request".into(), viewer: "Ada".into(), access: "control",
            clipboard: true, elevated: true, expires_at: 1_800_000_060,
        };
        let view: remote_host_view::Prompt = serde_json::from_value(serde_json::to_value(&prompt).unwrap()).unwrap();
        assert_eq!(view.id, prompt.id);
        assert_eq!(view.viewer, prompt.viewer);
        assert_eq!(view.access, prompt.access);
        assert_eq!(view.clipboard, prompt.clipboard);
        assert_eq!(view.elevated, prompt.elevated);
        assert_eq!(view.expires_at, prompt.expires_at as f64);
    }

    fn local() -> Permissions { Permissions::ALL }

    #[test]
    fn decisions_deny_by_default_and_never_raise_permissions() {
        let control = Permissions { input: true, clipboard: true, ..Permissions::NONE };
        assert_eq!(decide(control, true, true, true, false), None, "too late or locked");
        assert_eq!(decide(control, false, true, true, true), None, "refused");
        let allowed = decide(control, true, false, true, true).unwrap();
        assert!(allowed.input);
        assert!(!allowed.elevated && !allowed.clipboard && !allowed.files && !allowed.displays);
    }

    #[test]
    fn offers_only_what_both_sides_allow() {
        let (prompt, allowed) = offer("a", "Ada\u{7}", &json!({ "access": "view", "clipboard": true }), local());
        assert_eq!((prompt.access, prompt.clipboard, prompt.viewer.as_str()), ("view", false, "Ada"));
        assert!(!allowed.input && !allowed.clipboard);
        let (prompt, allowed) = offer("b", "Ada", &json!({ "access": "user", "clipboard": true, "elevated": true }),
            Permissions { clipboard: false, ..local() });
        assert_eq!((prompt.access, prompt.clipboard), ("control", false), "this computer's clipboard switch wins");
        assert!(allowed.input && !allowed.clipboard);
        // Elevated input needs the Administrative level as well as both grants.
        assert_eq!(prompt.elevated, crate::level::current() == Level::Administrative);
        let (prompt, _) = offer("c", "Ada", &json!({ "access": "user" }), Permissions { input: false, ..local() });
        assert_eq!(prompt.access, "view", "no input here means watching only");
    }

    #[tokio::test]
    async fn a_request_is_answered_once_and_only_while_it_waits() {
        let _flag = settings::LOCK_FLAG.lock().unwrap_or_else(|e| e.into_inner());
        settings::set_locked_for_test(false);
        let data = json!({ "access": "user", "viewer": "Ada", "clipboard": true });
        let answer = request("one", &data, local());
        assert_eq!(consent_status().map(|p| p.id), Some("one".into()));
        // A second request while one waits is refused at once, and doesn't replace it.
        assert_eq!(request("two", &data, local()).await.unwrap(), None);
        assert!(consent_answer("two".into(), true, true, true).is_err(), "not the one waiting");
        consent_answer("one".into(), true, false, false).unwrap();
        let granted = answer.await.unwrap().unwrap();
        assert!(granted.input && !granted.clipboard);
        assert!(consent_answer("one".into(), true, true, true).is_err(), "once");
        assert_eq!(consent_status(), None);
        // Withdrawn by the dashboard: refused, and the prompt goes.
        let withdrawn = request("three", &data, local());
        withdraw("three");
        assert_eq!(withdrawn.await.unwrap(), None);
        assert_eq!(consent_status(), None);
        // Under the emergency lock nothing is asked, and nothing is allowed.
        settings::set_locked_for_test(true);
        assert_eq!(request("four", &data, local()).await.unwrap(), None);
        assert_eq!(consent_status(), None);
    }
}
