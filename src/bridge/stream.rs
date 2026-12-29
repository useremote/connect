//! The running stream: what the dashboard granted, narrowed by this computer, what the person here consented to, the
//! engine that streams it, its transfers and what the window shows.
//!
//! The dashboard link (bridge.rs) passes events in and sends the messages that come out. A message about a stream other
//! than the running one changes nothing. The limits are narrowed before anything else happens, and a change that leaves
//! no engine ends the stream: nothing more is forwarded, and the dashboard hears `ended <id>`.
//!
//! One kind of stream has no engine: while this computer is locked there is nothing an engine could stream, so a stream
//! waits (`Parked`) and gets its engine once someone signed in. Only for a dashboard that says it can show that. The
//! lock screen itself is the helper's (uac.rs), never this stream's: what an engine captures of it stays here
//! (withhold.rs). A stream waits the same way for displays that are off, for any dashboard and a few seconds at most.
use super::{Control, LinkState, Shared, set, engine::{Engine, Frame, engine_reason}, gate::{Gate, Stuck}, withhold::Withhold};
use crate::{policy::Permissions, secure_desktop, transfer::{Out, Transfers}};
use serde_json::{Value, json};
use std::{sync::Arc, time::{Duration, Instant}};
use tokio::{sync::{mpsc, oneshot, watch}, time::sleep};
use tokio_tungstenite::tungstenite::Message;

const COVER: &str = "The privacy cover couldn't be shown, so the stream didn't start. Restart Remote Connect and try again.";

/// After a display change, an engine that ends within this is started again.
const RECOVERY: Duration = Duration::from_secs(20);

/// How long an answer to "Ask me before each connection" holds for the stream it was about.
const CONSENT_HOLD: Duration = Duration::from_secs(15);

/// How long a stream that restarts with other settings has to come back. The dashboard waits as long.
const RETURN: Duration = Duration::from_secs(15);

/// Something of the stream's own that is due. `Stream::on` deals with it.
pub(super) enum Event {
    /// The person here answered the consent prompt.
    Answered(Option<Permissions>),
    /// They didn't in time.
    Unanswered,
    /// The desktop that receives input should be looked at.
    Look,
    Transfer(Out),
    Engine(Frame),
    /// The displays are on, or don't turn on. Whether they were off.
    Awake(bool),
    /// The viewer whose stream was to start again with other settings didn't come back.
    NotBack,
}

/// The fields drop in this order: transfers end first, and the cover goes last.
pub(super) struct Stream<S> {
    state: Shared,
    commands: mpsc::UnboundedSender<Control>,
    /// Clipboard and file transfer (transfer.rs). It checks the dashboard's permissions, this computer's own switches
    /// and the lock on every message, and ends with the stream.
    transfers: Transfers,
    /// Every line of input goes through it (gate.rs).
    gate: Gate<S>,
    engine: Option<Engine>,
    /// What of the engine's picture and sound stays here.
    withhold: Withhold,
    /// The stream that waits for this computer to be unlocked or its displays to turn on, and whether the dashboard can show one that does.
    parked: Option<Parked>,
    may_wait: bool,
    /// Keeps the displays on while a stream runs or waits.
    viewing: Option<crate::awake::Viewing>,
    /// Until the displays are on (awake.rs). Dropping it stops that.
    waking: Option<oneshot::Receiver<bool>>,
    out: mpsc::Sender<Frame>,
    frames: mpsc::Receiver<Frame>,
    /// What the stream may do. Set at each start, before the engine launches.
    allowed: Permissions,
    /// The access the dashboard sent with it, to read a later permissions change the same way.
    access: String,
    admin: bool,
    /// The engine's settings line, following display changes.
    options: String,
    /// When the displays last changed under the stream.
    recovering: Option<Instant>,
    /// "Ask me before each connection" (consent.rs): the request waiting for the person here, and what they allowed.
    waiting: Option<Waiting>,
    consent: Option<Allowed>,
    /// What they allowed for the running stream: a later access change from the dashboard stays within it.
    consented: Option<Permissions>,
    privacy: crate::tray::Privacy,
    /// The dashboard stopped the stream only to start it again with other settings. Until then the same person counts as
    /// connected, so the window and the notifications don't say they left and came back.
    returning: Option<tokio::time::Instant>,
}

impl<S: secure_desktop::Source> Stream<S> {
    pub(super) fn new(state: Shared, hold: watch::Receiver<bool>, commands: mpsc::UnboundedSender<Control>, desktop: S) -> Self {
        let (out, frames) = mpsc::channel(4);
        Self {
            state, commands, out, frames,
            transfers: Transfers::new(crate::settings::stopped),
            gate: Gate::new(desktop, hold),
            engine: None,
            withhold: Withhold::default(),
            parked: None,
            may_wait: false,
            viewing: None,
            waking: None,
            allowed: Permissions::NONE,
            access: String::new(),
            admin: false,
            options: String::new(),
            recovering: None,
            waiting: None,
            consent: None,
            consented: None,
            privacy: Default::default(),
            returning: None,
        }
    }

    /// Call between events, sending what it returns, until it returns nothing: whatever ended the stream (stop,
    /// removal, hold, a failed engine) ends its transfer, removes partial files and lifts the cover.
    pub(super) fn settle(&mut self) -> Option<Message> {
        if self.waiting.is_none() { self.gate.answered(); }
        if self.current().is_none() {
            self.viewing = None;
            self.waking = None;
        }
        if self.engine.is_none() && self.parked.is_none() {
            self.recovering = None;
            self.privacy = Default::default();
            if self.gate.stream_ended() {
                set(&self.state, |s| s.secure_desktop = None);
                return Some(secure_desktop_message(None));
            }
        }
        self.transfers.sync(self.engine.as_ref().map(|e| e.id.as_str()));
        None
    }

    /// The next event of the stream's own. Cancel safe: use it as a `select!` branch.
    pub(super) async fn next(&mut self) -> Event {
        let until = self.waiting.as_ref().map(|w| w.until);
        let running = self.engine.is_some();
        let current = running || self.parked.is_some();
        let returning = self.returning;
        let waking = self.waking.is_some();
        tokio::select! {
            answer = async { (&mut self.waiting.as_mut().unwrap().answer).await }, if until.is_some() => Event::Answered(answer.ok().flatten()),
            _ = async { tokio::time::sleep_until(until.unwrap()).await }, if until.is_some() => Event::Unanswered,
            _ = async { tokio::time::sleep_until(returning.unwrap()).await }, if returning.is_some() => Event::NotBack,
            slept = async { self.waking.as_mut().unwrap().await }, if waking => Event::Awake(slept.unwrap_or(false)),
            _ = self.gate.due(), if current => Event::Look,
            out = self.transfers.next(), if running => Event::Transfer(out),
            Some(frame) = self.frames.recv() => Event::Engine(frame),
        }
    }

