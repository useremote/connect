//! Authenticated records for an ordered, single-use helper context. See docs/uac-internals.md.

use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::AeadInPlace};
use hkdf::Hkdf;
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

pub const MAX_PAYLOAD: usize = 512 * 1024;
const HEADER_LEN: usize = 85;
const TAG_LEN: usize = 16;
pub const MAX_FRAME: usize = HEADER_LEN + MAX_PAYLOAD + TAG_LEN;
const MAGIC: &[u8; 4] = b"RUA1";
const LABEL: &[u8] = b"Remote UAC record v1\0";

pub type Device = [u8; 32];
pub type Context = [u8; 16];

#[derive(Clone, Copy)]
pub enum Role {
    Helper = 1,
    Server = 2,
}

impl Role {
    fn peer(self) -> Self {
        match self {
            Self::Helper => Self::Server,
            Self::Server => Self::Helper,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Key,
    Random,
    Size,
    Context,
    Sequence,
    Expired,
    Authentication,
}

pub fn random<const N: usize>() -> Result<[u8; N], Error> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
    Ok(bytes)
}

pub fn public_key(secret: &[u8; 32]) -> [u8; 32] {
    PublicKey::from(&StaticSecret::from(*secret)).to_bytes()
}

/// Reuse the peer keys across contexts. Keep the installed secret and pinned peer key private to the endpoint.
pub struct Peer {
    role: Role,
    device: Device,
    public_keys: [u8; 64],
    shared: Zeroizing<[u8; 32]>,
}

impl Peer {
    pub fn new(
        role: Role,
        device: Device,
        secret: &[u8; 32],
        pin: [u8; 32],
    ) -> Result<Self, Error> {
        let secret = StaticSecret::from(*secret);
        let own = PublicKey::from(&secret).to_bytes();
        if own == pin {
            return Err(Error::Key);
        }
        let shared = secret.diffie_hellman(&PublicKey::from(pin));
        if !shared.was_contributory() {
            return Err(Error::Key);
        }
        let (helper, server) = match role {
            Role::Helper => (own, pin),
            Role::Server => (pin, own),
        };
        let mut public_keys = [0; 64];
        public_keys[..32].copy_from_slice(&helper);
        public_keys[32..].copy_from_slice(&server);
        Ok(Self {
            role,
            device,
            public_keys,
            shared: Zeroizing::new(*shared.as_bytes()),
        })
    }

    /// The caller must allocate a fresh context per handshake, prompt or lease and never reset its counters.
    pub fn context(&self, id: Context, expires: u64) -> Channel<'_> {
        Channel {
            peer: self,
            id,
            expires,
            sent: 0,
            received: 0,
        }
    }
}

pub struct Channel<'a> {
    peer: &'a Peer,
    id: Context,
    expires: u64,
    sent: u64,
    received: u64,
}

