//! The app's end of the remote-connect command (cli/). A command does what the window's buttons do, through the same
//! functions and by the same rules.
//!
//! - Taking access away (stop, disconnect, block) happens at once, as in the window.
//! - Letting people in again (start) is the Start button: refused while someone is connected, like every change that
//!   allows more. A program left behind by someone who had the terminal could still use it later, as it could change
//!   this app's settings itself (terminal.rs).
//! - What changes who controls this computer (pair, unpair, unblock) opens the window's own question. Only the answer
//!   there does it. The command waits and says how it ended.
//!
//! No command changes the access level or turns on the terminal, files or permission prompts. Any program this Windows
//! user runs can use the pipe, as it can use the window. The pairing code is never logged or sent back.
use std::{
    sync::{Mutex, atomic::{AtomicU64, Ordering}, mpsc},
    time::{Duration, Instant},
};

use remote_connect_cli::pipe::{Pipe, Server};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{Host, bridge, consent, level, rt, settings, shell, terminal, tray::Shown};

const CONFIRM: &str = "Confirm in Remote Connect.";
const BLOCKED: &str = "All connections are blocked. Run remote-connect unblock first.";
const NOT_PAIRED: &str = "This computer isn't paired. Get a code from Add device in your dashboard and run remote-connect pair <code>.";
/// How long the question stays open.
const ANSWER: Duration = Duration::from_secs(120);
/// How long an answer that was given may take to work, on top.
const WORK: Duration = Duration::from_secs(60);
/// How long start waits for the dashboard, which a copy that just opened hasn't reached yet.
const REACH: Duration = Duration::from_secs(20);

/// Starts answering commands. Without the pipe the app works as before, and the log says why.
pub fn listen(host: &'static Host) {
    std::thread::spawn(move || {
        // A command may still hold the last copy's name for a moment.
        for last in [false, false, true] {
            let mut random = [0u8; 16];
            let opened = aws_lc_rs::rand::fill(&mut random).map_err(|_| std::io::Error::other("no random name"))
                .and_then(|()| Server::open(&remote_connect_cli::instance(), random));
            match opened {
                Ok(server) => return server.run(move |pipe, request| answer(host, pipe, request).to_string()),
                Err(e) if last => crate::log::line(&format!("remote-connect can't be used: {e}")),
                Err(_) => std::thread::sleep(Duration::from_secs(1)),
            }
        }
    });
}

fn answer(host: &Host, pipe: &Pipe, request: &str) -> Value {
    let request: Value = serde_json::from_str(request).unwrap_or_default();
    let done = match request["command"].as_str().unwrap_or_default() {
        "status" => Ok(status(host)),
        "start" => start(host),
        "stop" => crate::set_connections(host, false).map(|_| said("Stopped. Nobody can connect until you run remote-connect start.")),
        "disconnect" => disconnect(host),
        "block" => crate::lock(host).map(|_| said("All connections are blocked until you run remote-connect unblock.")),
        "pair" => pair(host, pipe, request["code"].as_str().unwrap_or_default()),
        "unpair" => unpair(host, pipe),
        "unblock" => unblock(pipe),
        "update" => update(host),
        _ => Err("Remote Connect doesn't know this command. Install the newest version.".into()),
    };
    match done {
        Ok(mut answer) => {
            answer["ok"] = true.into();
            answer
        }
        Err(error) => json!({ "ok": false, "error": error }),
    }
}

fn said(text: impl Into<String>) -> Value {
    json!({ "text": text.into() })
}

/// The facts the notification area icon shows (tray.rs), which also say what Start does now.
pub fn shown(host: &Host, link: &bridge::LinkState) -> Shown {
    // One read, before the literal: a lock taken inside it would last to its end, and policy() takes it again.
    let policy = host.policy();
    Shown {
        locked: settings::locked(),
        allowed: policy.accept,
        held: host.paused.load(Ordering::SeqCst) || settings::locked(),
        paired: link.paired,
        connected: link.connected,
        running: link.running,
        streaming: link.streaming,
        viewer: link.viewer.clone(),
        watching: link.participants.iter().filter(|p| p.seat == "view").map(|p| p.name.clone()).collect(),
        terminal: terminal::active().map(|t| t.owner),
        ask_first: policy.ask_first,
        asking: consent::consent_status().is_some(),
    }
}

