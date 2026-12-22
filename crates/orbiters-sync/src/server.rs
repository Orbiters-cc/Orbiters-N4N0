//! What a device asks of the server (`/n4n0/devices`, contracts `Docs/n4n0-devices.md` v2), as one trait: the desktop's HTTPS
//! client implements it, [`crate::mem::MemServer`] is the honest reference the model test runs against, and the model test's
//! adversary wraps it. Every call is made as one device of one (environment, member): the connection knows which.

use crate::enc::Hash;
use crate::ids::DeviceId;
use crate::keys::Sig;
use crate::log::Entry;
use crate::pairing::Session;
use crate::wire::{Envelope, Item};
use serde::{Deserialize, Serialize};

/// A failure the server answered, or none at all.
#[derive(Clone, Debug, PartialEq)]
pub enum Fail {
    /// The log moved on meanwhile (append), or the item changed (put: what is stored).
    Conflict(Option<Box<Item>>),
    /// Refused, with the server's code (`not_member`, `pairing_order`, `grant`, `gate`…).
    Refused(String),
    /// Nothing answered.
    Unreachable,
    /// This device's state could not be kept before the step that needed it (a disk refusing a write), or — in the model
    /// test — the process stopped there. Nothing after that point was done.
    Stopped,
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fail::Conflict(_) => f.write_str("conflict"),
            Fail::Refused(c) => write!(f, "refused: {c}"),
            Fail::Unreachable => f.write_str("unreachable"),
            Fail::Stopped => f.write_str("stopped"),
        }
    }
}

impl std::error::Error for Fail {}

/// A start over waiting its 24 hours (DESIGN-V2 §5): which device asked, and when it takes effect (Unix ms).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingReset {
    pub by: DeviceId,
    #[serde(default)]
    pub name: String,
    #[serde(with = "crate::ids::b64_32")]
    pub genesis: Hash,
    pub effective_at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogView {
    #[serde(default)]
    pub recoverable: bool,
    #[serde(default)]
    pub revoked: bool,
    /// The log's genesis hash (`None`: the member has no log).
    #[serde(default, with = "crate::ids::b64_32_opt")]
    pub genesis: Option<Hash>,
    pub entries: Vec<Entry>,
    #[serde(default)]
    pub pending_reset: Option<PendingReset>,
    /// The server's clock (Unix ms) when it answered: devices judge expiry by it, never by their own (DESIGN-V2 A16).
    #[serde(default)]
    pub now: u64,
    /// The highest write sequence the server applied for the asking device in this log (A26): a device whose own file gave
    /// fewer was restored from an earlier copy. `None` from a server that does not say.
    #[serde(default)]
    pub floor: Option<u64>,
    /// The highest file mark this device told before this request (A32).
    #[serde(default)]
    pub mark: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// Each item with the server's change counter (a resume hint only).
    pub items: Vec<(u64, Item)>,
    pub cursor: u64,
    pub more: bool,
    #[serde(default)]
    pub now: u64,
}

/// A write the server took: its change counter, and whether this operation id had been taken before (a retry after a lost
/// answer: nothing was written again).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Put {
    pub counter: u64,
    pub replay: bool,
    /// The highest write sequence applied for this device (A26): with a replay answered without a receipt (`counter` 0), it
    /// tells a retry of this device's own applied write (`floor` within what its file gave) from a restored file's.
    #[serde(default)]
    pub floor: u64,
}

/// What a one-time code confirms (amendment A4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantOp {
    Genesis,
    Reset,
}

/// A step of a pairing session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Commit(Hash),
    Nonce([u8; 32]),
    Reveal([u8; 32]),
    Confirm(Sig),
    Cancel,
}

pub trait Server {
    /// The log after `after` (`None`: all of it), its genesis, and a start over waiting.
    /// `mark`: the last state this device's file kept (A32): the server remembers the highest it was told; a device whose
    /// file is below it was restored from an earlier copy.
    fn log(&mut self, after: Option<u64>, mark: u64) -> Result<LogView, Fail>;
    /// Appends entries made at the server's head (compare-and-set), with the envelopes they bring, in one transaction; an
    /// `add` also names its pairing session.
    fn append(&mut self, entries: &[Entry], envelopes: &[Envelope], pairing: Option<&[u8; 16]>) -> Result<(), Fail>;
    /// A first log, or a start over (a new log), confirmed by the one-time `code` sent for that op.
    fn genesis(&mut self, entry: &Entry, envelope: &Envelope, op: GrantOp, code: &str) -> Result<(), Fail>;
    /// Asks for the one-time code of `op` (by email).
    fn request_code(&mut self, op: GrantOp) -> Result<(), Fail>;
    /// A member's answer to a waiting start over: `accept` makes it immediate, else it is cancelled. Signed.
    fn answer_reset(&mut self, accept: bool, genesis: &Hash, sig: &Sig) -> Result<(), Fail>;
    /// The envelopes sealed to this device.
    fn envelopes(&mut self) -> Result<Vec<Envelope>, Fail>;
    fn items(&mut self, after: u64) -> Result<Page, Fail>;
    /// Writes `item` (version `expected + 1`) if what is stored for its id has version `expected` (0: none), once per `op`: the
    /// same operation id again answers its first receipt without writing.
    /// `seq`: this device's write sequence; one at or below the highest the server applied for this device is answered as a
    /// replay, never applied (A20).
    fn put(&mut self, expected: u64, item: &Item, op: &str, seq: u64) -> Result<Put, Fail>;
    /// Opens this (not yet member) device's pairing session; any earlier one of it is cancelled.
    fn pairing_open(&mut self, name: &str, platform: &str) -> Result<Session, Fail>;
    /// The sessions this device takes part in or may approve.
    fn pairings(&mut self) -> Result<Vec<Session>, Fail>;
    fn pairing_step(&mut self, session: &[u8; 16], step: Step) -> Result<(), Fail>;
}

/// The bytes a member signs to answer a waiting start over.
pub fn reset_answer_bytes(ctx: &crate::log::Ctx, genesis: &Hash, accept: bool) -> Vec<u8> {
    crate::enc::Enc::new("orbiters-reset-answer/2").str(&ctx.env).u64(ctx.member).bytes(genesis).flag(accept).done()
}