impl Channel<'_> {
    pub fn seal(&mut self, payload: &[u8], expires: u64) -> Result<Vec<u8>, Error> {
        self.seal_with_salt(payload, expires, random()?)
    }

    fn seal_with_salt(
        &mut self,
        payload: &[u8],
        expires: u64,
        salt: [u8; 16],
    ) -> Result<Vec<u8>, Error> {
        if payload.len() > MAX_PAYLOAD {
            return Err(Error::Size);
        }
        if expires == 0 || expires > self.expires {
            return Err(Error::Expired);
        }
        let sequence = self.sent.checked_add(1).ok_or(Error::Sequence)?;
        let mut frame = Vec::with_capacity(HEADER_LEN + payload.len() + TAG_LEN);
        frame.extend_from_slice(MAGIC);
        frame.push(self.peer.role as u8);
        frame.extend_from_slice(&self.peer.device);
        frame.extend_from_slice(&self.id);
        frame.extend_from_slice(&sequence.to_be_bytes());
        frame.extend_from_slice(&expires.to_be_bytes());
        frame.extend_from_slice(&salt);
        frame.extend_from_slice(payload);
        let (header, body) = frame.split_at_mut(HEADER_LEN);
        let tag = self
            .cipher(header)?
            .encrypt_in_place_detached(&Nonce::default(), header, body)
            .map_err(|_| Error::Authentication)?;
        frame.extend_from_slice(&tag);
        self.sent = sequence;
        Ok(frame)
    }

    /// `now` is on the helper's clock, or a conservative estimate supplied by the server.
    /// The helper must always pass its own locally measured monotonic time.
    pub fn open(&mut self, frame: &[u8], now: u64) -> Result<Zeroizing<Vec<u8>>, Error> {
        if !(HEADER_LEN + TAG_LEN..=MAX_FRAME).contains(&frame.len()) {
            return Err(Error::Size);
        }
        let (header, body_and_tag) = frame.split_at(HEADER_LEN);
        if &header[..4] != MAGIC
            || header[4] != self.peer.role.peer() as u8
            || header[5..37] != self.peer.device
            || header[37..53] != self.id
        {
            return Err(Error::Context);
        }
        let sequence = u64::from_be_bytes(header[53..61].try_into().unwrap());
        if Some(sequence) != self.received.checked_add(1) {
            return Err(Error::Sequence);
        }
        let expires = u64::from_be_bytes(header[61..69].try_into().unwrap());
        if expires <= now || expires > self.expires {
            return Err(Error::Expired);
        }
        let (body, tag) = body_and_tag.split_at(body_and_tag.len() - TAG_LEN);
        let mut plaintext = Zeroizing::new(body.to_vec());
        self.cipher(header)?
            .decrypt_in_place_detached(&Nonce::default(), header, &mut plaintext, tag.into())
            .map_err(|_| Error::Authentication)?;
        self.received = sequence;
        Ok(plaintext)
    }

    fn cipher(&self, header: &[u8]) -> Result<Aes256Gcm, Error> {
        let mut info = [0; LABEL.len() + 64 + HEADER_LEN];
        info[..LABEL.len()].copy_from_slice(LABEL);
        info[LABEL.len()..LABEL.len() + 64].copy_from_slice(&self.peer.public_keys);
        info[LABEL.len() + 64..].copy_from_slice(header);
        let mut key = Zeroizing::new([0u8; 32]);
        Hkdf::<Sha256>::new(Some(&header[69..85]), self.peer.shared.as_slice())
            .expand(&info, key.as_mut())
            .map_err(|_| Error::Key)?;
        Ok(Aes256Gcm::new((&*key).into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    struct Vectors(Value);

    impl Vectors {
        fn read() -> Self {
            Self(serde_json::from_str(include_str!("../../protocol/uac-channel.json")).unwrap())
        }

        fn bytes(&self, name: &str) -> Vec<u8> {
            hex::decode(self.0[name].as_str().unwrap()).unwrap()
        }

        fn array<const N: usize>(&self, name: &str) -> [u8; N] {
            self.bytes(name).try_into().unwrap()
        }

        fn expires(&self) -> u64 {
            self.0["expires"].as_u64().unwrap()
        }

        fn peer(&self, role: Role) -> Peer {
            let (own, pin) = match role {
                Role::Helper => ("helperSecret", "serverPublic"),
                Role::Server => ("serverSecret", "helperPublic"),
            };
            Peer::new(
                role,
                self.array("device"),
                &self.array(own),
                self.array(pin),
            )
            .unwrap()
        }
    }

    #[test]
    fn matches_both_directions_of_the_shared_vectors_byte_for_byte() {
        let v = Vectors::read();
        assert_eq!(
            public_key(&v.array("helperSecret")),
            v.array("helperPublic")
        );
        assert_eq!(
            public_key(&v.array("serverSecret")),
            v.array("serverPublic")
        );
        let helper = v.peer(Role::Helper);
        let server = v.peer(Role::Server);
        let mut h = helper.context(v.array("context"), v.expires());
        let mut s = server.context(v.array("context"), v.expires());
        let prompt = b"\0System\xff";
        let command = b"\xfb\x12\0C";
        assert_eq!(
            h.seal_with_salt(prompt, v.expires(), [5; 16]).unwrap(),
            v.bytes("helperFrame")
        );
        assert_eq!(
            s.seal_with_salt(command, v.expires(), [6; 16]).unwrap(),
            v.bytes("serverFrame")
        );
        assert_eq!(
            s.seal_with_salt(b"\x90", v.expires(), [7; 16]).unwrap(),
            v.bytes("serverSecond")
        );
        assert_eq!(
            s.open(&v.bytes("helperFrame"), 1).unwrap().as_slice(),
            prompt
        );
        assert_eq!(
            h.open(&v.bytes("serverFrame"), 1).unwrap().as_slice(),
            command
        );
        assert_eq!(
            h.open(&v.bytes("serverSecond"), 1).unwrap().as_slice(),
            b"\x90"
        );
    }

    #[test]
    fn refuses_invalid_windows_bindings_sequences_and_authentication() {
        let v = Vectors::read();
        let helper = v.peer(Role::Helper);
        let context = v.array("context");
        let expires = v.expires();
        let mut h = helper.context(context, expires);
        let first = v.bytes("serverFrame");
        let second = v.bytes("serverSecond");
        let mut forged = first.clone();
        forged[HEADER_LEN] ^= 1;
        assert_eq!(h.open(&forged, 1), Err(Error::Authentication));
        let mut shortened = first.clone();
        shortened.pop();
        assert_eq!(h.open(&shortened, 1), Err(Error::Authentication));
        assert_eq!(h.open(&first[..HEADER_LEN], 1), Err(Error::Size));
        assert_eq!(h.open(&vec![0; MAX_FRAME + 1], 1), Err(Error::Size));
        assert_eq!(h.open(&first, expires), Err(Error::Expired));
        assert_eq!(h.open(&v.bytes("helperFrame"), 1), Err(Error::Context));
        assert_eq!(h.open(&second, 1), Err(Error::Sequence));
        let other_device = Peer::new(
            Role::Helper,
            [1; 32],
            &v.array("helperSecret"),
            v.array("serverPublic"),
        )
        .unwrap();
        assert_eq!(
            other_device.context(context, expires).open(&first, 1),
            Err(Error::Context)
        );
        assert_eq!(
            helper.context([2; 16], expires).open(&first, 1),
            Err(Error::Context)
        );
        assert_eq!(
            helper.context(context, expires - 1).open(&first, 1),
            Err(Error::Expired)
        );
        let other_pin = Peer::new(
            Role::Helper,
            v.array("device"),
            &v.array("helperSecret"),
            public_key(&[77; 32]),
        )
        .unwrap();
        assert_eq!(
            other_pin.context(context, expires).open(&first, 1),
            Err(Error::Authentication)
        );
        assert!(h.open(&first, 1).is_ok());
        assert_eq!(h.open(&first, 1), Err(Error::Sequence));
        assert!(h.open(&second, 1).is_ok());
    }

    #[test]
    fn rejects_invalid_pins_and_limits_outgoing_records() {
        let v = Vectors::read();
        assert!(
            Peer::new(
                Role::Helper,
                v.array("device"),
                &v.array("helperSecret"),
                [0; 32]
            )
            .is_err()
        );
        assert!(
            Peer::new(
                Role::Helper,
                v.array("device"),
                &v.array("helperSecret"),
                v.array("helperPublic")
            )
            .is_err()
        );
        let h = v.peer(Role::Helper);
        let mut tx = h.context(v.array("context"), 20);
        assert_eq!(tx.seal(b"", 21), Err(Error::Expired));
        assert_eq!(tx.seal(&vec![0; MAX_PAYLOAD + 1], 20), Err(Error::Size));
        assert_eq!(tx.seal(&vec![0; MAX_PAYLOAD], 20).unwrap().len(), MAX_FRAME);
    }
}
