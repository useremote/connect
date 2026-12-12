use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use crate::backend::{Backend, Readiness};

pub const SERVICE_COUNT: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Stopped,
    Starting,
    Running,
    Stopping,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stopped => "Start",
            Self::Starting => "Starting...",
            Self::Running => "Stop",
            Self::Stopping => "Stopping...",
        }
    }

    pub fn busy(self) -> bool {
        matches!(self, Self::Starting | Self::Stopping)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub phase: Phase,
    pub ready: Readiness,
}

impl Snapshot {
    pub fn new(phase: Phase) -> Self {
        Self {
            phase,
            ready: Readiness::default(),
        }
    }
}

pub enum Request {
    Start,
    Stop,
}

pub enum Event {
    State(Snapshot),
    Error(String),
    Fatal(String),
}

pub fn launch() -> std::io::Result<(Sender<Request>, Receiver<Event>)> {
    let (requests, incoming) = mpsc::channel();
    let (outgoing, events) = mpsc::channel();
    std::thread::Builder::new()
        .name("service-controller".into())
        .spawn(move || run(incoming, outgoing))?;
    Ok((requests, events))
}

fn run(requests: Receiver<Request>, events: Sender<Event>) {
    let mut backend = match Backend::new() {
        Ok(backend) => backend,
        Err(error) => {
            let _ = events.send(Event::Fatal(format!(
                "Could not set up process cleanup. {error}"
            )));
            return;
        }
    };
    let mut snapshot = Snapshot::new(Phase::Stopped);
    loop {
        let request = if backend.active() {
            requests.recv_timeout(Duration::from_millis(250))
        } else {
            requests.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let previous = snapshot;
        let result = match request {
            Ok(Request::Start) if snapshot.phase == Phase::Stopped => {
                snapshot = Snapshot::new(Phase::Starting);
                backend.connect()
            }
            Ok(Request::Stop) if snapshot.phase == Phase::Running => {
                if !stop(&mut backend, &events) {
                    return;
                }
                snapshot = Snapshot::new(Phase::Stopped);
                Ok(())
            }
            Ok(_) => continue,
            Err(RecvTimeoutError::Timeout) => backend.poll().map(|ready| {
                snapshot.ready = ready;
                if backend.connected() {
                    snapshot.phase = Phase::Running;
                }
            }),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if let Err(error) = result {
            if backend.active() && !stop(&mut backend, &events) {
                return;
            }
            snapshot = Snapshot::new(Phase::Stopped);
            let _ = events.send(Event::State(snapshot));
            let _ = events.send(Event::Error(error));
        } else if snapshot != previous {
            let _ = events.send(Event::State(snapshot));
        }
    }
}

fn stop(backend: &mut Backend, events: &Sender<Event>) -> bool {
    let _ = events.send(Event::State(Snapshot::new(Phase::Stopping)));
    if backend.disconnect() {
        return true;
    }
    let _ = events.send(Event::Fatal("The managed services did not stop. The launcher will close to terminate the remaining processes.".into()));
    false
}
