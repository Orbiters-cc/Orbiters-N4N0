//! What the two computers say. A request names an avatar by VRChat's id, or a version it was told of, a section and numbers: never a
//! path, and nothing it says becomes one.
use orbiters_character::packed::FORMAT;
use serde::{Deserialize, Serialize};

pub type Version = [u8; 32];
/// The most of a section in one answer: about 70 ms of a 100 Mbit/s line.
pub const PIECE: u32 = 768 << 10;

#[derive(Debug, Serialize, Deserialize)]
pub enum Ask {
    Look { avatar: String, have: Option<Version> },
    Bytes { version: Version, section: u16, offset: u32, len: u32 },
}

/// What a computer has of an avatar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Of {
    /// Its project was chosen by hand there.
    pub chosen: bool,
    /// When the avatar was saved, in seconds since 1970.
    pub saved: u64,
    /// The project changed since, and it is being packed again.
    pub making: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// What was said to be there already is what this computer has.
    Same(Of),
    /// An `orbiters_character::packed::List`, as it is written.
    List(Of, Vec<u8>),
    Nothing,
    Making,
    /// A game runs there, and nothing of it is packed.
    Playing,
    /// Its project cannot be read there.
    Failed,
    /// Not now: asked again shortly.
    Later,
    /// No longer the version there.
    Gone,
    #[serde(skip)]
    Bytes(Vec<u8>),
}

/// What an answer turned out to be.
pub enum Read {
    Of(Answer),
    /// The other app packs avatars another way: its number.
    Format(u32),
    Broken,
}

pub fn ask(a: &Ask) -> Vec<u8> {
    postcard::to_extend(a, FORMAT.to_le_bytes().to_vec()).unwrap_or_default()
}

/// `None`: of another format, or nothing that can be read.
pub fn asked(b: &[u8]) -> Option<Ask> {
    let (format, b) = b.split_first_chunk::<4>()?;
    let (ask, rest) = postcard::take_from_bytes(b).ok()?;
    (u32::from_le_bytes(*format) == FORMAT && rest.is_empty()).then_some(ask)
}

/// The number first, whatever else changes: two apps that do not understand each other can at least say so.
pub fn answer(a: Answer) -> Vec<u8> {
    let mut out = FORMAT.to_le_bytes().to_vec();
    match a {
        Answer::Bytes(b) => {
            out.push(1);
            out.extend(b);
            out
        }
        a => {
            out.push(0);
            postcard::to_extend(&a, out).unwrap_or_default()
        }
    }
}

pub fn answered(b: &[u8]) -> Read {
    let Some((format, b)) = b.split_first_chunk::<4>() else { return Read::Broken };
    let format = u32::from_le_bytes(*format);
    if format != FORMAT {
        return Read::Format(format);
    }
    match b.split_first() {
        Some((1, bytes)) => Read::Of(Answer::Bytes(bytes.into())),
        Some((0, b)) => match postcard::take_from_bytes(b) {
            Ok((a, [])) => Read::Of(a),
            _ => Read::Broken,
        },
        _ => Read::Broken,
    }
}
