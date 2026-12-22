//! Delivers local unpair requests independently of the current dashboard link.
use crate::{bridge, credstore::{self, DeviceCredential}};
use aws_lc_rs::{hmac, rand};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs, io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::{sync::Notify, time::{sleep, timeout}};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

#[derive(Clone, Deserialize, Serialize)]
struct Notice {
    origin: String,
    device_id: String,
    confirmed: bool,
}

struct Pending {
    notice: Notice,
    contact: Arc<Notify>,
}

pub struct Queue {
    dir: Option<PathBuf>,
    pending: Mutex<HashMap<String, Pending>>,
}

impl Queue {
    pub fn load(dir: Option<&Path>) -> Arc<Self> {
        let queue = Arc::new(Self {
            dir: dir.map(|dir| dir.join("revocations")),
            pending: Mutex::new(HashMap::new()),
        });
        if let Some(files) = queue.dir.as_ref().and_then(|dir| fs::read_dir(dir).ok()) {
            for file in files.flatten() {
                let path = file.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") { continue; }
                let notice = fs::read(&path).ok()
                    .and_then(|bytes| serde_json::from_slice::<Notice>(&bytes).ok())
                    .filter(|notice| valid_id(&notice.device_id)
                        && queue.path(&notice.device_id).as_ref() == Some(&path)
                        && bridge::endpoint(&notice.origin, "/api/host/revoke").is_ok());
                if let Some(notice) = notice {
                    queue.attach(notice);
                }
            }
        }
        queue
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(format!("{id}.json")))
    }

    fn persist(&self, notice: &Notice) -> Result<(), String> {
        let path = self.path(&notice.device_id).ok_or("Cannot locate host settings.")?;
        let dir = path.parent().unwrap();
        let save = || -> Result<(), Box<dyn std::error::Error>> {
            fs::create_dir_all(dir)?;
            let mut file = tempfile::NamedTempFile::new_in(dir)?;
            serde_json::to_writer(file.as_file_mut(), notice)?;
            file.flush()?;
            file.as_file().sync_all()?;
            file.persist(&path)?;
            Ok(())
        };
        save().map_err(|error| format!("Couldn't save the unpair request: {error}"))
    }

    fn attach(self: &Arc<Self>, notice: Notice) {
        let mut pending = self.pending.lock().unwrap();
        self.attach_locked(&mut pending, notice);
    }

    fn attach_locked(self: &Arc<Self>, pending: &mut HashMap<String, Pending>, notice: Notice) {
        let contact = Arc::new(Notify::new());
        pending.insert(notice.device_id.clone(), Pending { notice: notice.clone(), contact: contact.clone() });
        let queue = Arc::downgrade(self);
        crate::rt::spawn(Self::deliver(queue, notice, contact));
    }

    pub fn active(&self, origin: &str) -> Option<DeviceCredential> {
        let pending = self.pending.lock().unwrap();
        credstore::load(origin).filter(|credential| !pending.contains_key(&credential.device_id))
    }

    pub fn save_active(&self, origin: &str, credential: &DeviceCredential) -> Result<(), String> {
        let _pending = self.pending.lock().unwrap();
        credstore::save(origin, credential)
    }

    pub fn clear_active(&self, origin: &str, id: &str) -> bool {
        let _pending = self.pending.lock().unwrap();
        clear_active(origin, id)
    }

    pub fn enqueue(self: &Arc<Self>, origin: &str) -> Result<(), String> {
        let mut pending = self.pending.lock().unwrap();
        let credential = credstore::load(origin).ok_or("This computer isn't paired.")?;
        let id = &credential.device_id;
        if pending.contains_key(id) { return Ok(()); }
        let notice = Notice { origin: origin.into(), device_id: id.clone(), confirmed: false };
        credstore::save_revocation(id, &revocation_key(&credential.credential))?;
        if let Err(error) = self.persist(&notice) {
            credstore::delete_revocation(id);
            return Err(error);
        }
        // Once the notice is saved, active() excludes it even if Credential Manager can't delete it yet.
        clear_active(origin, id);
        self.attach_locked(&mut pending, notice);
        Ok(())
    }

    /// The host only dials out. A reply on another link to this origin can wake an existing retry.
    /// The revocation handshake still proves that the recipient has the old pairing.
    pub fn dashboard_contact(&self, origin: &str) {
        for entry in self.pending.lock().unwrap().values() {
            if entry.notice.origin == origin { entry.contact.notify_one(); }
        }
    }

    /// Every request reached its dashboard.
    pub fn delivered(&self) -> bool {
        self.pending.lock().unwrap().is_empty()
    }

    pub fn resume(&self) {
        for entry in self.pending.lock().unwrap().values() {
            entry.contact.notify_one();
        }
    }

    fn finish(&self, notice: &Notice) -> bool {
        let mut pending = self.pending.lock().unwrap();
        let id = &notice.device_id;
        if !clear_active(&notice.origin, id) || !credstore::delete_revocation(id) {
            return false;
        }
        let Some(path) = self.path(id) else { return false };
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return false,
        }
        pending.remove(id);
        true
    }

    async fn deliver(queue: Weak<Self>, mut notice: Notice, contact: Arc<Notify>) {
        let mut delay = 1;
        while queue.strong_count() > 0 {
            if notice.confirmed {
                if queue.upgrade().is_none_or(|queue| queue.finish(&notice)) { return; }
            } else if !crate::settings::locked() {
                if let Some(key) = credstore::load_revocation(&notice.device_id) {
                    if matches!(timeout(Duration::from_secs(5), send_notice(&notice, &key)).await, Ok(Some(()))) {
                        let Some(queue) = queue.upgrade() else { return };
                        notice.confirmed = true;
                        if queue.persist(&notice).is_err() { notice.confirmed = false; }
                        if notice.confirmed && queue.finish(&notice) { return; }
                    }
                }
            }
            tokio::select! {
                _ = sleep(Duration::from_secs(delay)) => { delay = (delay * 2).min(30); }
                _ = contact.notified() => { delay = 1; }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    use tokio_tungstenite::{accept_hdr_async, tungstenite::handshake::server::{Request, Response}};

    /// One connection to the fake dashboard: whether the host accepted its proof and unpaired, or None when the
    /// connection broke first, such as an attempt its queue had already given up on.
    async fn dashboard(listener: &TcpListener, id: &str, key: [u8; 32]) -> Option<bool> {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut client = String::new();
        let mut socket = accept_hdr_async(tcp, |req: &Request, response: Response| {
            assert_eq!(req.uri().path(), "/api/host/revoke");
            assert_eq!(req.headers()["X-Remote-Device"], id);
            assert!(!req.headers().contains_key("Authorization"));
            client = req.headers()["X-Remote-Challenge"].to_str().unwrap().into();
            Ok(response)
        }).await.ok()?;
        let server = URL_SAFE_NO_PAD.encode([42; 32]);
        let key = hmac::Key::new(hmac::HMAC_SHA256, &key);
        let tag = |label| URL_SAFE_NO_PAD.encode(hmac::sign(&key, proof(label, id, &client, &server).as_bytes()));
        socket.send(Message::text(json!({ "challenge": server, "proof": tag("dashboard") }).to_string())).await.ok()?;
        let Some(Ok(message)) = socket.next().await else { return Some(false) };
        let received: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        assert_eq!(received["proof"], tag("unpair"));
        socket.send(Message::text(json!({ "confirmation": tag("confirmed") }).to_string())).await.ok()?;
        Some(true)
    }

    #[tokio::test]
    async fn unpair_persists_and_retries_the_original_dashboard_after_restart() {
        // Revocations are held while the lock is on, which it is at launch.
        // The timeout only stops a hung test: attempts that a busy machine cuts short are answered again.
        crate::settings::unlocked_for_test(timeout(Duration::from_secs(120), async {
            let dir = tempfile::tempdir().unwrap();
            let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let origin = format!("http://{}", server.local_addr().unwrap());
            let mut random = [0; 16];
            rand::fill(&mut random).unwrap();
            let id: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
            let credential = DeviceCredential { device_id: id.clone(), credential: "a".repeat(43) };
            let key = revocation_key(&credential.credential);
            let queue = Queue::load(Some(dir.path()));
            queue.save_active(&origin, &credential).unwrap();
            let bridge = bridge::Bridge::start(&origin, bridge::Policy::default(), true, queue.clone()).unwrap();

            // No host link exists, and the first server that responds at the saved origin has the wrong key.
            bridge.unpair().unwrap();
            assert!(!bridge.state().paired && !bridge.state().running);
            assert!(credstore::load(&origin).is_none());
            assert_eq!(credstore::load_revocation(&id), Some(key));
            let path = queue.path(&id).unwrap();
            let saved = fs::read_to_string(&path).unwrap();
            assert!(saved.contains(&origin) && !saved.contains(&credential.credential));
            let accepted = loop {
                if let Some(accepted) = dashboard(&server, &id, [0; 32]).await { break accepted; }
            };
            assert!(!accepted, "a dashboard without the old key gets no proof");
            drop(bridge);
            drop(queue);

            // Load a different active dashboard and restart the queue. It still dials the old port.
            let other = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let other_origin = format!("http://{}", other.local_addr().unwrap());
            let queue = Queue::load(Some(dir.path()));
            let replacement = DeviceCredential { device_id: "f".repeat(32), credential: "b".repeat(43) };
            queue.save_active(&other_origin, &replacement).unwrap();
            let mut confirmed = false;
            tokio::select! {
                // Attempts of the first queue may still arrive, so this answers until the new queue is done.
                () = async { loop { confirmed |= dashboard(&server, &id, key).await == Some(true); } } => {}
                () = async { while path.exists() { sleep(Duration::from_millis(10)).await; } } => {}
                _ = other.accept() => panic!("the revocation went to another dashboard"),
            }
            assert!(confirmed, "revocation went to the saved origin");
            assert!(credstore::load_revocation(&id).is_none());
            assert_eq!(queue.active(&other_origin).unwrap().device_id, replacement.device_id);
            assert!(queue.clear_active(&other_origin, &replacement.device_id));
        })).await.unwrap();
    }
}

fn clear_active(origin: &str, id: &str) -> bool {
    credstore::load(origin).is_none_or(|credential| credential.device_id != id || credstore::delete(origin))
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn revocation_key(credential: &str) -> [u8; 32] {
    let hash = URL_SAFE_NO_PAD.encode(Sha256::digest(credential.as_bytes()));
    Sha256::digest(format!("remote host revocation v1\0{hash}")).into()
}

fn proof(label: &str, id: &str, client: &str, server: &str) -> String {
    format!("{label}:{id}:{client}:{server}")
}

async fn send_notice(notice: &Notice, key: &[u8]) -> Option<()> {
    let url = bridge::endpoint(&notice.origin, "/api/host/revoke").ok()?;
    let mut request = url.as_str().into_client_request().ok()?;
    let mut nonce = [0; 32];
    rand::fill(&mut nonce).ok()?;
    let client = URL_SAFE_NO_PAD.encode(nonce);
    let id = &notice.device_id;
    request.headers_mut().insert("X-Remote-Device", id.parse().ok()?);
    request.headers_mut().insert("X-Remote-Challenge", client.parse().ok()?);
    let (mut socket, _) = bridge::connect_async(request).await.ok()?;
    let value: Value = serde_json::from_str(socket.next().await?.ok()?.to_text().ok()?).ok()?;
    let server = value["challenge"].as_str()?;
    if URL_SAFE_NO_PAD.decode(server).ok()?.len() != 32 { return None; }
    let key = hmac::Key::new(hmac::HMAC_SHA256, key);
    let expected = |label| proof(label, id, &client, server);
    let tag = URL_SAFE_NO_PAD.decode(value["proof"].as_str()?).ok()?;
    hmac::verify(&key, expected("dashboard").as_bytes(), &tag).ok()?;
    let tag = hmac::sign(&key, expected("unpair").as_bytes());
    socket.send(Message::text(json!({ "proof": URL_SAFE_NO_PAD.encode(tag) }).to_string())).await.ok()?;
    let confirmation: Value = serde_json::from_str(socket.next().await?.ok()?.to_text().ok()?).ok()?;
    let tag = URL_SAFE_NO_PAD.decode(confirmation["confirmation"].as_str()?).ok()?;
    hmac::verify(&key, expected("confirmed").as_bytes(), &tag).ok()
}
