//! Adding a device (DESIGN-V2 §4): one pairing session, one use, a commit-reveal whose transcript both devices freeze, and both
//! confirmations before the new device exists in the log.
//!
//! 1. The new device N opens a session (its key, its claimed name and platform): `offered`.
//! 2. An approver A commits: `commit = H(env, member, session, A, N, rA)`: `committed`.
//! 3. N answers with `rN`: `answered`. 4. A reveals `rA`: `revealed` (it must open the commitment).
//! 5. N signs the transcript after the person pressed **Same code**: `confirmed_new`.
//! 6. A writes the `add` entry carrying the transcript hash (after the person pressed **Add**), with N's envelope: `done`.
//!
//! The code both show: 6 digits of `H(env, member, session, A, N, name, platform, commit, rN, rA)` (the transcript hash).

use crate::enc::{Enc, Hash};
use crate::ids::DeviceId;
use crate::keys::{verify, DeviceKey, Sig};
use crate::log::Ctx;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairState {
    Offered,
    Committed,
    Answered,
    Revealed,
    ConfirmedNew,
    Done,
    Cancelled,
    Expired,
}

/// A pairing session as the server holds it (nothing in it is believed but what the frozen local copy agrees with).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    #[serde(with = "crate::ids::b64_16")]
    pub id: [u8; 16],
    pub new_device: DeviceId,
    pub name: String,
    pub platform: String,
    #[serde(default)]
    pub approver: Option<DeviceId>,
    #[serde(default, with = "crate::ids::b64_32_opt")]
    pub commit: Option<Hash>,
    #[serde(default, with = "crate::ids::b64_32_opt")]
    pub nonce: Option<[u8; 32]>,
    #[serde(default, with = "crate::ids::b64_32_opt")]
    pub opening: Option<[u8; 32]>,
    #[serde(default, with = "crate::ids::b64_64_opt")]
    pub confirm: Option<Sig>,
    pub state: PairState,
}

pub fn commitment(ctx: &Ctx, sid: &[u8; 16], approver: &DeviceId, new: &DeviceId, opening: &[u8; 32]) -> Hash {
    Enc::new("orbiters-pair-commit/2").str(&ctx.env).u64(ctx.member).bytes(sid).bytes(approver.as_bytes()).bytes(new.as_bytes()).bytes(opening).hash()
}

/// The transcript hash: everything both devices saw. The `add` entry and the new device's envelope carry it.
#[allow(clippy::too_many_arguments)]
pub fn transcript(ctx: &Ctx, sid: &[u8; 16], approver: &DeviceId, new: &DeviceId, name: &str, platform: &str, commit: &Hash, nonce: &[u8; 32], opening: &[u8; 32]) -> Hash {
    Enc::new("orbiters-pair-transcript/2")
        .str(&ctx.env)
        .u64(ctx.member)
        .bytes(sid)
        .bytes(approver.as_bytes())
        .bytes(new.as_bytes())
        .str(name)
        .str(platform)
        .bytes(commit)
        .bytes(nonce)
        .bytes(opening)
        .hash()
}

/// The six digits of a transcript.
pub fn code(t: &Hash) -> String {
    format!("{:06}", u32::from_be_bytes([t[0], t[1], t[2], t[3]]) % 1_000_000)
}

fn confirm_bytes(ctx: &Ctx, t: &Hash) -> Vec<u8> {
    Enc::new("orbiters-pair-confirm/2").str(&ctx.env).u64(ctx.member).bytes(t).done()
}

/// The new device's "Same code": its signature over the transcript.
pub fn confirm(ctx: &Ctx, key: &DeviceKey, t: &Hash) -> Sig {
    key.sign(&confirm_bytes(ctx, t))
}

pub fn confirmed(ctx: &Ctx, new: &DeviceId, t: &Hash, sig: &Sig) -> bool {
    verify(new, &confirm_bytes(ctx, t), sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transcript_binds_every_value_and_its_place() {
        let ctx = Ctx { env: "production".into(), member: 1 };
        let (a, n) = (DeviceId::from_bytes([1; 32]), DeviceId::from_bytes([2; 32]));
        let sid = [7; 16];
        let c = commitment(&ctx, &sid, &a, &n, &[3; 32]);
        let t = transcript(&ctx, &sid, &a, &n, "PC", "windows", &c, &[4; 32], &[3; 32]);
        assert_eq!(code(&t).len(), 6);
        for other in [
            transcript(&ctx, &[8; 16], &a, &n, "PC", "windows", &c, &[4; 32], &[3; 32]),
            transcript(&ctx, &sid, &n, &a, "PC", "windows", &c, &[4; 32], &[3; 32]),
            transcript(&ctx, &sid, &a, &n, "PC2", "windows", &c, &[4; 32], &[3; 32]),
            transcript(&ctx, &sid, &a, &n, "PC", "windows", &c, &[5; 32], &[3; 32]),
            transcript(&Ctx { env: "development".into(), member: 1 }, &sid, &a, &n, "PC", "windows", &c, &[4; 32], &[3; 32]),
        ] {
            assert_ne!(other, t);
        }
        let k = DeviceKey::generate();
        let s = confirm(&ctx, &k, &t);
        assert!(confirmed(&ctx, &k.id(), &t, &s));
        assert!(!confirmed(&ctx, &k.id(), &[0; 32], &s));
    }
}
