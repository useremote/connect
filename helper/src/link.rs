//! The authenticated conversation with the server, and what it may make the desktop do. No Windows calls here.
//!
//! The server asks with a clear challenge. The helper answers with an encrypted hello that carries a fresh context.
//! Only the server's ping in that context activates it, and it must repeat: without one for ALIVE_MS everything the
//! link allowed ends. A ping also says whether an Administrative session is running, which is the lease its input
//! needs. The relay in between can delay or drop records, never read, forge or repeat them.
//!
//! The lock screen is separate. Only while an administrator of this computer allows it does the helper tell the server
//! about it, and only a server that knows it asks for it (docs/uac-internals.md).

use crate::{
    action::{Action, Held},
    channel::{Channel, Context, Error, Peer, random},
};

pub const CHALLENGE: &[u8; 4] = b"RUH1";
/// Asks for the helper's public key, in the clear: it is no secret. The enrollment code proves which key it is.
pub const KEY: &[u8; 4] = b"RUK1";

pub const HELLO: u8 = 1;
pub const PING: u8 = 2;
pub const PONG: u8 = 3;
pub const ANSWER: u8 = 4;
pub const INPUT: u8 = 5;
pub const PROMPT: u8 = 6;
pub const CLOSED: u8 = 7;
pub const REFUSED: u8 = 8;
pub const LOCK: u8 = 9;
pub const SEEN: u8 = 10;

/// In a refusal of no prompt at all, which older servers skip: whether the lock screen may be used, in the lowest bit.
pub const LOCK_NOTICE: u8 = 0x80;
/// A ping with a lease from a server that shows the lock screen. Older helpers know only 0 and 1.
pub const LOCK_PING: u8 = 3;

/// How long a prompt can be answered from elsewhere.
pub const PROMPT_MS: u64 = 120_000;
/// How long each record counts, and how long the link and its lease outlive the last ping.
pub const ALIVE_MS: u64 = 5_000;
const RELEASE_RETRY_MS: u64 = 100;
/// Leaves room in one record for the fields around it.
pub const MAX_PICTURE: usize = crate::channel::MAX_PAYLOAD - 64;

/// The live prompt process and its window. A new prompt is a new process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub pid: u32,
    pub creation_time: u64,
    pub window: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It asks for a password, or its layout isn't known: only an Administrative session can answer.
    Other = 0,
    /// Yes and No, both identified.
    Consent = 1,
}

/// What became of an answer, from the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    Yes,
    No,
    /// Nothing was pressed: the prompt changed, asks for a password or has a layout that isn't known.
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Opened {
        target: Target,
        kind: Kind,
        picture: Vec<u8>,
    },
    Picture {
        target: Target,
        picture: Vec<u8>,
    },
    Answered {
        target: Target,
        pressed: Pressed,
    },
    Closed {
        target: Target,
    },
    /// The computer is locked, and this is what its screen shows.
    Locked {
        picture: Vec<u8>,
    },
    /// Unlocked, or the lock screen can't be shown any more.
    LockOver,
}

/// The real desktop. Every call checks what is on screen again right before it acts.
pub trait Desktop {
    fn event(&mut self) -> Option<Event>;
    /// Presses Yes or No on this prompt. The outcome arrives as an event.
    fn answer(&mut self, target: Target, approve: bool);
    /// One event for this prompt, or with None for the ordinary desktop on this display.
    fn input(&mut self, target: Option<Target>, display: Option<u8>, action: Action);
    /// Whether someone watches, so the picture should follow the prompt.
    fn live(&mut self, on: bool);
    /// Lets go of whatever of these is still down. False when the ordinary desktop couldn't take that yet.
    fn release(&mut self, held: &[Action]) -> bool;
    /// Whether an administrator of this computer allows the lock screen to be used from elsewhere.
    fn lock_allowed(&mut self) -> bool;
    /// Whether to show the lock screen while the computer is locked. Turned off, whatever it holds down is let go.
    fn watch_lock(&mut self, on: bool);
    /// One event for the lock screen that is shown, of no use once the lease ends in this many milliseconds.
    fn lock_input(&mut self, action: Action, lease_ms: u64);
}

struct Prompt {
    id: Context,
    target: Target,
    kind: Kind,
    picture: Vec<u8>,
    expires: u64,
    answered: bool,
}

/// One time the computer is locked. Input names it, so nothing typed for it can reach what comes after.
struct Lock {
    id: Context,
    /// A picture left and the server hasn't said it arrived, so a slow connection never queues old ones.
    sent: bool,
    /// The newest picture that waits for that.
    next: Option<Vec<u8>>,
}

pub struct Link<'a, D> {
    peer: &'a Peer,
    public_key: [u8; 32],
    pub desktop: D,
    /// The context of the last hello, and until when its first ping may come.
    pending: Option<(u64, Channel<'a>)>,
    active: Option<Channel<'a>>,
    alive_until: u64,
    lease_until: u64,
    live: bool,
    prompt: Option<Prompt>,
    /// The server asked for the lock screen in its last ping.
    lock_wanted: bool,
    /// The lock screen may be shown and used now: lease, server and this computer's setting agree.
    lock_on: bool,
    lock_told: bool,
    lock: Option<Lock>,
    held: Held,
    /// Releases the ordinary desktop hasn't confirmed: it may have been covered by a prompt or the lock screen.
    letting_go: Vec<Action>,
    release_at: Option<u64>,
}

type Frames = Vec<Vec<u8>>;