/// One word for scripts, in the order `Shown::line` says them.
fn state(s: &Shown) -> &'static str {
    if s.locked { "blocked" }
    else if s.asking { "asking" }
    else if s.terminal.is_some() { "terminal" }
    else if s.streaming { "connected" }
    else if s.held { "disconnected" }
    else if !s.paired { "unpaired" }
    else if !s.connected { "reconnecting" }
    else if s.running { "ready" }
    else { "stopped" }
}

fn status(host: &Host) -> Value {
    let link = host.link();
    let shown = shown(host, &link);
    let dashboard = host.connection.lock().unwrap().as_ref().map(crate::Connection::shown).filter(|_| link.paired);
    let allows = match level::current() {
        level::Level::View => "View only",
        level::Level::Control => "Control",
        level::Level::Administrative => "Administrative",
    };
    let problem = link.engine_problem.clone().or_else(|| link.problem.clone());
    let line = if shown.held && !shown.locked { "Disconnected from the dashboard".into() } else { shown.line() };
    let mut text = format!("Remote Connect {}\nStatus     {line}", crate::VERSION);
    for (name, value) in [("Dashboard", dashboard.as_deref()), ("Access", Some(allows)), ("Problem", problem.as_deref())] {
        if let Some(value) = value {
            text.push_str(&format!("\n{name:<11}{value}"));
        }
    }
    json!({
        "text": text, "running": true, "version": crate::VERSION, "state": state(&shown), "status": line,
        "allowed": shown.allowed, "blocked": shown.locked, "paired": shown.paired, "connected": shown.connected,
        "dashboard": dashboard, "access": allows, "problem": problem,
    })
}

/// Why start can't go on whatever the link does. None when it can.
fn refuses(shown: &Shown, occupied: bool) -> Option<String> {
    if shown.locked {
        Some(BLOCKED.into())
    } else if !shown.paired {
        Some(NOT_PAIRED.into())
    } else {
        // Already started is no change, whoever is connected.
        (shown.held || !shown.allowed).then(|| crate::check_local_edit(false, occupied).err()).flatten()
    }
}

