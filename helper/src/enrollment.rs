//! Local machine enrollment. The storage caller must create and open the record with the private ACL.

use crate::channel::{Device, Error, Peer, Role, public_key, random};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use zeroize::Zeroizing;

const MAGIC: &[u8; 5] = b"RUAE1";
const SIZE: usize = MAGIC.len() + 3 * 32;

pub struct Enrollment {
    device: Device,
    server: [u8; 32],
    secret: Zeroizing<[u8; 32]>,
}

impl Enrollment {
    pub fn generate(device: Device, server: [u8; 32]) -> Result<Self, Error> {
        let enrollment = Self {
            device,
            server,
            secret: Zeroizing::new(random()?),
        };
        enrollment.peer()?;
        Ok(enrollment)
    }

    pub fn public_key(&self) -> [u8; 32] {
        public_key(&self.secret)
    }

    pub fn peer(&self) -> Result<Peer, Error> {
        Peer::new(Role::Helper, self.device, &self.secret, self.server)
    }

    pub fn code(&self) -> String {
        code(&self.device, &self.server, &self.public_key())
    }

    pub fn write(&self, mut file: impl Write) -> io::Result<()> {
        file.write_all(MAGIC)?;
        file.write_all(&self.device)?;
        file.write_all(&self.server)?;
        file.write_all(self.secret.as_slice())
    }

    pub fn read(mut file: impl Read) -> io::Result<Self> {
        let mut bytes = Zeroizing::new([0; SIZE]);
        file.read_exact(bytes.as_mut())?;
        if &bytes[..5] != MAGIC || file.read(&mut [0; 1])? != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid helper enrollment",
            ));
        }
        let enrollment = Self {
            device: bytes[5..37].try_into().unwrap(),
            server: bytes[37..69].try_into().unwrap(),
            secret: Zeroizing::new(bytes[69..101].try_into().unwrap()),
        };
        enrollment
            .peer()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid pinned key"))?;
        Ok(enrollment)
    }
}

/// 60 bits over both keys, which the person at the computer types into the dashboard. It matches only when the server
/// and the helper hold each other's real keys, whatever Remote Connect passed on. No I, L, O or U to mix up.
fn code(device: &Device, server: &[u8; 32], helper: &[u8; 32]) -> String {
    const DIGITS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let hash = Sha256::new()
        .chain_update(b"Remote UAC code v1\0")
        .chain_update(device)
        .chain_update(server)
        .chain_update(helper)
        .finalize();
    let bits = u64::from_be_bytes(hash[..8].try_into().unwrap());
    let digits: String = (0..12)
        .map(|i| char::from(DIGITS[(bits >> (59 - 5 * i)) as usize & 31]))
        .collect();
    [&digits[..4], &digits[4..8], &digits[8..]].join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_matches_the_shared_vector_and_changes_with_either_key() {
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../../protocol/uac-channel.json")).unwrap();
        let key = |name: &str| -> [u8; 32] {
            let bytes = hex::decode(vectors[name].as_str().unwrap()).unwrap();
            bytes.try_into().unwrap()
        };
        let (device, server, helper) = (key("device"), key("serverPublic"), key("helperPublic"));
        let shown = code(&device, &server, &helper);
        assert_eq!(shown, vectors["code"].as_str().unwrap());
        assert_ne!(shown, code(&device, &[1; 32], &helper));
        assert_ne!(shown, code(&device, &server, &[1; 32]));
    }

    #[test]
    fn enrollment_round_trips_and_rejects_extra_truncated_or_unusable_records() {
        let enrollment =
            Enrollment::generate(*b"00112233445566778899aabbccddeeff", public_key(&[2; 32]))
                .unwrap();
        let mut bytes = Zeroizing::new(Vec::new());
        enrollment.write(&mut *bytes).unwrap();
        let loaded = Enrollment::read(bytes.as_slice()).unwrap();
        assert_eq!(enrollment.public_key(), loaded.public_key());
        assert!(Enrollment::read(&bytes[..SIZE - 1]).is_err());
        bytes.push(0);
        assert!(Enrollment::read(bytes.as_slice()).is_err());
        bytes.pop();
        bytes[37..69].fill(0);
        assert!(Enrollment::read(bytes.as_slice()).is_err());
    }
}
