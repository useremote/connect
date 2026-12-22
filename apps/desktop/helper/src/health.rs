//! A challenge-response for the installed helper. A health channel grants no desktop access.

use crate::channel::{Channel, Context, Error, Peer, random};

pub const PREFIX: &[u8; 4] = b"RUH1";
pub const HELLO: u8 = 1;
pub const PING: u8 = 2;
pub const PONG: u8 = 3;
const LIFETIME_MS: u64 = 5_000;

pub struct Health<'a> {
    peer: &'a Peer,
    pending: Option<(u64, Channel<'a>)>,
}

impl<'a> Health<'a> {
    pub fn new(peer: &'a Peer) -> Self {
        Self {
            peer,
            pending: None,
        }
    }

    /// The clear challenge can only request an encrypted hello. The encrypted ping proves the
    /// server has its pinned key. A fresh helper nonce makes an old ping unusable after reconnect.
    pub fn reply(&mut self, request: &[u8], now: u64) -> Result<Vec<u8>, Error> {
        if let Some(challenge) = request.strip_prefix(PREFIX) {
            let challenge: Context = challenge.try_into().map_err(|_| Error::Size)?;
            let deadline = now.checked_add(LIFETIME_MS).ok_or(Error::Expired)?;
            let control = random()?;
            let mut hello = [0; 33];
            hello[0] = HELLO;
            hello[1..17].copy_from_slice(&control);
            hello[17..25].copy_from_slice(&now.to_be_bytes());
            hello[25..33].copy_from_slice(&deadline.to_be_bytes());
            let response = self
                .peer
                .context(challenge, deadline)
                .seal(&hello, deadline)?;
            self.pending = Some((deadline, self.peer.context(control, deadline)));
            return Ok(response);
        }

        let (expires, channel) = self.pending.as_mut().ok_or(Error::Context)?;
        if channel.open(request, now)?.as_slice() != [PING] {
            return Err(Error::Context);
        }
        // Capability bitmask zero: this endpoint currently provides authenticated health only.
        channel.seal(&[PONG, 0], *expires)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::{Role, public_key};

    #[test]
    fn new_helper_context_rejects_forged_replayed_and_delayed_pings() {
        let device = *b"00112233445566778899aabbccddeeff";
        let helper = Peer::new(Role::Helper, device, &[2; 32], public_key(&[3; 32])).unwrap();
        let server = Peer::new(Role::Server, device, &[3; 32], public_key(&[2; 32])).unwrap();
        let mut health = Health::new(&helper);
        let challenge = [9; 16];
        let request = [PREFIX.as_slice(), &challenge].concat();
        let hello = health.reply(&request, 300).unwrap();
        let hello = server.context(challenge, u64::MAX).open(&hello, 0).unwrap();
        let context = hello[1..17].try_into().unwrap();
        let deadline = u64::from_be_bytes(hello[25..33].try_into().unwrap());
        assert_eq!(hello[0], HELLO);
        assert_eq!(deadline, 5_300);
        let mut link = server.context(context, deadline);
        let ping = link.seal(&[PING], deadline).unwrap();
        let mut forged = ping.clone();
        *forged.last_mut().unwrap() ^= 1;
        assert_eq!(health.reply(&forged, 302), Err(Error::Authentication));
        let pong = health.reply(&ping, 303).unwrap();
        assert_eq!(link.open(&pong, 303).unwrap().as_slice(), [PONG, 0]);
        assert_eq!(health.reply(&ping, 304), Err(Error::Sequence));
        assert_eq!(
            health.reply(&link.seal(&[PING], deadline).unwrap(), deadline),
            Err(Error::Expired)
        );
        health.reply(&request, 500).unwrap();
        assert_eq!(health.reply(&ping, 501), Err(Error::Context));
    }
}