    /// Deals with an event, and returns what the dashboard should hear.
    pub(super) async fn on(&mut self, event: Event) -> Option<Message> {
        match event {
            Event::Answered(granted) => {
                let asked = self.waiting.take()?.asked;
                let reply = consent_reply(&asked.id, granted);
                // An answer holds for a short while, and only for the stream it was asked about.
                self.consent = granted.map(|granted| Allowed { asked, granted, until: Instant::now() + CONSENT_HOLD });
                Some(reply)
            }
            Event::Unanswered => {
                let asked = self.waiting.take()?.asked;
                crate::consent::withdraw(&asked.id);
                Some(consent_reply(&asked.id, None))
            }
            Event::NotBack => {
                self.returning = None;
                if self.current().is_none() { set(&self.state, LinkState::clear_stream); }
                None
            }
            Event::Look => self.look().await,
            Event::Awake(slept) => {
                self.waking = None;
                // A display that just came on can still change.
                if slept { self.recovering = Some(Instant::now()); }
                self.resume().await
            }
            Event::Transfer(Out::Text(text)) => Some(Message::text(text)),
            Event::Transfer(Out::Binary(bytes)) => Some(Message::binary(bytes)),
            Event::Engine((generation, frame)) => {
                if self.engine.as_ref().is_none_or(|e| !Arc::ptr_eq(&e.generation, &generation)) { return None; }
                match frame {
                    Ok(bytes) => {
                        // The first picture: streaming works.
                        if bytes.get(16) == Some(&1) { set(&self.state, |s| s.engine_problem = None); }
                        let passes = self.withhold.passes(bytes.get(16).copied(), || self.gate.private(), Instant::now());
                        passes.then(|| Message::binary(bytes))
                    }
                    Err(said) => self.engine_ended(&generation, &said).await,
                }
            }
        }
    }

    async fn look(&mut self) -> Option<Message> {
        let tune = self.engine.as_ref().and_then(|e| e.tune.clone());
        let change = match self.gate.look(&mut self.engine).await {
            Ok(change) => change,
            // It ended with the lock, before it could let go of a key. Its end released that.
            Err(Stuck(id)) if self.may_wait && self.gate.locked() => return self.park(&id, tune),
            Err(stuck) => return Some(self.stuck(stuck)),
        };
        if self.parked.is_some() && !self.waits() {
            crate::log::line("the computer was unlocked, starting the stream");
            // Without an engine it is over, which is all the dashboard needs to hear.
            if let Some(over) = self.resume().await { return Some(over); }
            self.recovering = Some(Instant::now());
        }
        if let Some(engine) = &mut self.engine {
            if self.withhold.wants_keyframe(self.gate.private(), Instant::now()) { engine.write("keyframe").await; }
        }
        let change = change?;
        set(&self.state, |s| {
            s.secure_desktop = change.map(secure_desktop::Reason::name);
            crate::log::line(change.map_or("remote input goes on", secure_desktop::Reason::event));
        });
        Some(secure_desktop_message(change))
    }

    /// Whether a stream has to wait before it can have an engine.
    fn waits(&self) -> bool {
        self.waking.is_some() || (self.may_wait && self.gate.locked())
    }

    /// Starts the engine of a stream that waited, unless it still has to.
    async fn resume(&mut self) -> Option<Message> {
        if self.waits() { return None; }
        let id = self.parked.as_ref()?.id.clone();
        let over = self.cover_and_replace(&id).await;
        if over.is_none() { self.transfers.begin(&id, &self.transfer_permissions()); }
        over
    }

    /// The engine ended by itself: started again after a display change, otherwise the stream is over.
    async fn engine_ended(&mut self, id: &str, said: &str) -> Option<Message> {
        if self.recovering.is_some_and(|at| at.elapsed() < RECOVERY) && !self.gate.shut() {
            sleep(Duration::from_millis(500)).await;
            return self.replace(id).await;
        }
        if self.may_wait && self.gate.locked() && !self.gate.shut() {
            // Windows took the picture away with the lock. The stream goes on once someone signed in.
            let tune = self.engine.take()?.tune.take();
            return self.park(id, tune);
        }
        let (code, why) = self.engine.take()?.why_ended(said).await;
        crate::log::line(&format!("the streaming engine ended (exit code {})", code.map_or("unknown".into(), |c| c.to_string())));
        let why = self.gate.shown().map_or(why, |screen| screen.ended().into());
        set(&self.state, |s| s.engine_failed(why));
        Some(ended(id))
    }

    /// The dashboard asks the person here about a connection: the end of an engine that wouldn't release what is held,
    /// then the answer if there is one already.
    pub(super) async fn ask(&mut self, id: &str, data: &Value) -> (Option<Message>, Option<Message>) {
        let policy = self.state.lock().unwrap().policy;
        if !policy.ask_first {
            // Not asking here: the dashboard's grant stands, narrowed by this computer as always.
            return (None, Some(consent_reply(id, Some(Permissions { clipboard: true, elevated: true, ..policy.allow }))));
        }
        // A stream starts only when none runs. Joining a running stream as a viewer (join) needs one.
        if self.waiting.is_some() || id.is_empty() || self.current().is_some() != (data["join"] == true) || self.runs(id) {
            return (None, Some(consent_reply(id, None)));
        }
        if let Err(stuck) = self.gate.ask(&mut self.engine).await { return (Some(self.stuck(stuck)), Some(consent_reply(id, None))); }
        self.consent = None;
        self.waiting = Some(Waiting {
            asked: Asked::from(id, data),
            answer: crate::consent::request(id, data, policy.allow),
            until: tokio::time::Instant::now() + crate::consent::WAIT,
        });
        (None, None)
    }

    /// The dashboard starts a stream. `ready`: it confirmed this computer, and connections are allowed.
    ///
    /// A start while a stream runs, or one this computer can't run now, is refused before anything about the running
    /// stream (its consent, its limits) is touched. Asking first, a stream starts only for the request the person here
    /// allowed, with no more than they chose, within moments of the answer. Anything else is refused.
    pub(super) async fn start(&mut self, id: &str, data: &Value, ready: bool) -> Option<Message> {
        let (running, mut local, ask_first) = { let s = self.state.lock().unwrap(); (s.running, s.policy.allow, s.policy.ask_first) };
        let asked = self.consent.as_ref().is_some_and(|c| c.matches(id, data));
        let returned = self.returning.take().is_some();
        if self.current().is_some() || !ready || !running || crate::settings::stopped() || (ask_first && !asked) {
            if returned && self.current().is_none() { set(&self.state, LinkState::clear_stream); }
            return Some(ended(id));
        }
        let granted = self.consent.take().filter(|_| asked).map(|c| c.granted);
        if let Some(granted) = granted { local = local.intersect(granted); }
        self.consented = None;
        self.grant(data, local, data["admin"] == true && (!asked || local.elevated), asked);
        self.options = data["options"].as_str().unwrap_or_default().to_owned();
        self.may_wait = data["waitLocked"] == true;
        // The displays may be off, and then there is nothing to capture. The engine starts once they are on (Event::Awake).
        let (viewing, waking) = crate::awake::view(self.gate.locked());
        (self.viewing, self.waking) = (Some(viewing), waking);
        self.cover_and_replace(id).await;
        // Always shown here, whatever the dashboard asks: the person at this computer must know.
        set(&self.state, |s| {
            if (self.engine.is_some() || self.parked.is_some()) && s.running {
                s.streaming = true;
                s.viewer = data["viewer"].as_str().map(str::to_owned);
                s.access = Some(self.engine_access().to_owned());
                s.permissions = Some(self.allowed);
            }
        });
        if self.current().is_none() {
            if returned { set(&self.state, LinkState::clear_stream); }
            return Some(ended(id));
        }
        self.consented = granted;
        if self.parked.is_some() { return if self.waking.is_some() { None } else { self.look_locked().await }; }
        self.transfers.begin(id, &self.transfer_permissions());
        None
    }