/// The Start button, also after Disconnect, where the window has Reconnect in its place.
fn start(host: &Host) -> Result<Value, String> {
    let now = || shown(host, &host.link());
    let first = now();
    if let Some(why) = refuses(&first, host.occupied()) {
        return Err(why);
    }
    if first.held {
        crate::reconnect(host)?;
    }
    let until = Instant::now() + REACH;
    while !now().connected {
        if Instant::now() >= until {
            return Err(host.link().problem.unwrap_or_else(|| "This computer can't reach the dashboard.".into()));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    // The wait was long enough for someone to connect or press something here.
    if let Some(why) = refuses(&now(), host.occupied()) {
        return Err(why);
    }
    if !now().allowed {
        crate::set_connections(host, true)?;
    }
    match host.link().engine_problem {
        Some(problem) => Err(format!("Started, but this computer can't share its screen. {problem}")),
        None => Ok(said("Started. People with access to this computer can connect.")),
    }
}

fn disconnect(host: &Host) -> Result<Value, String> {
    if !host.link().paired {
        return Err(NOT_PAIRED.into());
    }
    crate::disconnect(host);
    Ok(said("Disconnected from the dashboard. Run remote-connect start to connect again."))
}

fn pair(host: &Host, pipe: &Pipe, code: &str) -> Result<Value, String> {
    let named = crate::pairing_code::parse(code)?;
    let here = crate::dashboard::on_this_pc(named.clone());
    if settings::locked() {
        return Err(BLOCKED.into());
    }
    host.require_nobody()?;
    if host.link().paired {
        return Err("This computer is already paired. Run remote-connect unpair first.".into());
    }
    if host.paused.load(Ordering::SeqCst) {
        return Err("This computer is disconnected. Choose Reconnect in Remote Connect first.".into());
    }
    // The window asks as it does for a link from the dashboard (deeplink.rs).
    ask(pipe, "pair", || crate::receive_link(format!("remote-host://pair?k={}", code.trim())))?;
    let paired = host.connection.lock().unwrap().as_ref().map(|c| c.origin.clone());
    // The window looks for a server on this computer itself, so it may have settled on either address.
    let Some(wanted) = [here, named].into_iter().find(|c| paired.as_deref() == Some(c.origin.as_str())) else {
        return Err("Paired, but with another dashboard than this code names, as chosen in the window.".into());
    };
    Ok(json!({ "text": format!("Paired with {}.", wanted.host()), "dashboard": wanted.origin }))
}

fn unpair(host: &Host, pipe: &Pipe) -> Result<Value, String> {
    if !host.link().paired {
        return Err("This computer isn't paired.".into());
    }
    ask(pipe, "unpair", || {})?;
    Ok(said("Unpaired."))
}

fn unblock(pipe: &Pipe) -> Result<Value, String> {
    if !settings::locked() {
        return Err("Connections aren't blocked.".into());
    }
    ask(pipe, "unblock", || {})?;
    Ok(said("Connections are allowed again."))
}

/// Tells what the window would offer, without replacing its check. Installing stays there, where it asks first.
fn update(host: &Host) -> Result<Value, String> {
    let check = rt::block_on(crate::look_for_update(host, None))?;
    found(&check.current, check.releases.first().map(|r| r.version.as_str()), check.blocked)
}

fn found(current: &str, newest: Option<&str>, blocked: Option<String>) -> Result<Value, String> {
    let text = match (newest, blocked) {
        (Some(version), _) => format!("Remote Connect {version} is available. You have {current}. Open Remote Connect to install it."),
        (None, Some(why)) => return Err(why),
        (None, None) => format!("Remote Connect {current} is up to date."),
    };
    Ok(json!({ "text": text, "current": current, "available": newest }))
}

// ---------- questions in the window ----------

/// The question a command waits on, as the window reads it in the status.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Ask {
    id: u64,
    what: &'static str,
}

struct Waiting {
    ask: Ask,
    /// The person confirmed, and it is being done.
    working: bool,
    send: mpsc::Sender<Result<(), String>>,
}

static WAITING: Mutex<Option<Waiting>> = Mutex::new(None);

fn waiting() -> std::sync::MutexGuard<'static, Option<Waiting>> {
    WAITING.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the window should ask now.
pub fn asked() -> Option<Ask> {
    waiting().as_ref().map(|w| w.ask.clone())
}

/// Shows the question for `what` in the window and waits for its end. A command that was stopped takes it back.
fn ask(pipe: &Pipe, what: &'static str, prepare: impl FnOnce()) -> Result<(), String> {
    let (id, answers) = open(what)?;
    prepare();
    crate::changed();
    shell::show_main();
    let result = if pipe.write(&json!({ "waiting": CONFIRM }).to_string()).is_ok() { wait(pipe, id, &answers) } else { Err("The command ended.".into()) };
    close(id);
    crate::changed();
    result
}

fn open(what: &'static str) -> Result<(u64, mpsc::Receiver<Result<(), String>>), String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut slot = waiting();
    if slot.is_some() {
        return Err("Another command already waits for an answer in Remote Connect.".into());
    }
    let (send, answers) = mpsc::channel();
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    *slot = Some(Waiting { ask: Ask { id, what }, working: false, send });
    Ok((id, answers))
}

fn close(id: u64) {
    let mut slot = waiting();
    if slot.as_ref().is_some_and(|w| w.ask.id == id) {
        *slot = None;
    }
}

fn wait(pipe: &Pipe, id: u64, answers: &mpsc::Receiver<Result<(), String>>) -> Result<(), String> {
    let asked = Instant::now();
    loop {
        if let Ok(answer) = answers.recv_timeout(Duration::from_millis(250)) {
            return answer;
        }
        let working = waiting().as_ref().is_some_and(|w| w.ask.id == id && w.working);
        if !working && !pipe.alive() {
            return Err("The command ended.".into());
        }
        if asked.elapsed() >= if working { ANSWER + WORK } else { ANSWER } {
            return Err("Nobody confirmed it in Remote Connect, so nothing changed.".into());
        }
    }
}

/// The question a window command answers. Diagnostics has its own buttons for the last two.
fn answers(cmd: &str, args: &Value) -> Option<&'static str> {
    match (cmd, args["id"].as_str()) {
        ("pair_with_code" | "take_pair_link", _) => Some("pair"),
        ("unpair", _) | ("apply_fix", Some("clear-pairing")) => Some("unpair"),
        ("unlock", _) | ("apply_fix", Some("unlock")) => Some("unblock"),
        _ => None,
    }
}

