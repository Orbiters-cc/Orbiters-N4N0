//! A device's id: its Ed25519 public key, written base64url without padding (43 characters).

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId([u8; 32]);

impl DeviceId {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The 32 bytes: an iroh `EndpointId` (`iroh::PublicKey::from_bytes`).
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&URL_SAFE_NO_PAD.encode(self.0))
    }
}

impl fmt::Debug for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceId({self})")
    }
}

impl FromStr for DeviceId {
    type Err = anyhow::Error;

    /// Only the canonical text of 32 bytes: one device, one id.
    fn from_str(text: &str) -> anyhow::Result<Self> {
        let bytes = URL_SAFE_NO_PAD.decode(text).map_err(|_| anyhow::anyhow!("not a device id"))?;
        let bytes: [u8; 32] = bytes.try_into().map_err(|_| anyhow::anyhow!("not a device id"))?;
        let id = Self(bytes);
        anyhow::ensure!(id.to_string() == text, "not a device id");
        Ok(id)
    }
}

impl Serialize for DeviceId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for DeviceId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// Base64url without padding, as every binary field of the API.
pub fn b64u(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn from_b64u(text: &str) -> anyhow::Result<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).map_err(|_| anyhow::anyhow!("not base64url"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_its_canonical_base64url_text_only() {
        let id = DeviceId::from_bytes([7; 32]);
        let text = id.to_string();
        assert_eq!(text.len(), 43);
        assert_eq!(text.parse::<DeviceId>().unwrap(), id);
        assert_eq!(serde_json::from_str::<DeviceId>(&serde_json::to_string(&id).unwrap()).unwrap(), id);
        // Padding, a non-canonical last character, a wrong length: refused.
        assert!(format!("{text}=").parse::<DeviceId>().is_err());
        let mut last = text.clone();
        last.replace_range(42..43, "D");
        assert!(last.parse::<DeviceId>().is_err() || last == text);
        assert!(text[..42].parse::<DeviceId>().is_err());
    }
}

/// Serde for fixed-size byte arrays as base64url text.
macro_rules! b64_fixed {
    ($name:ident, $n:expr) => {
        pub mod $name {
            use serde::{Deserialize, Deserializer, Serializer};
            pub fn serialize<S: Serializer>(v: &[u8; $n], s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(&super::b64u(v))
            }
            pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; $n], D::Error> {
                let t = String::deserialize(d)?;
                super::from_b64u(&t).ok().and_then(|b| b.try_into().ok()).ok_or_else(|| serde::de::Error::custom("bad length"))
            }
        }
    };
}
b64_fixed!(b64_32, 32);
b64_fixed!(b64_64, 64);
b64_fixed!(b64_16, 16);

pub mod b64_64_opt {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &Option<[u8; 64]>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(v) => s.serialize_some(&super::b64u(v)),
            None => s.serialize_none(),
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<[u8; 64]>, D::Error> {
        let t: Option<String> = Option::deserialize(d)?;
        t.map(|t| super::from_b64u(&t).ok().and_then(|b| b.try_into().ok()).ok_or_else(|| serde::de::Error::custom("bad length"))).transpose()
    }
}

pub mod b64_32_opt {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &Option<[u8; 32]>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(v) => s.serialize_some(&super::b64u(v)),
            None => s.serialize_none(),
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<[u8; 32]>, D::Error> {
        let t: Option<String> = Option::deserialize(d)?;
        t.map(|t| super::from_b64u(&t).ok().and_then(|b| b.try_into().ok()).ok_or_else(|| serde::de::Error::custom("bad length"))).transpose()
    }
}

pub mod b64_vec {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::b64u(v))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        super::from_b64u(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

pub mod b64_32_vec {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &[[u8; 32]], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(v.iter().map(|h| super::b64u(h)))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<[u8; 32]>, D::Error> {
        Vec::<String>::deserialize(d)?.iter().map(|t| super::from_b64u(t).ok().and_then(|b| b.try_into().ok()).ok_or_else(|| serde::de::Error::custom("bad length"))).collect()
    }
}

pub mod b64_32_map {
    use super::DeviceId;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::collections::BTreeMap;
    pub fn serialize<S: Serializer>(v: &BTreeMap<DeviceId, [u8; 32]>, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(v.iter().map(|(k, h)| (k.to_string(), super::b64u(h))))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<DeviceId, [u8; 32]>, D::Error> {
        BTreeMap::<String, String>::deserialize(d)?
            .into_iter()
            .map(|(k, t)| Ok((k.parse().map_err(serde::de::Error::custom)?, super::from_b64u(&t).ok().and_then(|b| b.try_into().ok()).ok_or_else(|| serde::de::Error::custom("bad length"))?)))
            .collect()
    }
}
