//! What goes between the app and its add-on, a program of its own the app started: two anonymous pipes (the program's standard
//! input and output), inherited by it and named nowhere, so that there is nothing for another program to open; never a port.
//!
//! **A frame** is a length (four bytes, little-endian, at most [`MOST`]) and that many bytes of JSON, one [`FromApp`] or
//! [`FromAddOn`]. Anything else (too long, not JSON, not one of these, a number out of order) ends the connection, and with it the
//! add-on's session: what it held is released by the host, and the program is ended.
//!
//! **The beginning.** The app speaks first: its protocol, a secret made for this run alone, its word ([`Authority`]). The add-on
//! answers with the protocols it speaks and that very secret, or is not spoken to.
//!
//! **What is numbered**, as these can arrive late or the other way round:
//! - Each ask of the add-on's has the next number, and the number of the latest word of the app's it has ([`FromAddOn::Ask`]). An
//!   effect asked under a word since taken back ([`Authority::withdrawn`]) is refused ([`super::host::Refusal::Stale`]), before
//!   the host judges it as it judges everything, as it happens.
//! - Each of the app's words has its revision, whichever way it comes: told ([`FromApp::Word`]), answered, or with an order. The
//!   add-on goes by the latest.
//! - Orders come one after the other, and each is answered when it is done ([`FromAddOn::Done`]): from a Pause or a Stop, when
//!   nothing the add-on sent is down.
//! - The camera's lease has its number and its stage ([`super::host::CameraLease`]).
//!
//! **Nothing is permitted here.** What the host would refuse in the app's own process it refuses here: this end of the wire only
//! hands on ([`answer`]), and knows which session the connection is.

pub mod addon;
pub mod app;

use crate::host::*;
use crate::shown::{Order, Said};
use orbiters_core::settings::{Photo3dLength, PictureMode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Write};
use std::time::Duration;

/// The protocol this app speaks: what a package's signed manifest must hold ([`hostProtocol`], `min` to `max`).
pub const PROTOCOL: u32 = 1;
/// The longest frame: a picture of the game's window, in Base64, has room.
pub const MOST: usize = 24 << 20;
/// How long the other end has to say its first words.
pub const FIRST_WORDS: Duration = Duration::from_secs(15);

/// What the app says.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FromApp {
    /// The first words.
    Welcome { protocol: u32, secret: String, app: String, language: String, word: Authority },
    /// The answer to an ask: what that request answers, or why not.
    Answer { id: u64, answer: Result<Value, Refusal> },
    /// The app's word changed.
    Word { word: Authority },
    /// The person asks.
    Order { id: u64, order: Order, word: Standing },
    /// A client asks, through the front door.
    Mcp { id: u64, ask: McpAsk },
    /// The client that made that request went away.
    Gone { id: u64 },
    /// The language the person reads, from now on.
    Language { tag: String },
    /// The app quits: let everything go, and end.
    Quit,
}

/// What the add-on says.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FromAddOn {
    /// The first words: the protocols it speaks, the secret it was given, its own version.
    Hello { min: u32, max: u32, secret: String, version: String },
    /// A request of the host, under the app's word `word`. Each has a higher number than the one before.
    Ask { id: u64, word: u64, ask: Ask },
    /// That order is done.
    Done { id: u64 },
    /// The answer to a client's request.
    Mcp { id: u64, answer: Value },
    /// What it says of itself, whole, each time it changed.
    Said { said: Said },
}

/// A request of [`Host`], one for each of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    Authority,
    State,
    PausePressed,
    Worlds { query: WorldQuery, page: usize },
    WorldGroups,
    CreatePrivateInstance { world: String, region: String },
    ReserveStart { own: Option<GameHandle> },
    AbandonStart { lease: LeaseHandle },
    StartReady,
    StartGame { lease: Option<LeaseHandle>, start: Start },
    ResumeGame { profile: u32 },
    Game { game: GameHandle },
    CloseGame { game: GameHandle },
    ReleaseGame { game: GameHandle },
    StartCapture { game: GameHandle, length: Photo3dLength, mode: PictureMode },
    StopCapture { capture: CaptureHandle },
    Capture { capture: CaptureHandle },
    Captures,
    Camera { game: GameHandle },
    PlaceCamera { game: GameHandle, pose: [f32; 6] },
    Environment,
    SetEnvironment { development: bool },
    Publish { capture: CaptureHandle, public: bool },
    Published { capture: CaptureHandle },
    FreeCapture { capture: CaptureHandle, everything: bool },
    CaptureSize { capture: CaptureHandle },
    Space,
    Labels { world: String, refresh: bool },
    Label { world: String, label: String, on: bool, reason: Option<String> },
    WorldMedia { world: String },
    ShareMedia { media: Vec<MediaHandle> },
    ProjectsChanged,
}

