//! Delivers emergency lock events over an audit-only host link, even while streaming is held.
use crate::{bridge, credstore::{self, DeviceCredential}};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs, io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{sync::Notify, time::{sleep, timeout}};
use tokio_tungstenite::tungstenite::Message;

const PATH: &str = "/api/host/emergency-lock";

#[derive(Clone, Deserialize, Serialize)]
struct Event {
    origin: String,
    device_id: String,
    id: String,
    locked: bool,
    at: u64,
}

struct Pending {
    events: Vec<Event>,
    dirty: bool,
}

pub struct Queue {
    path: Option<PathBuf>,
    pending: Mutex<Pending>,
    wake: Arc<Notify>,
}

impl Queue {
    fn open(dir: Option<&Path>) -> Self {
        let path = dir.map(|dir| dir.join("emergency-lock-events.json"));
        let events = path.as_ref().and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { path, pending: Mutex::new(Pending { events, dirty: false }), wake: Arc::new(Notify::new()) }
    }

    pub fn load(dir: Option<&Path>) -> Arc<Self> {
        let queue = Arc::new(Self::open(dir));
        crate::rt::spawn(Self::deliver(Arc::downgrade(&queue), queue.wake.clone()));
        queue
    }

    pub fn enqueue(&self, origin: &str, device_id: String, locked: bool) -> Result<(), String> {
        let mut id = [0; 16];
        aws_lc_rs::rand::fill(&mut id).map_err(|_| "Couldn't identify the change to \"Block all connections\".")?;
        let id = id.iter().map(|byte| format!("{byte:02x}")).collect();
        let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let mut pending = self.pending.lock().unwrap();
        pending.events.push(Event { origin: origin.into(), device_id, id, locked, at });
        let saved = self.persist(&mut pending).map_err(|error| format!("Couldn't save the change to \"Block all connections\" for retry: {error}"));
        self.wake.notify_one();
        saved
    }

    fn persist(&self, pending: &mut Pending) -> io::Result<()> {
        let result = self.write_events(&pending.events);
        pending.dirty = result.is_err();
        result
    }

    fn write_events(&self, events: &[Event]) -> io::Result<()> {
        let path = self.path.as_ref().ok_or_else(|| io::Error::other("Cannot locate host settings."))?;
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(file.as_file_mut(), events)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    async fn deliver(queue: Weak<Self>, wake: Arc<Notify>) {
        let mut delay = 1;
        while let Some(snapshot) = queue.upgrade().map(|queue| {
            let mut pending = queue.pending.lock().unwrap();
            if pending.dirty { let _ = queue.persist(&mut pending); }
            pending.events.clone()
        }) {
            let mut blocked = HashSet::new();
            for event in &snapshot {
                let key = (&event.origin, &event.device_id);
                if blocked.contains(&key) { continue; }
                let credential = credstore::load(&event.origin).filter(|credential| credential.device_id == event.device_id);
                if let Some(credential) = credential {
                    if let Ok(Some(())) = timeout(Duration::from_secs(5), send(event, &credential)).await {
                        let Some(queue) = queue.upgrade() else { return };
                        let mut pending = queue.pending.lock().unwrap();
                        // After acknowledgement, a failed disk write may replay this ID after restart.
                        pending.events.retain(|pending| pending.id != event.id);
                        let _ = queue.persist(&mut pending);
                        continue;
                    }
                }
                // Later changes for this device wait their turn. Another dashboard can still receive its own events.
                blocked.insert(key);
            }
            tokio::select! {
                _ = sleep(Duration::from_secs(delay)) => { delay = (delay * 2).min(30); }
                _ = wake.notified() => { delay = 1; }
            }
        }
    }
}

async fn send(event: &Event, credential: &DeviceCredential) -> Option<()> {
    let request = bridge::host_request(&event.origin, PATH, credential).ok()?;
    let (mut socket, _) = bridge::connect_async(request).await.ok()?;
    let message = json!({ "op": "emergency-lock", "id": event.id, "locked": event.locked, "at": event.at });
    socket.send(Message::text(message.to_string())).await.ok()?;
    let reply: Value = serde_json::from_str(socket.next().await?.ok()?.to_text().ok()?).ok()?;
    (reply["op"] == "emergency-lock-recorded" && reply["id"] == event.id).then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    use tokio_tungstenite::{accept_hdr_async, tungstenite::handshake::server::{Request, Response}};

    #[tokio::test]
    async fn queued_changes_survive_restart_and_retry_until_acknowledged_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let credential = DeviceCredential { device_id: "a".repeat(32), credential: "b".repeat(43) };
        struct RemoveCredential(String);
        impl Drop for RemoveCredential {
            fn drop(&mut self) { credstore::delete(&self.0); }
        }
        let _cleanup = RemoveCredential(origin.clone());
        credstore::save(&origin, &credential).unwrap();
        let offline = Queue::open(Some(dir.path()));
        offline.enqueue(&origin, credential.device_id.clone(), true).unwrap();
        offline.enqueue(&origin, credential.device_id.clone(), false).unwrap();
        let saved = fs::read_to_string(offline.path.as_ref().unwrap()).unwrap();
        assert!(!saved.contains(&credential.credential));
        let ids: Vec<_> = offline.pending.lock().unwrap().events.iter().map(|event| event.id.clone()).collect();
        drop(offline);

        let queue = Queue::load(Some(dir.path()));
        timeout(Duration::from_secs(12), async {
            for (index, locked, acknowledge) in [(0, true, false), (0, true, true), (1, false, true)] {
                let (tcp, _) = listener.accept().await.unwrap();
                let mut socket = accept_hdr_async(tcp, |req: &Request, response: Response| {
                    assert_eq!(req.uri().path(), PATH);
                    assert_eq!(req.headers()["X-Remote-Device"], credential.device_id);
                    assert_eq!(req.headers()["Authorization"], format!("Bearer {}", credential.credential));
                    Ok(response)
                }).await.unwrap();
                let frame = socket.next().await.unwrap().unwrap();
                let event: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
                assert_eq!(event["op"], "emergency-lock");
                assert_eq!(event["locked"], locked);
                assert_eq!(event["id"], ids[index]);
                let id = if acknowledge { &ids[index] } else { "wrong id" };
                #[cfg(windows)]
                let busy = (index == 1).then(|| {
                    use std::os::windows::fs::OpenOptionsExt;
                    fs::OpenOptions::new().read(true).share_mode(0).open(queue.path.as_ref().unwrap()).unwrap()
                });
                socket.send(Message::text(json!({ "op": "emergency-lock-recorded", "id": id }).to_string())).await.unwrap();
                #[cfg(windows)]
                if let Some(busy) = busy {
                    while !queue.pending.lock().unwrap().events.is_empty() { sleep(Duration::from_millis(10)).await; }
                    assert!(queue.pending.lock().unwrap().dirty);
                    drop(busy);
                    queue.wake.notify_one();
                }
            }
            while fs::read_to_string(queue.path.as_ref().unwrap()).unwrap() != "[]" {
                sleep(Duration::from_millis(10)).await;
            }
        }).await.unwrap();
    }
}