    /// The dashboard changes what the stream may do. The engine is replaced under it.
    pub(super) async fn access(&mut self, id: &str, data: &Value) -> Option<Message> {
        if self.gate.shut() || !self.runs(id) { return None; }
        let mut local = self.state.lock().unwrap().policy.allow;
        if let Some(granted) = self.consented { local = local.intersect(granted); }
        self.grant(data, local, data["admin"] == true && self.consented.is_none_or(|g| g.elevated), self.consented.is_some());
        self.transfers.permissions(id, &self.transfer_permissions());
        let over = self.cover_and_replace(id).await;
        if over.is_none() { self.show(); }
        over
    }

    /// A live change to the stream's permissions, applied at once: a transfer it no longer allows stops before the next
    /// message is read. It can only narrow what the stream started with, and is read against this computer's limits now.
    pub(super) async fn permissions(&mut self, id: &str, data: &Value) -> Option<Message> {
        if !self.runs(id) { return None; }
        let local = self.state.lock().unwrap().policy.allow;
        let before = self.allowed;
        self.allowed = before.intersect(Permissions::for_account(&self.access, &data["permissions"], self.admin).and(local));
        set(&self.state, |s| if s.streaming { s.permissions = Some(self.allowed); });
        self.transfers.permissions(id, &self.transfer_permissions());
        if (self.allowed.input, self.allowed.elevated) == (before.input, before.elevated) { return None; }
        self.gate.narrowed(&mut self.engine).await.err().map(|stuck| self.stuck(stuck))
    }

    /// This computer allows less than before: the stream keeps only what is still allowed.
    pub(super) async fn narrowed(&mut self) -> Option<Message> {
        let next = self.allowed.and(self.state.lock().unwrap().policy.allow);
        let id = self.current().filter(|_| next != self.allowed)?.to_owned();
        // The engine is given its input and sound rights when it starts, so it is replaced under the same stream.
        // Everything else is checked on each message.
        let engine = (next.input, next.elevated, next.audio) != (self.allowed.input, self.allowed.elevated, self.allowed.audio);
        self.allowed = next;
        self.transfers.permissions(&id, &self.transfer_permissions());
        let over = if engine { self.cover_and_replace(&id).await } else { None };
        if over.is_none() { self.show(); }
        over
    }

    /// The displays changed under stream `id`, which showed `device`. A capture can still be waiting for a removed
    /// output. Probe again on the same session, preserving its codec and falling back to the primary display.
    pub(super) async fn displays_changed(&mut self, id: &str, device: Option<String>) -> Option<Message> {
        if !self.runs(id) || self.gate.shut() { return None; }
        self.recovering = Some(Instant::now());
        if let Some(device) = device {
            let monitors = crate::platform::monitors();
            let display = remap_output(&device, monitors.iter().map(|m| m.device.as_str()));
            self.options = select_output(&self.options, display);
        }
        self.replace(id).await
    }

    /// The dashboard stops the stream, or withdraws the request for it. `restart`: only to start it again with other
    /// settings, for the same person.
    pub(super) fn stop(&mut self, id: &str, restart: bool) {
        if self.waiting.take_if(|w| w.asked.id == id).is_some() { crate::consent::withdraw(id); }
        self.consent.take_if(|c| c.asked.id == id);
        if self.runs(id) {
            self.engine = None;
            self.parked = None;
            if restart {
                crate::log::line("stream settings changed, starting the stream again");
                self.returning = Some(tokio::time::Instant::now() + RETURN);
            } else {
                set(&self.state, LinkState::clear_stream);
            }
        }
    }

    /// Ends capture at once: dropping the engine stops it. A request waiting for the person here is refused.
    pub(super) fn end(&mut self) -> Option<Message> {
        self.withdraw();
        let parked = self.parked.take().map(|parked| ended(&parked.id));
        self.engine.take().map(|engine| ended(&engine.id)).or(parked)
    }

    /// A line from the viewer: input, a display choice or a virtual display change.
    pub(super) async fn input(&mut self, id: &str, data: &Value) {
        let Some(line) = data["line"].as_str().filter(|_| self.runs(id)) else { return };
        // The owner switching the virtual display. Handled here, never passed to the engine.
        if line.starts_with("virtual ") { return self.switch_virtual_display(id, line); }
        if let Some(display) = line.strip_prefix("display ").and_then(|s| s.parse::<i32>().ok()) {
            if self.allowed.displays { self.options = select_output(&self.options, display); }
        }
        if let Some(engine) = &mut self.engine { self.gate.pass(line, self.allowed, engine).await; }
    }

    fn switch_virtual_display(&mut self, id: &str, line: &str) {
        let held = self.gate.held();
        let admitted = crate::virtual_display::Request::parse(line)
            .ok_or("Unknown request.")
            .and_then(|r| crate::virtual_display::admit_remote(r, self.allowed.displays, held));
        let commands = self.commands.clone();
        match admitted {
            Ok(job) => {
                self.recovering = Some(Instant::now());
                let stream = id.to_owned();
                let device = self.options.split_whitespace().nth(6).and_then(|n| n.parse::<usize>().ok())
                    .map(|index| crate::platform::monitors().get(index).map(|m| m.device.clone()).unwrap_or_default());
                crate::log::line(job.0.event());
                tokio::task::spawn_blocking(move || {
                    if job.run().is_ok() {
                        let _ = commands.send(Control::DisplaysChanged(stream, device));
                        return;
                    }
                    crate::log::line("virtual display change failed");
                    // The display list changed: the dashboard hears it now, not at the next heartbeat.
                    let _ = commands.send(Control::Refresh);
                });
            }
            Err(reason) => {
                crate::virtual_display::record_error(Some(reason.into()));
                crate::log::line("virtual display request refused");
                let _ = commands.send(Control::Refresh);
            }
        }
    }