impl<'a, D: Desktop> Link<'a, D> {
    pub fn new(peer: &'a Peer, public_key: [u8; 32], desktop: D) -> Self {
        Self {
            peer,
            public_key,
            desktop,
            pending: None,
            active: None,
            alive_until: 0,
            lease_until: 0,
            live: false,
            prompt: None,
            lock_wanted: false,
            lock_on: false,
            lock_told: false,
            lock: None,
            held: Held::default(),
            letting_go: Vec::new(),
            release_at: None,
        }
    }

    /// Whether an Administrative session holds the lease, so the caller should poll quickly.
    pub fn leased(&self) -> bool {
        self.live
    }

    /// One record from the relay. An error means the connection is of no use any more: reset and disconnect.
    pub fn receive(&mut self, record: &[u8], now: u64) -> Result<Frames, Error> {
        if record == KEY {
            return Ok(vec![[KEY.as_slice(), &self.public_key].concat()]);
        }
        if let Some(challenge) = record.strip_prefix(CHALLENGE) {
            let challenge: Context = challenge.try_into().map_err(|_| Error::Size)?;
            self.reset(now);
            let deadline = now.checked_add(ALIVE_MS).ok_or(Error::Expired)?;
            let control: Context = random()?;
            let hello = [&[HELLO][..], &control, &now.to_be_bytes()].concat();
            let hello = self
                .peer
                .context(challenge, deadline)
                .seal(&hello, deadline)?;
            self.pending = Some((deadline, self.peer.context(control, u64::MAX)));
            return Ok(vec![hello]);
        }
        let fresh = self.active.is_none();
        let channel = match (&mut self.active, &mut self.pending) {
            (Some(channel), _) => channel,
            (None, Some((deadline, channel))) if now < *deadline => channel,
            _ => return Err(Error::Context),
        };
        let message = channel.open(record, now)?;
        let (op, body) = message.split_first().ok_or(Error::Size)?;
        match (*op, body) {
            (PING, [lease @ (0 | 1 | LOCK_PING)]) => {
                if fresh {
                    self.active = self.pending.take().map(|(_, channel)| channel);
                }
                self.alive_until = now + ALIVE_MS;
                self.lease_until = if *lease == 0 { 0 } else { self.alive_until };
                self.lock_wanted = *lease == LOCK_PING;
                self.follow_lease(now);
                let pong = [&[PONG][..], &now.to_be_bytes()].concat();
                let mut frames = vec![self.seal(&pong, now)?];
                frames.extend(self.follow_lock(now)?);
                if fresh && self.prompt.is_some() {
                    frames.push(self.prompt_message(now)?);
                }
                Ok(frames)
            }
            _ if fresh => Err(Error::Context),
            (ANSWER, body) => match split_id(body)? {
                (id, [approve @ (0 | 1)]) => self.answer(id, *approve == 1, now),
                _ => Err(Error::Size),
            },
            (INPUT, body) => match split_id(body)? {
                (id, [display, line @ ..]) => {
                    let line = std::str::from_utf8(line).map_err(|_| Error::Size)?;
                    let action = Action::parse(line).ok_or(Error::Size)?;
                    self.input(id, (*display != u8::MAX).then_some(*display), action, now);
                    Ok(vec![])
                }
                _ => Err(Error::Size),
            },
            (SEEN, body) => match split_id(body)? {
                (id, []) => self.seen(id, now),
                _ => Err(Error::Size),
            },
            _ => Err(Error::Context),
        }
    }

    /// Everything that happens by itself: events from the desktop, deadlines, and keys still to let go.
    pub fn tick(&mut self, now: u64) -> Result<Frames, Error> {
        let mut frames = vec![];
        while let Some(event) = self.desktop.event() {
            frames.extend(self.event(event, now)?);
        }
        if self.active.is_some() && now >= self.alive_until {
            self.reset(now);
        }
        self.follow_lease(now);
        frames.extend(self.follow_lock(now)?);
        if self.prompt.as_ref().is_some_and(|p| now >= p.expires) {
            frames.extend(self.close(3, now)?);
        }
        if self.release_at.is_some_and(|at| now >= at) {
            self.finish_release(now);
        }
        Ok(frames)
    }

    /// The relay is gone: nothing the old link allowed stands.
    pub fn reset(&mut self, now: u64) {
        self.pending = None;
        self.active = None;
        self.alive_until = 0;
        self.lease_until = 0;
        self.lock_wanted = false;
        self.lock_told = false;
        self.follow_lease(now);
    }

    fn follow_lease(&mut self, now: u64) {
        let live = now < self.lease_until;
        let lock_on = live && self.lock_wanted && self.desktop.lock_allowed();
        if self.lock_on != lock_on {
            self.lock_on = lock_on;
            self.desktop.watch_lock(lock_on);
            if !lock_on && self.lock.is_some() {
                self.release(now);
            }
        }
        if self.live != live {
            self.live = live;
            self.desktop.live(live);
            if !live {
                self.release(now);
            }
        }
    }

    /// Tells the server what this computer allows, and that a lock screen it may not use any more is over.
    fn follow_lock(&mut self, now: u64) -> Result<Frames, Error> {
        let mut frames = vec![];
        if !self.lock_on {
            frames.extend(self.close_lock(now)?);
        }
        let allowed = self.desktop.lock_allowed();
        if self.active.is_some() && self.lock_told != allowed {
            self.lock_told = allowed;
            let notice = LOCK_NOTICE | u8::from(allowed);
            frames.push(self.seal_id(REFUSED, Context::default(), notice, now)?);
        }
        Ok(frames)
    }

