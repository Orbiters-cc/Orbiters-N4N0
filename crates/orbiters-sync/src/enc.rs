//! The one canonical encoding of everything that is signed, hashed or used as associated data (the server's
//! `services/n4n0/devices/enc.js` writes the same bytes): a domain string and a zero byte, then each field in order — text and
//! bytes as a big-endian u32 length and the bytes, numbers as big-endian u64/u32, flags as one byte. No field can be read as
//! another, and no two values encode the same.

use sha2::{Digest, Sha256};

pub type Hash = [u8; 32];

pub struct Enc(Vec<u8>);

impl Enc {
    pub fn new(domain: &str) -> Self {
        let mut v = domain.as_bytes().to_vec();
        v.push(0);
        Self(v)
    }

    pub fn bytes(mut self, b: &[u8]) -> Self {
        self.0.extend_from_slice(&(b.len() as u32).to_be_bytes());
        self.0.extend_from_slice(b);
        self
    }

    pub fn str(self, s: &str) -> Self {
        self.bytes(s.as_bytes())
    }

    pub fn u64(mut self, n: u64) -> Self {
        self.0.extend_from_slice(&n.to_be_bytes());
        self
    }

    pub fn u32(mut self, n: u32) -> Self {
        self.0.extend_from_slice(&n.to_be_bytes());
        self
    }

    pub fn flag(mut self, b: bool) -> Self {
        self.0.push(b as u8);
        self
    }

    pub fn opt(self, h: Option<&Hash>) -> Self {
        match h {
            Some(h) => self.flag(true).bytes(h),
            None => self.flag(false),
        }
    }

    pub fn done(self) -> Vec<u8> {
        self.0
    }

    pub fn hash(self) -> Hash {
        Sha256::digest(&self.0).into()
    }
}

pub fn sha256(b: &[u8]) -> Hash {
    Sha256::digest(b).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_cannot_be_read_as_others() {
        assert_ne!(Enc::new("d").str("ab").str("c").done(), Enc::new("d").str("a").str("bc").done());
        assert_ne!(Enc::new("d").u64(1).done(), Enc::new("e").u64(1).done());
        // The fixed vector the server's encoder is tested against (contracts TestVectors~/n4n0-devices.json).
        assert_eq!(crate::ids::b64u(&Enc::new("t").str("é").u64(7).u32(1).flag(true).opt(None).hash()), "QlkQK4Rf5D0VyMlxbAq45xmJrJALhbAIiVGsYBXl460");
    }
}