    /// A viewer needs a fresh keyframe: ask the engine for one, at most once a second. The engine sends none by itself.
    /// The dashboard asks again until one arrives.
    pub(super) async fn keyframe(&mut self, id: &str) {
        let Some(engine) = self.engine.as_mut().filter(|e| e.id == id) else { return };
        // It comes by itself once pictures may leave again.
        if self.withhold.holds() { return; }
        if engine.asked_keyframe.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) { return; }
        engine.asked_keyframe = Some(Instant::now());
        engine.write("keyframe").await;
    }

    /// The owner's stats overlay asks about once a second (devices.ts limits who and how often). Asked of the engine only
    /// with Share system details on, at most twice a second. Older engines ignore the line and the overlay shows nothing
    /// from the host.
    pub(super) async fn stats(&mut self, id: &str) {
        let refused = !self.state.lock().unwrap().policy.share_health || self.gate.shut();
        let Some(engine) = self.engine.as_mut().filter(|e| e.id == id) else { return };
        if refused || engine.asked_stats.is_some_and(|at| at.elapsed() < Duration::from_millis(500)) { return; }
        engine.asked_stats = Some(Instant::now());
        if !engine.write("stats").await { engine.give_up(); }
    }

    /// The viewer's runtime quality (bitrate, frame rate, picture size), passed on as one checked line. Not input and not
    /// private: any stream may ask, at most about five times a second. Engines from before it ignore the line and the
    /// stream keeps its quality.
    pub(super) async fn tune(&mut self, id: &str, data: &Value) {
        let shut = self.gate.shut();
        let Some(engine) = self.engine.as_mut().filter(|e| e.id == id) else { return };
        let Some(line) = tune_line(data, &self.options) else { return };
        if shut || engine.asked_tune.is_some_and(|at| at.elapsed() < Duration::from_millis(200)) { return; }
        engine.asked_tune = Some(Instant::now());
        if engine.write(&line).await { engine.tune = Some(line); } else { engine.give_up(); }
    }

    /// A clipboard or file transfer message for stream `id`.
    pub(super) fn transfer(&mut self, id: &str, msg: &Value) {
        self.transfers.on_text(id, msg);
    }

    pub(super) fn transfer_data(&mut self, frame: &[u8]) {
        self.transfers.on_binary(frame);
    }

    /// The stream the dashboard has here, whether an engine runs it or it waits for the computer to be unlocked.
    fn current(&self) -> Option<&str> {
        self.engine.as_ref().map(|e| e.id.as_str()).or(self.parked.as_ref().map(|p| p.id.as_str()))
    }

    fn runs(&self, id: &str) -> bool {
        self.current() == Some(id)
    }

    /// Lets the stream wait without an engine. Whoever watches still counts as connected.
    fn park(&mut self, id: &str, tune: Option<String>) -> Option<Message> {
        crate::log::line(if self.waking.is_some() { "the stream waits for a display" } else { "the computer is locked, so the stream waits" });
        self.parked = Some(Parked { id: id.to_owned(), tune });
        None
    }

    /// Two looks, so the dashboard hears why there is no picture without waiting for the next ones.
    async fn look_locked(&mut self) -> Option<Message> {
        for _ in 0..2 {
            if let Some(message) = self.look().await { return Some(message); }
        }
        None
    }

    /// Takes the dashboard's grant, narrowed by `local`. Anything it can't read counts as refused. With `consented`,
    /// `local` already holds what the person here chose, which covers clipboard and files too.
    fn grant(&mut self, data: &Value, local: Permissions, admin: bool, consented: bool) {
        self.admin = admin;
        self.access = data["access"].as_str().unwrap_or_default().to_owned();
        self.allowed = Permissions::for_account(&self.access, &data["permissions"], admin).and(local);
        if consented { self.allowed = self.allowed.intersect(local); }
    }

    fn engine_access(&self) -> &'static str {
        self.allowed.engine_access_for(&self.access)
    }

    /// What the stream may do after this computer's limits, not the dashboard's raw grant.
    fn transfer_permissions(&self) -> Value {
        json!({ "admin": self.admin, "clipboard": self.allowed.clipboard, "files": self.allowed.files })
    }

    fn show(&self) {
        set(&self.state, |s| {
            s.access = Some(self.engine_access().to_owned());
            s.permissions = Some(self.allowed);
        });
    }

    /// Starts the engine for stream `id` with what is allowed now, after the running one ended. Without one, the state
    /// says why and the dashboard hears that the stream ended.
    async fn replace(&mut self, id: &str) -> Option<Message> {
        if self.waits() {
            let tune = self.engine.take().and_then(|mut e| e.tune.take()).or(self.parked.take().and_then(|p| p.tune));
            return self.park(id, tune);
        }
        let waited = self.parked.take();
        let started = Engine::replace(self.engine.take(), id, self.allowed, &self.access, &self.options, self.out.clone()).await;
        let over = self.keep(id, started);
        if let (Some(engine), Some(line)) = (&mut self.engine, waited.and_then(|p| p.tune)) {
            if engine.write(&line).await { engine.tune = Some(line); }
        }
        over
    }

    /// The same, with the privacy cover this access needs shown first.
    async fn cover_and_replace(&mut self, id: &str) -> Option<Message> {
        let covered = self.waits() || self.privacy.apply(self.engine_access()).await.is_ok();
        if !covered { return self.keep(id, Err(COVER.into())); }
        self.replace(id).await
    }

    fn keep(&mut self, id: &str, started: Result<Engine, String>) -> Option<Message> {
        self.withhold.begin(self.gate.private());
        self.engine = started.map_err(|why| {
            crate::log::line(&format!("stream failed: {why}"));
            set(&self.state, |s| s.engine_failed(why));
        }).ok();
        self.engine.is_none().then(|| ended(id))
    }

    /// The gate ended an engine that wouldn't release what the viewer held. Returns what the dashboard then hears.
    fn stuck(&self, Stuck(id): Stuck) -> Message {
        crate::log::line("the streaming engine took no more input, so it was ended");
        set(&self.state, |s| s.engine_failed(engine_reason(None, "")));
        ended(&id)
    }
}

impl<S> Stream<S> {
    /// Takes the request off the person's screen. Its refusal follows as its answer (Event::Answered).
    fn withdraw(&self) {
        if let Some(w) = &self.waiting { crate::consent::withdraw(&w.asked.id); }
    }
}

/// The prompt goes with the connection that asked.
impl<S> Drop for Stream<S> {
    fn drop(&mut self) {
        self.withdraw();
    }
}

fn ended(id: &str) -> Message {
    Message::text(format!("ended {id}"))
}

/// Tells the dashboard that a Windows screen paused remote input, or with None that input goes on.
fn secure_desktop_message(reason: Option<secure_desktop::Reason>) -> Message {
    Message::text(json!({ "op": "secure-desktop", "reason": reason.map(secure_desktop::Reason::name) }).to_string())
}

/// A stream without an engine, and the quality line the viewer had settled on.
struct Parked { id: String, tune: Option<String> }

/// A request on the person's screen. Unanswered by `until`, it is refused.
struct Waiting { asked: Asked, answer: oneshot::Receiver<crate::consent::Decision>, until: tokio::time::Instant }

/// A consent request shown to the person here: the stream id, who asked, for what access and settings.
#[derive(Clone, Debug)]
struct Asked { id: String, viewer: String, access: String, options: String }

impl Asked {
    fn from(id: &str, data: &Value) -> Self {
        let text = |key: &str| data[key].as_str().unwrap_or_default().to_owned();
        Self { id: id.to_owned(), viewer: text("viewer"), access: text("access"), options: text("options") }
    }
}

/// What the person here allowed, bound to the request they saw and only for a short while.
#[derive(Clone, Debug)]
struct Allowed { asked: Asked, granted: Permissions, until: Instant }

impl Allowed {
    /// Whether a `start` is the stream the person allowed: same id, viewer and settings, no more access than they saw
    /// asked for, before the answer lapses.
    fn matches(&self, id: &str, start: &Value) -> bool {
        // The request names the session's access (view, user, full); the start names the engine's, where Control with
        // elevated keys runs "elevated". Elevated keys themselves stay within what the person allowed (granted).
        let level = |access: Option<&str>| match access { Some("view") => Some(0), Some("user" | "elevated") => Some(1), Some("full") => Some(2), _ => None };
        let within = matches!((level(start["access"].as_str()), level(Some(self.asked.access.as_str()))), (Some(a), Some(b)) if a <= b);
        Instant::now() < self.until && self.asked.id == id && within
            && start["viewer"].as_str() == Some(self.asked.viewer.as_str())
            && start["options"].as_str() == Some(self.asked.options.as_str())
    }
}