/// Runs a command from the window, and tells the terminal command that waits for it how it ended.
pub fn from_window(host: &'static Host, cmd: &str, args: Value) -> Result<Value, String> {
    if cmd == "decline_ask" {
        settle(None, args["id"].as_u64(), Err("Cancelled in Remote Connect, so nothing changed.".into()));
        return Ok(Value::Null);
    }
    let what = answers(cmd, &args);
    // Reading the link only opens the question. Its errors end it.
    let opens = cmd == "take_pair_link";
    if let (Some(what), false) = (what, opens) && let Some(w) = waiting().as_mut().filter(|w| w.ask.what == what) {
        w.working = true;
    }
    let result = crate::dispatch(host, cmd, args);
    if what.is_some() && !(opens && result.is_ok()) {
        settle(what, None, result.as_ref().map(|_| ()).map_err(Clone::clone));
    }
    result
}

/// Ends the waiting question if it is this one.
fn settle(what: Option<&str>, id: Option<u64>, result: Result<(), String>) {
    if let Some(w) = waiting().as_ref().filter(|w| what.is_some_and(|what| w.ask.what == what) || id == Some(w.ask.id)) {
        let _ = w.send.send(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pairing_code::tests::PINNED;

    /// The tests share the one question the app may have open.
    static ONE: Mutex<()> = Mutex::new(());

    /// A host that lives as long as the tests, in a folder of its own, never paired.
    fn host() -> &'static Host {
        let dir = tempfile::tempdir().unwrap().keep();
        Box::leak(Box::new(Host::load(Some(dir.join("device.json")))))
    }

    /// Both ends of a real pipe, answered as the app answers it.
    fn pipe(host: &'static Host) -> impl Fn(&str) -> Vec<Value> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut random = [0u8; 16];
        aws_lc_rs::rand::fill(&mut random).unwrap();
        let instance = format!("Local\\remote-connect-app-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
        Server::open(&instance, random).unwrap().run(move |pipe, request| answer(host, pipe, request).to_string());
        move |request| {
            let limit = Duration::from_secs(20);
            let pipe = remote_connect_cli::pipe::connect(&instance, &std::env::current_exe().unwrap(), limit).unwrap();
            pipe.write(request).unwrap();
            let mut all = vec![];
            loop {
                all.push(serde_json::from_str::<Value>(&pipe.read(remote_connect_cli::pipe::MAX_ANSWER, limit).unwrap()).unwrap());
                if !all.last().unwrap()["ok"].is_null() { return all; }
            }
        }
    }

    fn until(what: &'static str) -> Ask {
        for _ in 0..200 {
            if let Some(ask) = asked().filter(|a| a.what == what) { return ask; }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("{what} was never asked");
    }

    #[test]
    fn an_unpaired_computer_says_what_to_do() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let _flag = settings::hold_flag_for_test(false);
        let send = pipe(host());
        let status = send(r#"{"command":"status"}"#).remove(0);
        assert_eq!((&status["ok"], &status["state"], &status["paired"]), (&json!(true), &json!("unpaired"), &json!(false)));
        assert!(status["text"].as_str().unwrap().contains("Not paired"), "{status}");
        for (request, says) in [
            (r#"{"command":"start"}"#, "remote-connect pair"),
            (r#"{"command":"unpair"}"#, "isn't paired"),
            (r#"{"command":"disconnect"}"#, "isn't paired"),
            (r#"{"command":"unblock"}"#, "aren't blocked"),
            (r#"{"command":"set_level","level":"administrative"}"#, "doesn't know"),
            ("nonsense", "doesn't know"),
        ] {
            let answer = send(request).remove(0);
            assert!(answer["ok"] == false && answer["error"].as_str().unwrap().contains(says), "{request} gave {answer}");
        }
        // A bad code is refused before the window opens, and nothing says it back.
        let answer = send(r#"{"command":"pair","code":"RMT1-notacode"}"#);
        assert!(answer.len() == 1 && !answer[0].to_string().contains("notacode"), "{answer:?}");
        assert_eq!(asked(), None);
    }

    #[test]
    fn access_goes_down_at_once_and_up_only_from_the_window() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let _flag = settings::hold_flag_for_test(false);
        let host = host();
        let send = pipe(host);
        assert_eq!(send(r#"{"command":"stop"}"#)[0]["ok"], true);
        assert!(!host.settings.lock().unwrap().allow_connections);
        assert_eq!(send(r#"{"command":"block"}"#)[0]["ok"], true);
        assert!(settings::locked());
        assert_eq!(send(r#"{"command":"start"}"#)[0]["error"], BLOCKED);
        std::thread::scope(|s| {
            // Declined: still blocked. A second question meanwhile is refused.
            let first = s.spawn(|| send(r#"{"command":"unblock"}"#));
            let ask = until("unblock");
            assert_eq!(serde_json::to_value(crate::status(host)).unwrap()["ask"], json!({ "id": ask.id, "what": "unblock" }));
            assert!(send(r#"{"command":"unblock"}"#)[0]["error"].as_str().unwrap().contains("Another command"));
            from_window(host, "decline_ask", json!({ "id": ask.id + 1 })).unwrap();
            assert_eq!(asked(), Some(ask.clone()), "an answer to another question");
            from_window(host, "decline_ask", json!({ "id": ask.id })).unwrap();
            let said = first.join().unwrap();
            assert_eq!(said[0]["waiting"], CONFIRM);
            assert!(said[1]["error"].as_str().unwrap().contains("Cancelled"));
            assert!(settings::locked());
            // Confirmed.
            let second = s.spawn(|| send(r#"{"command":"unblock"}"#));
            until("unblock");
            from_window(host, "unlock", json!({})).unwrap();
            assert_eq!(second.join().unwrap()[1]["ok"], true);
            assert!(!settings::locked());
        });
        assert_eq!(asked(), None);
    }

    #[test]
    fn pairing_waits_for_the_window_and_reports_its_error() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let _flag = settings::hold_flag_for_test(false);
        let host = host();
        let send = pipe(host);
        std::thread::scope(|s| {
            let pairing = s.spawn(|| send(&json!({ "command": "pair", "code": PINNED }).to_string()));
            until("pair");
            // The window reads the link and asks. Nothing is sent to the dashboard by that.
            let mut link = Value::Null;
            for _ in 0..100 {
                link = from_window(host, "take_pair_link", json!({})).unwrap();
                if !link.is_null() { break; }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(link["origin"], "https://192.168.1.20:8443");
            assert!(asked().is_some(), "reading the link isn't an answer");
            let error = from_window(host, "pair_with_code", json!({ "confirmation": "wrong" })).unwrap_err();
            let said = pairing.join().unwrap();
            assert_eq!((said.len(), said[1]["error"].as_str()), (2, Some(error.as_str())));
            assert!(!format!("{said:?}").contains(PINNED));
        });
    }

    #[test]
    fn a_command_that_left_takes_its_question_back() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut random = [0u8; 16];
        aws_lc_rs::rand::fill(&mut random).unwrap();
        let instance = format!("Local\\remote-connect-left-test-{}", std::process::id());
        Server::open(&instance, random).unwrap().run(|pipe, _| { let _ = ask(pipe, "unpair", || {}); "{}".into() });
        let limit = Duration::from_secs(20);
        let pipe = remote_connect_cli::pipe::connect(&instance, &std::env::current_exe().unwrap(), limit).unwrap();
        pipe.write("x").unwrap();
        until("unpair");
        drop(pipe);
        for _ in 0..200 {
            if asked().is_none() { return; }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("the question stayed");
    }

    #[test]
    fn nobody_connected_can_start_again() {
        let ready = Shown { allowed: true, paired: true, connected: true, running: true, ..Default::default() };
        assert_eq!(refuses(&ready, false), None);
        assert_eq!(refuses(&ready, true), None, "nothing would change");
        // Stop or Disconnect here, and someone is still in the terminal.
        for stopped in [Shown { allowed: false, ..ready.clone() }, Shown { held: true, ..ready.clone() }] {
            assert_eq!(refuses(&stopped, false), None);
            assert_eq!(refuses(&stopped, true).as_deref(), Some(crate::OCCUPIED));
        }
        assert_eq!(refuses(&Shown { locked: true, held: true, ..ready.clone() }, false).as_deref(), Some(BLOCKED));
        assert_eq!(refuses(&Shown { paired: false, ..ready }, false).as_deref(), Some(NOT_PAIRED));
    }

    #[test]
    fn an_update_is_named_but_never_installed() {
        let newer = found("1.0.0", Some("1.1.0"), None).unwrap();
        assert_eq!(newer["available"], "1.1.0");
        assert!(newer["text"].as_str().unwrap().contains("Open Remote Connect to install it"));
        assert_eq!(found("1.0.0", None, None).unwrap()["available"], Value::Null);
        assert_eq!(found("1.0.0", None, Some("Why.".into())), Err("Why.".into()));
    }
}