    fn locked(&mut self, picture: Vec<u8>, now: u64) -> Result<Frames, Error> {
        if !self.lock_on || picture.is_empty() || picture.len() > MAX_PICTURE {
            return Ok(vec![]);
        }
        let mut frames = vec![];
        if self.lock.is_none() {
            // Whatever was held belongs to the screen before.
            frames.extend(self.close(0, now)?);
            self.release(now);
            self.lock = Some(Lock {
                id: random()?,
                sent: false,
                next: None,
            });
        }
        self.lock.as_mut().unwrap().next = Some(picture);
        frames.extend(self.lock_message(now)?);
        Ok(frames)
    }

    fn seen(&mut self, id: Context, now: u64) -> Result<Frames, Error> {
        match &mut self.lock {
            Some(lock) if lock.id == id => lock.sent = false,
            _ => return Ok(vec![]),
        }
        self.lock_message(now)
    }

    fn lock_message(&mut self, now: u64) -> Result<Frames, Error> {
        let Some(lock) = self.lock.as_mut().filter(|lock| !lock.sent) else {
            return Ok(vec![]);
        };
        let Some(picture) = lock.next.take() else {
            return Ok(vec![]);
        };
        lock.sent = true;
        let message = [&[LOCK][..], &lock.id, &picture].concat();
        Ok(vec![self.seal(&message, now)?])
    }

    fn close_lock(&mut self, now: u64) -> Result<Frames, Error> {
        match self.lock.take() {
            Some(lock) if self.active.is_some() => {
                Ok(vec![self.seal_id(CLOSED, lock.id, 0, now)?])
            }
            _ => Ok(vec![]),
        }
    }

    fn release(&mut self, now: u64) {
        for action in self.held.take() {
            self.let_go(action);
        }
        self.finish_release(now);
    }

    fn let_go(&mut self, action: Action) {
        if !self.letting_go.contains(&action) {
            self.letting_go.push(action);
        }
    }

    fn finish_release(&mut self, now: u64) {
        self.release_at = None;
        if self.letting_go.is_empty() {
            return;
        }
        if self.desktop.release(&self.letting_go) {
            self.letting_go.clear();
        } else {
            self.release_at = Some(now + RELEASE_RETRY_MS);
        }
    }

    fn answer(&mut self, id: Context, approve: bool, now: u64) -> Result<Frames, Error> {
        let waiting = self
            .prompt
            .as_mut()
            .filter(|p| p.id == id && !p.answered && now < p.expires);
        let Some(prompt) = waiting else {
            return Ok(vec![self.seal_id(REFUSED, id, 0, now)?]);
        };
        if prompt.kind != Kind::Consent {
            return Ok(vec![self.seal_id(REFUSED, id, 1, now)?]);
        }
        prompt.answered = true;
        let target = prompt.target;
        self.desktop.answer(target, approve);
        Ok(vec![])
    }

    /// Input that doesn't fit what is on screen is dropped: it may have been on its way when the screen changed.
    fn input(&mut self, id: Context, display: Option<u8>, action: Action, now: u64) {
        if now >= self.lease_until {
            return;
        }
        if let Some(lock) = &self.lock {
            // Asked again here, since the setting may have been turned off since the last ping.
            let allowed = self.lock_on && lock.id == id && self.desktop.lock_allowed();
            if !allowed || matches!(action, Action::Relative(..)) {
                return;
            }
        }
        let target = match &self.prompt {
            _ if self.lock.is_some() => None,
            None if id == Context::default() => None,
            Some(p)
                if p.id == id && now < p.expires && !matches!(action, Action::Relative(..)) =>
            {
                Some(p.target)
            }
            _ => return,
        };
        if action.is_release() {
            // A release belongs to the press before it. The screen can change under it, as Win+L and Enter on a prompt
            // do, so it stands until the ordinary desktop confirms that nothing is down.
            if self.held.releases().contains(&action) {
                self.held.track(action);
                self.let_go(action);
                self.finish_release(now);
            }
            return;
        }
        self.held.track(action);
        // Pressed again: an earlier release must not end this press.
        let held = self.held.releases();
        self.letting_go.retain(|release| !held.contains(release));
        if self.lock.is_some() {
            self.desktop.lock_input(action, self.lease_until - now);
        } else {
            self.desktop.input(target, display, action);
        }
    }

    fn event(&mut self, event: Event, now: u64) -> Result<Frames, Error> {
        let known = self.prompt.as_ref().map(|p| p.target);
        match event {
            Event::Opened {
                target,
                kind,
                mut picture,
            } => {
                let mut frames = self.close(0, now)?;
                frames.extend(self.close_lock(now)?);
                self.release(now);
                if picture.len() > MAX_PICTURE {
                    picture.clear();
                }
                self.prompt = Some(Prompt {
                    id: random()?,
                    target,
                    kind,
                    picture,
                    expires: now + PROMPT_MS,
                    answered: false,
                });
                if self.active.is_some() {
                    frames.push(self.prompt_message(now)?);
                }
                Ok(frames)
            }
            Event::Picture { target, picture }
                if known == Some(target) && picture.len() <= MAX_PICTURE =>
            {
                self.prompt.as_mut().unwrap().picture = picture;
                match self.active {
                    Some(_) => Ok(vec![self.prompt_message(now)?]),
                    None => Ok(vec![]),
                }
            }
            Event::Answered { target, pressed } if known == Some(target) => match pressed {
                Pressed::Yes => self.close(1, now),
                Pressed::No => self.close(2, now),
                Pressed::Nothing => {
                    // Asked again it would do no better: from here only an Administrative session can answer.
                    let prompt = self.prompt.as_mut().unwrap();
                    prompt.kind = Kind::Other;
                    let id = prompt.id;
                    match self.active {
                        Some(_) => Ok(vec![self.seal_id(REFUSED, id, 1, now)?]),
                        None => Ok(vec![]),
                    }
                }
            },
            Event::Closed { target } if known == Some(target) => {
                self.release(now);
                self.close(0, now)
            }
            Event::Locked { picture } => self.locked(picture, now),
            Event::LockOver if self.lock.is_some() => {
                self.release(now);
                self.close_lock(now)
            }
            _ => Ok(vec![]),
        }
    }