impl Ask {
    /// Whether it does something, or only reads, ends or gives back: what is done is asked for under the app's word now.
    pub fn acts(&self) -> bool {
        match self {
            Self::Authority | Self::State | Self::PausePressed | Self::Worlds { .. } | Self::WorldGroups | Self::AbandonStart { .. } | Self::StartReady | Self::Game { .. } => false,
            Self::CloseGame { .. } | Self::ReleaseGame { .. } | Self::StopCapture { .. } | Self::Capture { .. } | Self::Captures | Self::Camera { .. } | Self::Environment => false,
            Self::Published { .. } | Self::CaptureSize { .. } | Self::Space | Self::Labels { refresh: false, .. } | Self::WorldMedia { .. } => false,
            Self::CreatePrivateInstance { .. } | Self::ReserveStart { .. } | Self::StartGame { .. } | Self::ResumeGame { .. } | Self::StartCapture { .. } | Self::PlaceCamera { .. } => true,
            Self::SetEnvironment { .. } | Self::Publish { .. } | Self::FreeCapture { .. } | Self::Labels { refresh: true, .. } | Self::Label { .. } | Self::ShareMedia { .. } | Self::ProjectsChanged => true,
        }
    }
}

/// What a client asks through the front door ([`crate::front_door::Answers`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum McpAsk {
    Info,
    Instructions,
    Tools,
    Resources,
    Resource { uri: Option<String> },
    Prompts,
    Prompt { name: Option<String>, arguments: Value },
    Call { name: String, arguments: Value },
    Heard { name: Option<String> },
}

/// The host's answer to `ask`, which was made under the app's word `under`.
pub fn answer(host: &dyn Host, under: u64, ask: Ask) -> Result<Value, Refusal> {
    if ask.acts() {
        let word = host.authority();
        if under < word.withdrawn {
            return Err(Refusal::Stale);
        }
    }
    fn said<T: Serialize>(value: T) -> Result<Value, Refusal> {
        serde_json::to_value(value).map_err(|_| Refusal::Failed("what it answers cannot be sent".into())) // i18n: not shown (the add-on reads it)
    }
    match ask {
        Ask::Authority => said(host.authority()),
        Ask::State => said(host.state()),
        Ask::PausePressed => said(host.pause_pressed()),
        Ask::Worlds { query, page } => said(host.worlds(&query, page)?),
        Ask::WorldGroups => said(host.world_groups()?),
        Ask::CreatePrivateInstance { world, region } => said(host.create_private_instance(&world, &region)?),
        Ask::ReserveStart { own } => said(host.reserve_start(own.as_ref())?),
        Ask::AbandonStart { lease } => said(host.abandon_start(&lease)?),
        Ask::StartReady => said(host.start_ready()),
        Ask::StartGame { lease, start } => said(host.start_game(lease, &start)?),
        Ask::ResumeGame { profile } => said(host.resume_game(profile)?),
        Ask::Game { game } => said(host.game(&game)?),
        Ask::CloseGame { game } => said(host.close_game(&game)?),
        Ask::ReleaseGame { game } => said(host.release_game(&game)?),
        Ask::StartCapture { game, length, mode } => said(host.start_capture(&game, length, mode)?),
        Ask::StopCapture { capture } => said(host.stop_capture(&capture)?),
        Ask::Capture { capture } => said(host.capture(&capture)?),
        Ask::Captures => said(host.captures()),
        Ask::Camera { game } => said(host.camera(&game)?),
        Ask::PlaceCamera { game, pose } => said(host.place_camera(&game, pose)?),
        Ask::Environment => said(host.environment()),
        Ask::SetEnvironment { development } => said(host.set_environment(development)?),
        Ask::Publish { capture, public } => said(host.publish(&capture, public)?),
        Ask::Published { capture } => said(host.published(&capture)?),
        Ask::FreeCapture { capture, everything } => said(host.free_capture(&capture, everything)?),
        Ask::CaptureSize { capture } => said(host.capture_size(&capture)?),
        Ask::Space => said(host.space()),
        Ask::Labels { world, refresh } => said(host.labels(&world, refresh)?),
        Ask::Label { world, label, on, reason } => said(host.label(&world, &label, on, reason)?),
        Ask::WorldMedia { world } => said(host.world_media(&world)?),
        Ask::ShareMedia { media } => said(host.share_media(&media)?),
        Ask::ProjectsChanged => {
            host.projects_changed();
            said(())
        }
    }
}

/// Writes one frame.
pub fn write<T: Serialize>(out: &mut dyn Write, message: &T) -> std::io::Result<()> {
    out.write_all(&frame(message)?)?;
    out.flush()
}

/// One frame, whole.
fn frame<T: Serialize>(message: &T) -> std::io::Result<Vec<u8>> {
    let body = serde_json::to_vec(message).map_err(std::io::Error::other)?;
    if body.len() > MOST {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    // In one piece: two threads' frames never mix, and a frame is never left half said by an error between its parts.
    let mut frame = Vec::with_capacity(body.len() + 4);
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

/// Reads one frame; `None` when the other end is gone.
pub fn read<T: DeserializeOwned>(from: &mut dyn Read) -> std::io::Result<Option<T>> {
    let mut length = [0u8; 4];
    match from.read_exact(&mut length) {
        Ok(()) => {}
        Err(e) if matches!(e.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::BrokenPipe) => return Ok(None),
        Err(e) => return Err(e),
    }
    let length = u32::from_le_bytes(length) as usize;
    if length > MOST {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0u8; length];
    from.read_exact(&mut body)?;
    serde_json::from_slice(&body).map(Some).map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests;