/// The answer to a consent request: what the person here allowed, or a refusal.
fn consent_reply(id: &str, granted: Option<Permissions>) -> Message {
    Message::text(json!({ "op": "consent", "id": id, "allow": granted.is_some(),
        "clipboard": granted.is_some_and(|p| p.clipboard), "elevated": granted.is_some_and(|p| p.elevated) }).to_string())
}

fn remap_output<'a>(device: &str, mut outputs: impl Iterator<Item = &'a str>) -> i32 {
    outputs.position(|name| name == device).map_or(-1, |index| index as i32)
}

/// The engine line for the viewer's runtime quality change, or nothing when the request asks for more than the stream
/// started with or is out of range. The dashboard checks the same limits first; this keeps the engine safe from a
/// dashboard that does not. The start options are the settings line: field 2 is the frame rate, field 3 the bitrate.
fn tune_line(data: &Value, options: &str) -> Option<String> {
    let fields: Vec<&str> = options.split_whitespace().collect();
    let start_fps: u64 = fields.get(2)?.parse().ok()?;
    let start_kbps: u64 = fields.get(3)?.parse().ok()?;
    let kbps = data["kbps"].as_u64().filter(|n| (500..=start_kbps.min(250_000)).contains(n))?;
    let fps = match data["fps"].as_u64()? {
        0 => 0,
        n if (5..=240).contains(&n) && (start_fps == 0 || n <= start_fps) => n,
        _ => return None,
    };
    let scale = data["scale"].as_u64().filter(|n| (25..=100).contains(n))?;
    Some(format!("adapt {kbps} {fps} {scale}"))
}