    /// The prompt is over: 0 gone, 1 Yes pressed, 2 No pressed, 3 out of time.
    fn close(&mut self, result: u8, now: u64) -> Result<Frames, Error> {
        match self.prompt.take() {
            Some(prompt) if self.active.is_some() => {
                Ok(vec![self.seal_id(CLOSED, prompt.id, result, now)?])
            }
            _ => Ok(vec![]),
        }
    }

    fn prompt_message(&mut self, now: u64) -> Result<Vec<u8>, Error> {
        let prompt = self.prompt.as_ref().ok_or(Error::Context)?;
        let left = prompt.expires.saturating_sub(now) as u32;
        let message = [
            &[PROMPT][..],
            &prompt.id,
            &[prompt.kind as u8],
            &left.to_be_bytes(),
            &prompt.picture,
        ]
        .concat();
        self.seal(&message, now)
    }

    fn seal_id(&mut self, op: u8, id: Context, value: u8, now: u64) -> Result<Vec<u8>, Error> {
        self.seal(&[&[op][..], &id, &[value]].concat(), now)
    }

    fn seal(&mut self, message: &[u8], now: u64) -> Result<Vec<u8>, Error> {
        self.active
            .as_mut()
            .ok_or(Error::Context)?
            .seal(message, now + ALIVE_MS)
    }
}

fn split_id(body: &[u8]) -> Result<(Context, &[u8]), Error> {
    let (id, rest) = body.split_at_checked(16).ok_or(Error::Size)?;
    Ok((id.try_into().unwrap(), rest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::{Role, public_key};
    use std::collections::VecDeque;

    const TARGET: Target = Target {
        pid: 30,
        creation_time: 10,
        window: 11,
    };
    const DEVICE: [u8; 32] = *b"00112233445566778899aabbccddeeff";
    const DESKTOP: Context = [0; 16];

    #[derive(Default)]
    struct Fake {
        events: VecDeque<Event>,
        answers: Vec<(Target, bool)>,
        input: Vec<(Option<Target>, Option<u8>, Action)>,
        released: Vec<Action>,
        refuse_release: bool,
        allow_lock: bool,
        watching: bool,
        lock_input: Vec<Action>,
    }

    impl Desktop for Fake {
        fn event(&mut self) -> Option<Event> {
            self.events.pop_front()
        }
        fn answer(&mut self, target: Target, approve: bool) {
            self.answers.push((target, approve));
        }
        fn input(&mut self, target: Option<Target>, display: Option<u8>, action: Action) {
            self.input.push((target, display, action));
        }
        fn live(&mut self, _: bool) {}
        fn release(&mut self, held: &[Action]) -> bool {
            if !self.refuse_release {
                self.released.extend_from_slice(held);
            }
            !self.refuse_release
        }
        fn lock_allowed(&mut self) -> bool {
            self.allow_lock
        }
        fn watch_lock(&mut self, on: bool) {
            self.watching = on;
        }
        fn lock_input(&mut self, action: Action, lease_ms: u64) {
            assert!((1..=ALIVE_MS).contains(&lease_ms));
            self.lock_input.push(action);
        }
    }

    fn peers() -> (Peer, Peer) {
        (
            Peer::new(Role::Helper, DEVICE, &[2; 32], public_key(&[3; 32])).unwrap(),
            Peer::new(Role::Server, DEVICE, &[3; 32], public_key(&[2; 32])).unwrap(),
        )
    }

    fn hello(link: &mut Link<Fake>, server: &Peer, challenge: Context, now: u64) -> Context {
        let request = [CHALLENGE.as_slice(), &challenge].concat();
        let reply = link.receive(&request, now).unwrap();
        let hello = server
            .context(challenge, u64::MAX)
            .open(&reply[0], 0)
            .unwrap();
        assert_eq!(hello[0], HELLO);
        assert_eq!(hello[17..], now.to_be_bytes());
        hello[1..17].try_into().unwrap()
    }

    /// The server's side of a running link.
    struct Server<'s>(Channel<'s>);

    impl Server<'_> {
        fn read(&mut self, frames: Vec<Vec<u8>>, now: u64) -> Vec<Vec<u8>> {
            frames
                .iter()
                .map(|f| self.0.open(f, now).unwrap().to_vec())
                .collect()
        }
        fn send(&mut self, link: &mut Link<Fake>, message: Vec<u8>, now: u64) -> Vec<Vec<u8>> {
            let record = self.0.seal(&message, now + 100).unwrap();
            let frames = link.receive(&record, now).unwrap();
            self.read(frames, now)
        }
        fn tick(&mut self, link: &mut Link<Fake>, now: u64) -> Vec<Vec<u8>> {
            let frames = link.tick(now).unwrap();
            self.read(frames, now)
        }
    }

    fn connect<'s>(
        link: &mut Link<Fake>,
        server: &'s Peer,
        lease: u8,
        now: u64,
    ) -> (Server<'s>, Vec<Vec<u8>>) {
        let context = hello(link, server, [9; 16], now);
        let mut server = Server(server.context(context, u64::MAX));
        let mut read = server.send(link, vec![PING, lease], now);
        assert_eq!(read.remove(0), [&[PONG][..], &now.to_be_bytes()].concat());
        (server, read)
    }

    fn opened(target: Target, kind: Kind) -> Event {
        let picture = b"picture".to_vec();
        Event::Opened {
            target,
            kind,
            picture,
        }
    }

    fn prompt_id(message: &[u8]) -> Context {
        assert_eq!((message[0], &message[22..]), (PROMPT, &b"picture"[..]));
        message[1..17].try_into().unwrap()
    }

    fn with_id(op: u8, id: Context, rest: &[u8]) -> Vec<u8> {
        [&[op][..], &id, rest].concat()
    }

    fn line(id: Context, line: &str) -> Vec<u8> {
        with_id(INPUT, id, &[b"\x01", line.as_bytes()].concat())
    }

    #[test]
    fn records_match_the_protocol_folder() {
        let shared: serde_json::Value =
            serde_json::from_str(include_str!("../../protocol/protocol.json")).unwrap();
        let uac = &shared["uac"];
        assert_eq!(uac["challenge"].as_str().unwrap().as_bytes(), CHALLENGE);
        assert_eq!(uac["key"].as_str().unwrap().as_bytes(), KEY);
        assert_eq!(uac["maxPayloadBytes"], crate::channel::MAX_PAYLOAD);
        assert_eq!(uac["maxFrameBytes"], crate::channel::MAX_FRAME);
        let messages = serde_json::json!({
            "hello": HELLO, "ping": PING, "pong": PONG, "answer": ANSWER,
            "input": INPUT, "prompt": PROMPT, "closed": CLOSED, "refused": REFUSED,
            "lock": LOCK, "seen": SEEN,
        });
        assert_eq!(uac["messages"], messages);
        assert_eq!(uac["lockNotice"], LOCK_NOTICE);
        assert_eq!(uac["lockPing"], LOCK_PING);
    }

    #[test]
    fn only_the_paired_server_opens_the_link_and_nothing_can_be_replayed() {
        let (helper, server) = peers();
        let mut link = Link::new(&helper, public_key(&[2; 32]), Fake::default());
        let key = [KEY.as_slice(), &public_key(&[2; 32])].concat();
        assert_eq!(link.receive(KEY, 1).unwrap(), [key]);
        // A relay with keys of its own can't ping, whatever context it guesses.
        let context = hello(&mut link, &server, [9; 16], 1);
        let stranger = Peer::new(Role::Server, DEVICE, &[7; 32], public_key(&[2; 32])).unwrap();
        let forged = stranger
            .context(context, u64::MAX)
            .seal(&[PING, 1], 50)
            .unwrap();
        assert_eq!(link.receive(&forged, 1), Err(Error::Authentication));
        // Nothing but a ping may come first.
        let early = server
            .context(context, u64::MAX)
            .seal(&line(DESKTOP, "down 65"), 50)
            .unwrap();
        assert_eq!(link.receive(&early, 1), Err(Error::Context));

        let (mut channel, _) = connect(&mut link, &server, 1, 100);
        let press = channel.0.seal(&line(DESKTOP, "down 65"), 200).unwrap();
        link.receive(&press, 101).unwrap();
        assert_eq!(link.receive(&press, 101), Err(Error::Sequence));
        assert_eq!(
            link.desktop.input,
            [(None, Some(1), Action::Key(65, true))]
        );
        // Held back by the relay until it no longer counts.
        let late = channel.0.seal(&line(DESKTOP, "down 66"), 200).unwrap();
        assert_eq!(link.receive(&late, 200), Err(Error::Expired));
        // A new link leaves the old one's records worthless.
        let old = channel.0.seal(&[PING, 1], 1000).unwrap();
        connect(&mut link, &server, 1, 300);
        assert_eq!(link.receive(&old, 301), Err(Error::Context));
        // A hello whose ping never came opens nothing later.
        let context = hello(&mut link, &server, [8; 16], 400);
        let late = server
            .context(context, u64::MAX)
            .seal(&[PING, 1], u64::MAX)
            .unwrap();
        assert_eq!(link.receive(&late, 400 + ALIVE_MS), Err(Error::Context));
    }

    #[test]
    fn an_answer_is_bound_to_one_prompt_and_counts_once() {
        let (helper, server) = peers();
        let mut link = Link::new(&helper, [0; 32], Fake::default());
        let (mut channel, _) = connect(&mut link, &server, 0, 1);
        link.desktop.events.push_back(opened(TARGET, Kind::Consent));
        let first = prompt_id(&channel.tick(&mut link, 2)[0]);
        // It closes and another opens in its place: the answer meant for the first does nothing.
        let next = Target { pid: 31, ..TARGET };
        link.desktop.events.extend([
            Event::Closed { target: TARGET },
            opened(next, Kind::Consent),
        ]);
        let read = channel.tick(&mut link, 3);
        assert_eq!(read[0], with_id(CLOSED, first, &[0]));
        let second = prompt_id(&read[1]);
        assert_ne!(first, second);
        let stale = channel.send(&mut link, with_id(ANSWER, first, &[1]), 4);
        assert_eq!(stale, [with_id(REFUSED, first, &[0])]);
        assert!(link.desktop.answers.is_empty());

        assert!(
            channel
                .send(&mut link, with_id(ANSWER, second, &[1]), 5)
                .is_empty()
        );
        let again = channel.send(&mut link, with_id(ANSWER, second, &[0]), 5);
        assert_eq!(again, [with_id(REFUSED, second, &[0])]);
        assert_eq!(link.desktop.answers, [(next, true)]);
        link.desktop.events.push_back(Event::Answered {
            target: next,
            pressed: Pressed::Yes,
        });
        assert_eq!(
            channel.tick(&mut link, 6),
            [with_id(CLOSED, second, &[1])]
        );
    }

    #[test]
    fn a_password_or_an_unknown_layout_is_never_answered() {
        let (helper, server) = peers();
        let mut link = Link::new(&helper, [0; 32], Fake::default());
        link.desktop.events.push_back(opened(TARGET, Kind::Other));
        assert!(link.tick(1).unwrap().is_empty(), "no link yet");
        let (mut channel, read) = connect(&mut link, &server, 0, 2);
        let id = prompt_id(&read[0]);
        for approve in [0, 1] {
            let read = channel.send(&mut link, with_id(ANSWER, id, &[approve]), 3);
            assert_eq!(read, [with_id(REFUSED, id, &[1])]);
        }
        assert!(link.desktop.answers.is_empty());
        // Consent at first sight, but not when the button was to be pressed.
        link.desktop.events.push_back(opened(TARGET, Kind::Consent));
        let id = prompt_id(&channel.tick(&mut link, 4)[1]);
        channel.send(&mut link, with_id(ANSWER, id, &[1]), 5);
        link.desktop.events.push_back(Event::Answered {
            target: TARGET,
            pressed: Pressed::Nothing,
        });
        assert_eq!(channel.tick(&mut link, 6), [with_id(REFUSED, id, &[1])]);
    }

    #[test]
    fn a_prompt_can_be_answered_for_two_minutes() {
        let (helper, server) = peers();
        let mut link = Link::new(&helper, [0; 32], Fake::default());
        let (mut channel, _) = connect(&mut link, &server, 0, 0);
        link.desktop.events.push_back(opened(TARGET, Kind::Consent));
        let id = prompt_id(&channel.tick(&mut link, 0)[0]);
        for now in (0..PROMPT_MS).step_by(4_000) {
            channel.send(&mut link, vec![PING, 0], now);
            assert!(channel.tick(&mut link, now).is_empty());
        }
        channel.send(&mut link, vec![PING, 0], PROMPT_MS);
        let read = channel.send(&mut link, with_id(ANSWER, id, &[1]), PROMPT_MS);
        assert_eq!(read, [with_id(REFUSED, id, &[0])]);
        assert_eq!(
            channel.tick(&mut link, PROMPT_MS),
            [with_id(CLOSED, id, &[3])]
        );
        assert!(link.desktop.answers.is_empty());
    }

    #[test]
    fn input_needs_the_lease_and_the_screen_it_was_meant_for() {
        let (helper, server) = peers();
        let mut link = Link::new(&helper, [0; 32], Fake::default());
        let (mut channel, _) = connect(&mut link, &server, 0, 1);
        channel.send(&mut link, line(DESKTOP, "down 65"), 2);
        assert!(link.desktop.input.is_empty(), "no Administrative session");
        channel.send(&mut link, vec![PING, 1], 3);
        for (id, text) in [(DESKTOP, "down 65"), ([5; 16], "down 66"), (DESKTOP, "up 67")] {
            channel.send(&mut link, line(id, text), 4);
        }
        assert_eq!(
            link.desktop.input,
            [(None, Some(1), Action::Key(65, true))]
        );

        // The prompt opens: the key goes up, and only input for that prompt is taken.
        link.desktop.input.clear();
        link.desktop.events.push_back(opened(TARGET, Kind::Other));
        let id = prompt_id(&channel.tick(&mut link, 5)[0]);
        assert_eq!(link.desktop.released, [Action::Key(65, false)]);
        for (id, text) in [
            (DESKTOP, "down 65"),
            (id, "relative 1 1"),
            (id, "down 80"),
            (id, "press 1"),
        ] {
            channel.send(&mut link, line(id, text), 6);
        }
        assert_eq!(
            link.desktop.input,
            [
                (Some(TARGET), Some(1), Action::Key(80, true)),
                (Some(TARGET), Some(1), Action::Button(1, true))
            ]
        );

        // The session ends. The secure desktop takes no release, so it is tried again until something does.
        link.desktop.refuse_release = true;
        channel.send(&mut link, vec![PING, 0], 7);
        channel.send(&mut link, line(id, "down 81"), 8);
        assert_eq!(link.desktop.input.len(), 2);
        link.desktop.refuse_release = false;
        link.desktop.released.clear();
        for now in [8 + RELEASE_RETRY_MS, 300] {
            channel.tick(&mut link, now);
            assert_eq!(
                link.desktop.released,
                [Action::Key(80, false), Action::Button(1, false)]
            );
        }
    }

    #[test]
    fn a_release_the_screen_changed_under_is_not_lost() {
        let (helper, server) = peers();
        let mut link = Link::new(&helper, [0; 32], Fake::default());
        let (mut channel, _) = connect(&mut link, &server, 1, 1);
        // Win+L: the computer locks before the keys come up.
        channel.send(&mut link, line(DESKTOP, "down 91"), 2);
        link.desktop.refuse_release = true;
        channel.send(&mut link, line(DESKTOP, "up 91"), 3);
        assert!(link.desktop.released.is_empty());
        link.desktop.refuse_release = false;
        channel.tick(&mut link, 3 + RELEASE_RETRY_MS);
        assert_eq!(link.desktop.released, [Action::Key(91, false)]);

        // Alt+Y closes the prompt before the keys come up. Shift, pressed meanwhile, stays down.
        link.desktop.released.clear();
        link.desktop.events.push_back(opened(TARGET, Kind::Other));
        let id = prompt_id(&channel.tick(&mut link, 200)[0]);
        link.desktop.refuse_release = true;
        for text in ["down 18", "up 18", "down 16"] {
            channel.send(&mut link, line(id, text), 201);
        }
        link.desktop.refuse_release = false;
        channel.tick(&mut link, 201 + RELEASE_RETRY_MS);
        assert_eq!(link.desktop.released, [Action::Key(18, false)]);
        link.desktop.events.push_back(Event::Closed { target: TARGET });
        channel.tick(&mut link, 400);
        assert_eq!(link.desktop.released[1..], [Action::Key(16, false)]);
    }

    #[test]
    fn silence_ends_the_lease_and_the_link() {
        let (helper, server) = peers();
        let mut link = Link::new(&helper, [0; 32], Fake::default());
        let (mut channel, _) = connect(&mut link, &server, 1, 1);
        channel.send(&mut link, line(DESKTOP, "press 1"), 2);
        link.tick(ALIVE_MS).unwrap();
        assert!(link.leased());
        link.tick(1 + ALIVE_MS).unwrap();
        assert!(!link.leased());
        assert_eq!(link.desktop.released, [Action::Button(1, false)]);
        let late = channel.0.seal(&[PING, 1], u64::MAX).unwrap();
        assert_eq!(link.receive(&late, 2 + ALIVE_MS), Err(Error::Context));
    }

    fn locked(picture: &[u8]) -> Event {
        Event::Locked {
            picture: picture.to_vec(),
        }
    }

    fn lock_id(message: &[u8], picture: &[u8]) -> Context {
        assert_eq!((message[0], &message[17..]), (LOCK, picture));
        message[1..17].try_into().unwrap()
    }

    fn notice(on: u8) -> Vec<u8> {
        with_id(REFUSED, DESKTOP, &[LOCK_NOTICE | on])
    }

    /// A link that shows the lock screen, and the id of that.
    fn lock_screen<'s>(link: &mut Link<Fake>, server: &'s Peer) -> (Server<'s>, Context) {
        link.desktop.allow_lock = true;
        let (mut channel, read) = connect(link, server, LOCK_PING, 1);
        assert_eq!(read, [notice(1)]);
        link.desktop.events.push_back(locked(b"one"));
        let id = lock_id(&channel.tick(link, 2)[0], b"one");
        (channel, id)
    }

    #[test]
    fn the_lock_screen_needs_the_setting_the_lease_and_a_server_that_knows_it() {
        let (helper, server) = peers();
        for (allowed, ping, shown) in [
            (false, LOCK_PING, false),
            (true, 0, false),
            (true, 1, false),
            (true, LOCK_PING, true),
        ] {
            let mut link = Link::new(&helper, [0; 32], Fake::default());
            link.desktop.allow_lock = allowed;
            let (mut channel, read) = connect(&mut link, &server, ping, 1);
            // A computer that doesn't allow it says nothing at all, like a helper that never heard of it.
            assert_eq!(read, if allowed { vec![notice(1)] } else { vec![] });
            assert_eq!(link.desktop.watching, shown, "{allowed} {ping}");
            link.desktop.events.push_back(locked(b"one"));
            let read = channel.tick(&mut link, 2);
            assert_eq!(read.len(), usize::from(shown), "{allowed} {ping}");
            channel.send(&mut link, line([7; 16], "down 65"), 3);
            assert!(link.desktop.lock_input.is_empty(), "not its id");
        }
        // Without a link nothing is watched and no picture is kept.
        let mut link = Link::new(&helper, [0; 32], Fake::default());
        link.desktop.allow_lock = true;
        link.desktop.events.push_back(locked(b"one"));
        assert!(link.tick(1).unwrap().is_empty());
        assert!(!link.desktop.watching && link.lock.is_none());
    }

    #[test]
    fn only_known_pings_are_accepted() {
        let (helper, server) = peers();
        for ping in [&[PING, 2][..], &[PING, 4], &[PING, 3, 0], &[PING]] {
            let mut link = Link::new(&helper, [0; 32], Fake::default());
            let (mut channel, _) = connect(&mut link, &server, 1, 1);
            let record = channel.0.seal(ping, 100).unwrap();
            assert_eq!(link.receive(&record, 2), Err(Error::Context), "{ping:?}");
        }
    }

    #[test]
    fn lock_screen_input_is_bound_to_one_lock() {
        let (helper, server) = peers();
        let mut link = Link::new(&helper, [0; 32], Fake::default());
        let (mut channel, first) = lock_screen(&mut link, &server);
        for (id, text) in [
            (DESKTOP, "down 65"),
            ([5; 16], "down 66"),
            (first, "relative 1 1"),
            (first, "up 67"),
            (first, "down 49"),
        ] {
            channel.send(&mut link, line(id, text), 3);
        }
        assert_eq!(link.desktop.lock_input, [Action::Key(49, true)]);
        assert!(link.desktop.input.is_empty(), "nothing for the ordinary desktop");

        // The same record again, as a relay could try.
        let press = channel.0.seal(&line(first, "down 50"), 100).unwrap();
        link.receive(&press, 4).unwrap();
        assert_eq!(link.receive(&press, 4), Err(Error::Sequence));
        assert_eq!(link.desktop.lock_input.len(), 2);

        // Unlocked with keys down: they go up, and what was still on its way reaches nothing.
        link.desktop.events.push_back(Event::LockOver);
        assert_eq!(
            channel.tick(&mut link, 5),
            [with_id(CLOSED, first, &[0])]
        );
        assert_eq!(
            link.desktop.released,
            [Action::Key(49, false), Action::Key(50, false)]
        );
        for text in ["down 13", "up 49"] {
            channel.send(&mut link, line(first, text), 6);
        }
        assert_eq!(link.desktop.lock_input.len(), 2);
        assert!(link.desktop.input.is_empty());
        channel.send(&mut link, line(DESKTOP, "down 65"), 7);
        assert_eq!(link.desktop.input.len(), 1);

        // Locked again with that key down: another lock, with an id of its own.
        link.desktop.released.clear();
        link.desktop.events.push_back(locked(b"two"));
        let second = lock_id(&channel.tick(&mut link, 8)[0], b"two");
        assert_ne!(first, second);
        assert_eq!(link.desktop.released, [Action::Key(65, false)]);
        channel.send(&mut link, line(first, "down 51"), 9);
        assert_eq!(link.desktop.lock_input.len(), 2);
    }

    #[test]
    fn the_lock_screen_ends_with_the_setting_the_lease_or_silence() {
        let (helper, server) = peers();
        for how in ["setting", "lease", "older ping", "silence", "relay"] {
            let mut link = Link::new(&helper, [0; 32], Fake::default());
            let (mut channel, id) = lock_screen(&mut link, &server);
            channel.send(&mut link, line(id, "down 16"), 3);
            let over = with_id(CLOSED, id, &[0]);
            match how {
                "setting" => {
                    link.desktop.allow_lock = false;
                    // At once, before anything else is noticed.
                    channel.send(&mut link, line(id, "down 49"), 4);
                    assert_eq!(channel.tick(&mut link, 5), [over, notice(0)]);
                }
                "lease" | "older ping" => {
                    let ping = u8::from(how == "older ping");
                    assert_eq!(channel.send(&mut link, vec![PING, ping], 4)[1..], [over]);
                }
                "silence" => drop(link.tick(1 + ALIVE_MS).unwrap()),
                _ => {
                    link.reset(4);
                    link.tick(5).unwrap();
                }
            }
            assert!(!link.desktop.watching && link.lock.is_none(), "{how}");
            assert_eq!(link.desktop.lock_input, [Action::Key(16, true)], "{how}");
            assert_eq!(link.desktop.released, [Action::Key(16, false)], "{how}");
            link.desktop.events.push_back(locked(b"late"));
            assert!(link.tick(6 + ALIVE_MS).unwrap().is_empty(), "{how}");
        }
    }

    #[test]
    fn a_slow_connection_gets_the_newest_picture() {
        let (helper, server) = peers();
        let mut link = Link::new(&helper, [0; 32], Fake::default());
        let (mut channel, id) = lock_screen(&mut link, &server);
        link.desktop
            .events
            .extend([locked(b"two"), locked(b"three"), locked(&[])]);
        assert!(channel.tick(&mut link, 3).is_empty());
        assert!(
            channel
                .send(&mut link, with_id(SEEN, [5; 16], &[]), 4)
                .is_empty()
        );
        let read = channel.send(&mut link, with_id(SEEN, id, &[]), 5);
        assert_eq!(lock_id(&read[0], b"three"), id);
        assert!(
            channel
                .send(&mut link, with_id(SEEN, id, &[]), 6)
                .is_empty()
        );
        let big = vec![0; MAX_PICTURE + 1];
        link.desktop.events.extend([locked(&big), locked(b"four")]);
        assert_eq!(lock_id(&channel.tick(&mut link, 7)[0], b"four"), id);
    }

    #[test]
    fn a_prompt_and_the_lock_screen_replace_each_other() {
        let (helper, server) = peers();
        let mut link = Link::new(&helper, [0; 32], Fake::default());
        link.desktop.allow_lock = true;
        let (mut channel, _) = connect(&mut link, &server, LOCK_PING, 1);
        link.desktop.events.push_back(opened(TARGET, Kind::Other));
        let prompt = prompt_id(&channel.tick(&mut link, 2)[0]);
        link.desktop.events.push_back(locked(b"one"));
        let read = channel.tick(&mut link, 3);
        assert_eq!(read[0], with_id(CLOSED, prompt, &[0]));
        let lock = lock_id(&read[1], b"one");
        channel.send(&mut link, line(prompt, "down 65"), 4);
        assert!(link.desktop.input.is_empty() && link.desktop.lock_input.is_empty());
        link.desktop.events.push_back(opened(TARGET, Kind::Other));
        let read = channel.tick(&mut link, 5);
        assert_eq!(read[0], with_id(CLOSED, lock, &[0]));
        channel.send(&mut link, line(prompt_id(&read[1]), "down 65"), 6);
        assert_eq!(link.desktop.input.len(), 1);
    }
}