fn select_output(options: &str, display: i32) -> String {
    let mut fields: Vec<_> = options.split_whitespace().collect();
    let number = display.to_string();
    if let Some(output) = fields.get_mut(6) { *output = &number; }
    fields.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_display_across_reordering_or_removal() {
        assert_eq!(remap_output("A", ["B", "A"].into_iter()), 1);
        assert_eq!(remap_output("A", ["B"].into_iter()), -1);
        assert_eq!(select_output("1 2 3 4 5 6 1 h264", -1), "1 2 3 4 5 6 -1 h264");
    }

    #[test]
    fn tune_lines_stay_inside_the_stream_settings() {
        let options = "1920 1080 60 20000 1 1 -1 h264";
        let line = |v: Value| tune_line(&v, options);
        assert_eq!(line(json!({"kbps": 6000, "fps": 30, "scale": 50})).as_deref(), Some("adapt 6000 30 50"));
        assert_eq!(line(json!({"kbps": 20000, "fps": 0, "scale": 100})).as_deref(), Some("adapt 20000 0 100"));
        assert_eq!(line(json!({"kbps": 20001, "fps": 30, "scale": 50})), None, "more than the stream started with");
        assert_eq!(line(json!({"kbps": 499, "fps": 30, "scale": 50})), None);
        assert_eq!(line(json!({"kbps": 6000, "fps": 61, "scale": 50})), None, "faster than the stream started");
        assert_eq!(line(json!({"kbps": 6000, "fps": 4, "scale": 50})), None);
        assert_eq!(line(json!({"kbps": 6000, "fps": 30, "scale": 24})), None);
        assert_eq!(line(json!({"kbps": 6000, "fps": 30, "scale": 101})), None);
        assert_eq!(line(json!({"kbps": "6000", "fps": 30, "scale": 50})), None);
        assert_eq!(line(json!({"kbps": 6000, "fps": 30})), None);
        // A stream that follows the display (0 fps) may be capped at any rate in range.
        assert_eq!(tune_line(&json!({"kbps": 6000, "fps": 144, "scale": 50}), "1920 1080 0 20000 1 1").as_deref(), Some("adapt 6000 144 50"));
        assert_eq!(tune_line(&json!({"kbps": 6000, "fps": 30, "scale": 50}), "bad"), None);
    }

    #[test]
    fn a_consent_answer_holds_only_for_the_request_it_was_about() {
        let request = json!({ "viewer": "Ada", "access": "user", "options": "1920 1080 60 20000" });
        let allowed = |until: Instant| Allowed { asked: Asked::from("s1", &request), granted: Permissions::NONE, until };
        let fresh = allowed(Instant::now() + CONSENT_HOLD);
        let start = |id: &str, viewer: &str, access: &str, options: &str| json!({ "id": id, "viewer": viewer, "access": access, "options": options });
        assert!(fresh.matches("s1", &start("s1", "Ada", "user", "1920 1080 60 20000")));
        assert!(fresh.matches("s1", &start("s1", "Ada", "elevated", "1920 1080 60 20000")), "Control with elevated keys runs elevated");
        assert!(fresh.matches("s1", &start("s1", "Ada", "view", "1920 1080 60 20000")), "less than asked is fine");
        assert!(!fresh.matches("s1", &start("s1", "Ada", "full", "1920 1080 60 20000")), "more access than the person saw");
        assert!(!fresh.matches("s2", &start("s2", "Ada", "user", "1920 1080 60 20000")), "another stream");
        assert!(!fresh.matches("s1", &start("s1", "Bob", "user", "1920 1080 60 20000")), "another viewer");
        assert!(!fresh.matches("s1", &start("s1", "Ada", "user", "3840 2160 60 20000")), "other settings");
        assert!(!fresh.matches("s1", &start("s1", "Ada", "bogus", "1920 1080 60 20000")));
        assert!(!allowed(Instant::now()).matches("s1", &start("s1", "Ada", "user", "1920 1080 60 20000")), "the answer lapsed");
    }

    // ---------- the running stream, with a script as its engine ----------

    #[cfg(windows)]
    use super::super::{Policy, tests::{ENGINE, OPTIONS, STREAM}};
    #[cfg(windows)]
    use crate::secure_desktop::{Look, Reason, tests::Fake};

    /// An engine that keeps its access argument and every line it is given. With a file named `die` beside it, it ends
    /// at once instead, and takes the file away. Otherwise it leaves one named `up`.
    #[cfg(windows)]
    const KEEPS: &str = "@echo access %1>> \"%~dp0log.txt\"\r\n@if exist \"%~dp0die\" (del \"%~dp0die\" & exit 3)\r\n@type nul > \"%~dp0up\"\r\n@findstr \"^\" >> \"%~dp0log.txt\"\r\n";

    #[cfg(windows)]
    struct Rig { stream: Stream<Fake>, state: Shared, desktop: Fake, dir: tempfile::TempDir, _hold: watch::Sender<bool> }

    #[cfg(windows)]
    impl Rig {
        fn new(script: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let engine = dir.path().join("engine.cmd");
            std::fs::write(&engine, script).unwrap();
            ENGINE.with(|e| *e.borrow_mut() = Some(engine));
            let state = Shared::default();
            { let mut s = state.lock().unwrap(); s.policy = Policy { allow: Permissions::ALL, share_health: false, ask_first: false, accept: true, ..Policy::default() }; s.set_running(true); }
            let (hold, held) = watch::channel(false);
            let desktop = Fake::new();
            Self { stream: Stream::new(state.clone(), held, mpsc::unbounded_channel().0, desktop.clone()), state, desktop, dir, _hold: hold }
        }

        fn allow(&self, change: impl FnOnce(&mut Permissions)) { change(&mut self.state.lock().unwrap().policy.allow); }

        fn shown(&self) -> Option<(String, Permissions)> {
            let s = self.state.lock().unwrap();
            assert_eq!(s.streaming, s.access.is_some());
            s.access.clone().zip(s.permissions)
        }

        async fn line(&mut self, line: &str) { self.stream.input(STREAM, &json!({ "line": line })).await; }

        /// The next message the stream has for the dashboard, transfers aside.
        async fn heard(&mut self) -> Message {
            loop {
                if let Some(message) = self.stream.settle() { return message; }
                let event = self.stream.next().await;
                let transfer = matches!(event, Event::Transfer(_));
                if let Some(message) = self.stream.on(event).await { if !transfer { return message; } }
            }
        }

        /// Ends the stream, and returns each engine's access, display, sound and mute settings, and lines.
        async fn engines(&mut self) -> Vec<String> {
            self.line("wheel 1").await;
            self.stream.end();
            let log = loop {
                let log = std::fs::read_to_string(self.dir.path().join("log.txt")).unwrap_or_default();
                if log.contains("wheel 1") { break log; }
                sleep(Duration::from_millis(20)).await;
            };
            log.split("access ").skip(1).map(|run| {
                let mut lines = run.lines();
                let access = lines.next().unwrap();
                let settings = lines.next().map(|o| { let o: Vec<_> = o.split(' ').collect(); format!(" display {} sound {} mute {}", o[6], o[4], o[10]) });
                [access.to_owned() + &settings.unwrap_or_default()].into_iter().chain(lines.map(str::to_owned)).collect::<Vec<_>>().join(", ")
            }).collect()
        }
    }

    #[cfg(windows)]
    async fn with_stream<F: Future<Output = ()>>(script: &str, play: impl FnOnce(Rig) -> F) {
        // The time counts from here, not while another test holds the lock flag.
        crate::settings::started_for_test(async { tokio::time::timeout(Duration::from_secs(30), play(Rig::new(script))).await }).await.unwrap();
        ENGINE.with(|e| *e.borrow_mut() = None);
    }

    #[cfg(windows)]
    fn grant(access: &str, admin: bool) -> Value {
        json!({ "access": access, "admin": admin, "viewer": "Ada", "options": OPTIONS,
            "permissions": { "input": true, "elevated": true, "displays": true, "clipboard": true, "files": true, "audio": true } })
    }

    /// Changing the stream's settings restarts it. The person counts as connected throughout, unless they don't come back.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_restart_for_other_settings_keeps_the_viewer_listed() {
        with_stream(KEEPS, async |mut rig| {
            assert_eq!(rig.stream.start(STREAM, &grant("user", false), true).await, None);
            rig.stream.stop(STREAM, true);
            assert!(rig.stream.engine.is_none() && rig.shown().is_some(), "the engine stops at once, the window doesn't say so");
            assert_eq!(rig.stream.start(STREAM, &grant("user", false), true).await, None);
            assert!(rig.shown().is_some() && rig.stream.returning.is_none());
            // A start this computer refuses ends it.
            rig.stream.stop(STREAM, true);
            assert!(rig.stream.start(STREAM, &grant("user", false), false).await.is_some());
            assert!(rig.shown().is_none());
            // So does nobody coming back.
            assert_eq!(rig.stream.start(STREAM, &grant("user", false), true).await, None);
            rig.stream.stop(STREAM, true);
            rig.stream.returning = Some(tokio::time::Instant::now());
            let event = rig.stream.next().await;
            assert_eq!(rig.stream.on(event).await, None);
            assert!(rig.shown().is_none() && rig.stream.returning.is_none());
        }).await;
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn each_trigger_keeps_the_engine_and_the_window_within_the_limits() {
        with_stream(KEEPS, async |mut rig| {
            rig.allow(|a| a.elevated = false);
            assert_eq!(rig.stream.start(STREAM, &grant("full", true), true).await, None);
            let control = Permissions { elevated: false, ..Permissions::ALL };
            assert_eq!(rig.shown(), Some(("user".into(), control)), "the dashboard never exceeds this computer's limits");
            rig.line("down 17").await;
            rig.stream.tune(STREAM, &json!({ "kbps": 6000, "fps": 30, "scale": 50 })).await;
            // More from the dashboard once this computer allows it, on a new engine with the same quality.
            rig.allow(|a| a.elevated = true);
            assert_eq!(rig.stream.access(STREAM, &grant("full", true)).await, None);
            assert_eq!(rig.shown(), Some(("full".into(), Permissions::ALL)));
            // Displays need no new engine, but the next line already meets the new limit.
            rig.allow(|a| a.displays = false);
            assert_eq!(rig.stream.narrowed().await, None);
            rig.line("display 2").await;
            rig.line("down 65").await;
            // Sound does.
            rig.allow(|a| a.audio = false);
            assert_eq!(rig.stream.narrowed().await, None);
            assert_eq!(rig.shown(), Some(("full".into(), Permissions { displays: false, audio: false, ..Permissions::ALL })));
            // A live change keeps the engine, and only narrows.
            rig.allow(|a| *a = Permissions::ALL);
            rig.stream.permissions(STREAM, &json!({ "permissions": { "input": true, "elevated": true, "displays": true, "files": true, "audio": true } })).await;
            assert_eq!(rig.shown().unwrap().1, Permissions { displays: false, audio: false, clipboard: false, ..Permissions::ALL });
            assert_eq!(rig.engines().await, [
                "user display 0 sound 1 mute 0, down 17, adapt 6000 30 50",
                "full display 0 sound 1 mute 1, adapt 6000 30 50, down 65",
                "full display 0 sound 0 mute 0, adapt 6000 30 50, wheel 1",
            ]);
        }).await;
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn input_taken_away_stops_with_the_change() {
        with_stream(KEEPS, async |mut rig| {
            assert_eq!(rig.stream.start(STREAM, &grant("user", false), true).await, None);
            rig.line("down 17").await;
            assert_eq!(rig.stream.permissions(STREAM, &json!({ "permissions": { "displays": true } })).await, None);
            rig.line("down 65").await;
            assert_eq!(rig.stream.access(STREAM, &grant("user", false)).await, None);
            rig.allow(|a| a.input = false);
            assert_eq!(rig.stream.narrowed().await, None);
            rig.line("down 66").await;
            assert_eq!(rig.shown().unwrap().0, "view");
            rig.allow(|a| a.input = true);
            assert_eq!(rig.stream.access(STREAM, &grant("user", false)).await, None);
            let engines = rig.engines().await;
            assert_eq!(engines.iter().map(|e| e.split(' ').next().unwrap()).collect::<Vec<_>>(), ["user", "user", "view", "user"]);
            assert!(engines[0].ends_with("down 17, up 17") && !engines.concat().contains("down 6"), "{engines:?}");
        }).await;
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_display_change_probes_again_and_survives_one_more_failure() {
        with_stream(KEEPS, async |mut rig| {
            assert_eq!(rig.stream.start(STREAM, &grant("user", false), true).await, None);
            while !rig.dir.path().join("up").exists() { sleep(Duration::from_millis(10)).await; }
            std::fs::write(rig.dir.path().join("die"), "").unwrap();
            assert_eq!(rig.stream.displays_changed("another", None).await, None);
            assert_eq!(rig.stream.displays_changed(STREAM, Some("gone".into())).await, None);
            // The first engine's end is old news, and the second's starts a third.
            let recovered = tokio::time::timeout(Duration::from_secs(4), rig.heard()).await;
            assert!(recovered.is_err(), "the dashboard hears nothing of it: {recovered:?}");
            assert_eq!(rig.shown().unwrap().0, "user");
            assert_eq!(rig.engines().await, ["user display 0 sound 1 mute 0", "user", "user display -1 sound 1 mute 0, wheel 1"]);
        }).await;
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_change_that_leaves_no_engine_ends_the_stream() {
        for change in ["start", "access", "narrowed", "displays"] {
            with_stream(KEEPS, async |mut rig| {
                let missing = || ENGINE.with(|e| *e.borrow_mut() = Some("missing.exe".into()));
                if change == "start" { missing(); }
                let started = rig.stream.start(STREAM, &grant("user", false), true).await;
                missing();
                let ended = match change {
                    "access" => rig.stream.access(STREAM, &grant("view", false)).await,
                    "narrowed" => { rig.allow(|a| a.input = false); rig.stream.narrowed().await }
                    "displays" => rig.stream.displays_changed(STREAM, None).await,
                    _ => started,
                };
                assert_eq!(ended, Some(super::ended(STREAM)), "{change}");
                assert!(rig.shown().is_none() && rig.stream.engine.is_none(), "{change}");
                assert!(rig.state.lock().unwrap().engine_problem.is_some(), "{change}");
                rig.line("down 65").await;
                assert_eq!((rig.stream.settle(), rig.stream.end()), (None, None), "{change}");
            }).await;
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn an_answer_starts_one_stream_and_bounds_it() {
        with_stream(KEEPS, async |mut rig| {
            rig.state.lock().unwrap().policy.ask_first = true;
            let request = { let mut r = grant("full", true); r["clipboard"] = json!(true); r };
            assert_eq!(rig.stream.start(STREAM, &request, true).await, Some(ended(STREAM)), "nobody was asked");
            assert_eq!(rig.stream.ask(STREAM, &request).await, (None, None));
            crate::consent::consent_answer(STREAM.into(), true, false, false).unwrap();
            assert_eq!(rig.heard().await, consent_reply(STREAM, Some(Permissions { clipboard: false, elevated: false, ..Permissions::ALL })));
            assert_eq!(rig.stream.start(STREAM, &request, false).await, Some(ended(STREAM)), "connections are off");
            assert_eq!(rig.stream.start(STREAM, &request, true).await, None);
            let chosen = Permissions { clipboard: false, elevated: false, ..Permissions::ALL };
            assert_eq!(rig.shown(), Some(("user".into(), chosen)));
            // Another start is refused and touches nothing. A later change stays within the answer.
            assert_eq!(rig.stream.start(&"e".repeat(32), &request, true).await, Some(ended(&"e".repeat(32))));
            assert_eq!(rig.stream.access(STREAM, &request).await, None);
            assert_eq!(rig.shown(), Some(("user".into(), chosen)));
            // It ended, and the answer with it.
            rig.stream.stop(STREAM, false);
            assert_eq!(rig.stream.start(STREAM, &request, true).await, Some(ended(STREAM)));
            // The dashboard withdraws a request: the prompt goes, and nothing may start.
            assert_eq!(rig.stream.ask(STREAM, &request).await, (None, None));
            assert_eq!(rig.stream.ask(&"f".repeat(32), &request).await.1, Some(consent_reply(&"f".repeat(32), None)), "one at a time");
            rig.stream.stop(STREAM, false);
            assert_eq!(crate::consent::consent_status(), None);
        }).await;
    }

    #[cfg(windows)]
    fn grant_that_waits(access: &str) -> Value {
        let mut data = grant(access, false);
        data["waitLocked"] = json!(true);
        data
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_stream_waits_while_the_computer_is_locked() {
        with_stream(KEEPS, async |mut rig| {
            rig.desktop.show(Look::Secure(Reason::Locked));
            let locked = Some(secure_desktop_message(Some(Reason::Locked)));
            assert_eq!(rig.stream.start(STREAM, &grant_that_waits("user"), true).await, locked, "said at once");
            assert!(rig.stream.engine.is_none() && !rig.dir.path().join("log.txt").exists());
            assert_eq!(rig.shown().unwrap().0, "user", "someone is connected, and the window says so");
            assert!(rig.state.lock().unwrap().engine_problem.is_none());
            assert_eq!(rig.stream.settle(), None);
            // It is the running stream: another isn't started, and nothing typed is kept for later.
            let other = "e".repeat(32);
            assert_eq!(rig.stream.start(&other, &grant_that_waits("user"), true).await, Some(ended(&other)));
            rig.line("down 65").await;
            // What it may do still follows both sides, without an engine.
            assert_eq!(rig.stream.access(STREAM, &grant("view", false)).await, None);
            assert_eq!(rig.stream.access(STREAM, &grant("user", false)).await, None);
            rig.allow(|a| a.audio = false);
            assert_eq!(rig.stream.narrowed().await, None);
            assert!(rig.stream.engine.is_none() && !rig.dir.path().join("log.txt").exists());
            rig.desktop.show(Look::Default);
            assert_eq!(rig.heard().await, secure_desktop_message(None));
            assert_eq!(rig.engines().await, ["user display 0 sound 0 mute 0, wheel 1"]);
        }).await;
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn an_engine_that_ends_with_the_lock_comes_back_after_it() {
        with_stream(KEEPS, async |mut rig| {
            assert_eq!(rig.stream.start(STREAM, &grant_that_waits("user"), true).await, None);
            rig.line("down 17").await;
            rig.stream.tune(STREAM, &json!({ "kbps": 6000, "fps": 30, "scale": 50 })).await;
            // The engine notices the lock before this app does.
            rig.desktop.show(Look::Secure(Reason::Locked));
            rig.stream.engine.as_mut().unwrap().give_up();
            assert_eq!(rig.heard().await, secure_desktop_message(Some(Reason::Locked)), "it doesn't end");
            while rig.stream.engine.is_some() {
                let event = rig.stream.next().await;
                assert_eq!(rig.stream.on(event).await, None);
            }
            assert!(rig.shown().is_some());
            rig.desktop.show(Look::Default);
            assert_eq!(rig.heard().await, secure_desktop_message(None));
            assert_eq!(rig.engines().await.last().unwrap(), "user display 0 sound 1 mute 0, adapt 6000 30 50, wheel 1");
        }).await;
    }

    /// Whether the dashboard gets a packet of this kind that the engine wrote now.
    #[cfg(windows)]
    async fn passes(rig: &mut Rig, kind: u8) -> bool {
        let mut packet = vec![0; 18];
        packet[16] = kind;
        let generation = rig.stream.engine.as_ref().unwrap().generation.clone();
        match rig.stream.on(Event::Engine((generation, Ok(packet.clone())))).await {
            Some(message) => { assert_eq!(message, Message::binary(packet)); true }
            None => false,
        }
    }

    /// An Administrative engine goes on while the computer is locked, and sees the clock of the lock screen.
    #[cfg(windows)]
    #[tokio::test]
    async fn no_picture_of_the_lock_screen_leaves_this_computer() {
        for data in [grant("full", true), { let mut d = grant("full", true); d["waitLocked"] = json!(true); d }] {
            with_stream(KEEPS, async |mut rig| {
                assert_eq!(rig.stream.start(STREAM, &data, true).await, None);
                assert!(passes(&mut rig, 1).await && passes(&mut rig, 2).await && passes(&mut rig, 3).await);
                // A prompt changes nothing.
                rig.desktop.show(Look::Secure(Reason::Uac));
                assert!(passes(&mut rig, 2).await);
                // The packet comes before any look at the desktop.
                rig.desktop.show(Look::Secure(Reason::Locked));
                for kind in [1, 2, 3] { assert!(!passes(&mut rig, kind).await, "{kind}"); }
                assert!(passes(&mut rig, 5).await, "statistics show nothing");
                assert_eq!(rig.heard().await, secure_desktop_message(Some(Reason::Locked)));
                rig.stream.keyframe(STREAM).await;
                assert!(rig.stream.engine.is_some() && !passes(&mut rig, 1).await);
                rig.desktop.show(Look::Default);
                assert_eq!(rig.heard().await, secure_desktop_message(None));
                assert!(!passes(&mut rig, 1).await, "captured before the unlock");
                let _ = tokio::time::timeout(Duration::from_millis(900), rig.heard()).await;
                assert!(!passes(&mut rig, 2).await, "nobody could decode it");
                assert!(passes(&mut rig, 1).await && passes(&mut rig, 2).await && passes(&mut rig, 3).await);
                assert_eq!(rig.engines().await, ["full display 0 sound 1 mute 1, keyframe, wheel 1"], "asked for once, after the unlock");
            }).await;
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn an_engine_replaced_while_locked_keeps_its_pictures_here() {
        with_stream(KEEPS, async |mut rig| {
            assert_eq!(rig.stream.start(STREAM, &grant("full", true), true).await, None);
            rig.desktop.show(Look::Secure(Reason::Locked));
            assert_eq!(rig.stream.access(STREAM, &grant("view", false)).await, None);
            rig.desktop.show(Look::Default);
            assert!(!passes(&mut rig, 1).await, "captured while it was locked");
        }).await;
    }

    /// Turning on the displays takes seconds. Everything else goes on meanwhile.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_stream_waits_for_the_displays_without_holding_anything_up() {
        for how in ["awake", "locked", "stop", "end"] {
            with_stream(KEEPS, async |mut rig| {
                let (awake, wakes) = oneshot::channel();
                crate::awake::WAKES.set(Some(wakes));
                assert_eq!(rig.stream.start(STREAM, &grant_that_waits("user"), true).await, None);
                assert!(rig.stream.engine.is_none() && rig.shown().is_some(), "someone is connected");
                // Nothing but the displays starts it: no look, and no change of its limits.
                assert_eq!(rig.stream.on(Event::Look).await, None);
                rig.allow(|a| a.audio = false);
                assert_eq!(rig.stream.narrowed().await, None);
                assert_eq!(rig.stream.displays_changed(STREAM, None).await, None);
                assert!(rig.stream.engine.is_none() && !rig.dir.path().join("log.txt").exists());
                match how {
                    "stop" => rig.stream.stop(STREAM, false),
                    "end" => assert_eq!(rig.stream.end(), Some(ended(STREAM))),
                    _ => {
                        if how == "locked" { rig.desktop.show(Look::Secure(Reason::Locked)); }
                        awake.send(true).unwrap();
                        loop {
                            let event = rig.stream.next().await;
                            let done = matches!(event, Event::Awake(true));
                            rig.stream.on(event).await;
                            if done { break; }
                        }
                        assert!(rig.stream.recovering.is_some() && rig.stream.waking.is_none());
                        assert_eq!(rig.stream.engine.is_some(), how == "awake");
                        if how == "locked" {
                            rig.desktop.show(Look::Default);
                            while rig.stream.engine.is_none() { rig.stream.on(Event::Look).await; }
                        }
                        assert_eq!(rig.engines().await, ["user display 0 sound 0 mute 0, wheel 1"]);
                        return;
                    }
                }
                rig.stream.settle();
                assert!(awake.is_closed() && rig.stream.current().is_none(), "{how}: the wait stops");
            }).await;
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_waiting_stream_ends_like_any_other() {
        for how in ["stop", "end", "engine", "older dashboard"] {
            with_stream(KEEPS, async |mut rig| {
                rig.desktop.show(Look::Secure(Reason::Locked));
                if how == "older dashboard" {
                    // It has no way to show a stream without a picture, so everything stays as it was.
                    assert_eq!(rig.stream.start(STREAM, &grant("user", false), true).await, None);
                    assert!(rig.stream.engine.is_some() && rig.stream.parked.is_none());
                    return;
                }
                rig.stream.start(STREAM, &grant_that_waits("user"), true).await;
                match how {
                    "stop" => rig.stream.stop(STREAM, false),
                    "end" => assert_eq!(rig.stream.end(), Some(ended(STREAM))),
                    _ => {
                        ENGINE.with(|e| *e.borrow_mut() = Some("missing.exe".into()));
                        rig.desktop.show(Look::Default);
                        assert_eq!(rig.heard().await, ended(STREAM));
                        assert!(rig.shown().is_none() && rig.state.lock().unwrap().engine_problem.is_some());
                    }
                }
                assert!(rig.stream.current().is_none(), "{how}");
                assert_eq!(rig.stream.settle(), (how != "engine").then(|| secure_desktop_message(None)), "{how}");
                assert!(rig.stream.settle().is_none() && rig.stream.viewing.is_none(), "{how}");
            }).await;
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn an_engine_that_takes_no_release_ends_the_stream() {
        for screen in [false, true] {
            with_stream(":read\r\n@set /p line=\r\n@goto read\r\n", async |mut rig| {
                assert_eq!(rig.stream.start(STREAM, &grant("user", false), true).await, None);
                rig.line("down 17").await;
                rig.stream.engine.as_mut().unwrap().give_up();
                assert!(rig.stream.frames.recv().await.unwrap().1.is_err(), "it exited");
                if screen {
                    rig.desktop.show(Look::Secure(Reason::Uac));
                    assert_eq!(rig.stream.on(Event::Look).await, Some(ended(STREAM)));
                } else {
                    rig.state.lock().unwrap().policy.ask_first = true;
                    let joining = "f".repeat(32);
                    let heard = rig.stream.ask(&joining, &json!({ "join": true, "access": "view", "viewer": "Bo" })).await;
                    assert_eq!(heard, (Some(ended(STREAM)), Some(consent_reply(&joining, None))), "nobody is asked");
                    assert_eq!(crate::consent::consent_status(), None);
                }
                assert!(rig.shown().is_none() && rig.stream.engine.is_none() && rig.state.lock().unwrap().engine_problem.is_some());
            }).await;
        }
    }
}
