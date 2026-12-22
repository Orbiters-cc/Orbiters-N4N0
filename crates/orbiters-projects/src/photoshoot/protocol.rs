//! Wire framing, HMAC proof verification, and typed messages shared with Unity's `PhotoshootRemoteProtocol.cs`.

use anyhow::{bail, Context};
use ring::hmac;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::Read;

/// ASCII `"OPS1"` little-endian (`0x3153504F`).
pub const MAGIC: u32 = 0x3153_504F;
pub const VERSION: u8 = 1;
pub const PROOF_TYPE: u8 = 0;
pub const HEADER_BYTES: usize = 12;
pub const MAX_TOKEN_BYTES: usize = 256;
pub const MAX_PAYLOAD_BYTES: usize = 32 * 1024 * 1024;
/// A live picture asked for, and sent, as its RGBA bytes, the top row first: encoding and decoding it for the same computer was most
/// of its time (batch 1233).
pub const RAW_PIXELS: &str = "rgba8"; // i18n: not shown (protocol key)
const PROOF_LABEL: &[u8] = b"Orbiters live link proof"; // i18n: not shown (HMAC wire protocol label)

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameType {
    // Client -> Unity
    Hello = 1,
    OpenAvatar = 2,
    Render = 3,
    ApplyPreset = 4,
    BeginTurn = 5,
    ResetFraming = 6,
    AddPose = 7,
    RemovePose = 8,
    AddBackground = 9,
    RemoveBackground = 10,
    Capture = 11,
    KeepArrangement = 12,
    Ping = 13,
    Bye = 14,
    /// The studio player reads its pose and background library again ([`ReloadLibraryPayload`]).
    ReloadLibrary = 15,
    /// The studio player readies an avatar's build ahead of opening it ([`PrepareBundlePayload`]).
    PrepareBundle = 16,

    // Unity -> Client
    Welcome = 101,
    Catalog = 102,
    Frame = 103,
    Swatch = 104,
    Captured = 105,
    StateUpdated = 106,
    Error = 107,
    Pong = 108,
    /// The studio player asks N4N0 to add or remove library files ([`LibraryChangePayload`]).
    LibraryChange = 109,
    /// A build readied ([`PreparedPayload`]).
    Prepared = 110,
}

impl FrameType {
    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            1 => Some(Self::Hello),
            2 => Some(Self::OpenAvatar),
            3 => Some(Self::Render),
            4 => Some(Self::ApplyPreset),
            5 => Some(Self::BeginTurn),
            6 => Some(Self::ResetFraming),
            7 => Some(Self::AddPose),
            8 => Some(Self::RemovePose),
            9 => Some(Self::AddBackground),
            10 => Some(Self::RemoveBackground),
            11 => Some(Self::Capture),
            12 => Some(Self::KeepArrangement),
            13 => Some(Self::Ping),
            14 => Some(Self::Bye),
            15 => Some(Self::ReloadLibrary),
            16 => Some(Self::PrepareBundle),
            101 => Some(Self::Welcome),
            102 => Some(Self::Catalog),
            103 => Some(Self::Frame),
            104 => Some(Self::Swatch),
            105 => Some(Self::Captured),
            106 => Some(Self::StateUpdated),
            107 => Some(Self::Error),
            108 => Some(Self::Pong),
            109 => Some(Self::LibraryChange),
            110 => Some(Self::Prepared),
            _ => None,
        }
    }
}

/// Decoded wire frame before JSON/binary interpretation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawFrame {
    pub frame_type: u8,
    pub token: String,
    pub payload: Vec<u8>,
}

/// Encodes one `LiveLinkFormat` frame: `u32 magic, u8 version, u8 type, u16 token_len, u32 payload_len, token, payload`.
pub fn encode_frame(frame_type: u8, token: &str, payload: &[u8]) -> anyhow::Result<Vec<u8>> {
    let tb = token.as_bytes();
    if tb.len() > MAX_TOKEN_BYTES {
        bail!("token exceeds maximum length"); // i18n: not shown (wire protocol invariant)
    }
    if payload.len() > MAX_PAYLOAD_BYTES {
        bail!("payload exceeds maximum length"); // i18n: not shown (wire protocol invariant)
    }
    let mut out = Vec::with_capacity(HEADER_BYTES + tb.len() + payload.len());
    out.extend_from_slice(&MAGIC.to_le_bytes());
    out.push(VERSION);
    out.push(frame_type);
    out.extend_from_slice(&(tb.len() as u16).to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(tb);
    out.extend_from_slice(payload);
    Ok(out)
}

/// Validates and parses the 12-byte header. Accepts `PROOF_TYPE` (0) as well as known `FrameType`s.
pub fn decode_header(header: &[u8; HEADER_BYTES]) -> anyhow::Result<(u8, usize, usize)> {
    let magic = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let version = header[4];
    let frame_type = header[5];
    let token_len = u16::from_le_bytes([header[6], header[7]]) as usize;
    let payload_len = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
    if magic != MAGIC {
        bail!("unexpected protocol magic"); // i18n: not shown (wire protocol invariant)
    }
    if version != VERSION {
        bail!("unsupported protocol version"); // i18n: not shown (wire protocol invariant)
    }
    if frame_type != PROOF_TYPE && FrameType::from_byte(frame_type).is_none() {
        bail!("unknown frame type"); // i18n: not shown (wire protocol invariant)
    }
    if token_len > MAX_TOKEN_BYTES || payload_len > MAX_PAYLOAD_BYTES {
        bail!("frame length exceeds limit"); // i18n: not shown (wire protocol invariant)
    }
    Ok((frame_type, token_len, payload_len))
}

/// Reads one complete wire frame from `reader`.
pub fn read_frame<R: Read>(reader: &mut R) -> anyhow::Result<RawFrame> {
    let mut header = [0u8; HEADER_BYTES];
    reader.read_exact(&mut header)?;
    let (frame_type, token_len, payload_len) = decode_header(&header)?;
    let mut token_bytes = vec![0u8; token_len];
    reader.read_exact(&mut token_bytes)?;
    let token = String::from_utf8(token_bytes).context("invalid utf-8 token")?; // i18n: not shown (wire protocol invariant)
    let mut payload = vec![0u8; payload_len];
    reader.read_exact(&mut payload)?;
    Ok(RawFrame { frame_type, token, payload })
}

/// Computes `LiveLinkFormat.Proof`: HMAC-SHA256(token, `"Orbiters live link proof" || magic_le || port_le || nonce`).
pub fn compute_proof(token: &str, port: u16, nonce: &[u8]) -> [u8; 32] {
    let key = hmac::Key::new(hmac::HMAC_SHA256, token.as_bytes());
    let mut msg = Vec::with_capacity(PROOF_LABEL.len() + 4 + 2 + nonce.len());
    msg.extend_from_slice(PROOF_LABEL);
    msg.extend_from_slice(&MAGIC.to_le_bytes());
    msg.extend_from_slice(&port.to_le_bytes());
    msg.extend_from_slice(nonce);
    let tag = hmac::sign(&key, &msg);
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

/// Verifies `received` against the expected proof in constant time.
pub fn verify_proof(token: &str, port: u16, nonce: &[u8], received: &[u8]) -> bool {
    let key = hmac::Key::new(hmac::HMAC_SHA256, token.as_bytes());
    let mut msg = Vec::with_capacity(PROOF_LABEL.len() + 4 + 2 + nonce.len());
    msg.extend_from_slice(PROOF_LABEL);
    msg.extend_from_slice(&MAGIC.to_le_bytes());
    msg.extend_from_slice(&port.to_le_bytes());
    msg.extend_from_slice(nonce);
    hmac::verify(&key, &msg, received).is_ok()
}

/// Packs a binary frame payload: `u32_le meta_json_len || meta_json || image_bytes`.
pub fn encode_binary(meta: &impl Serialize, image: &[u8]) -> anyhow::Result<Vec<u8>> {
    let json = serde_json::to_vec(meta)?;
    let mut out = Vec::with_capacity(4 + json.len() + image.len());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(image);
    Ok(out)
}

/// Unpacks a binary frame payload into `(meta, image_bytes)`.
pub fn decode_binary<T: DeserializeOwned>(payload: &[u8]) -> anyhow::Result<(T, Vec<u8>)> {
    if payload.len() < 4 {
        bail!("truncated binary payload"); // i18n: not shown (wire protocol invariant)
    }
    let meta_len = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
    if 4 + meta_len > payload.len() {
        bail!("invalid binary metadata length"); // i18n: not shown (wire protocol invariant)
    }
    let meta: T = serde_json::from_slice(&payload[4..4 + meta_len])?;
    let image = payload[4 + meta_len..].to_vec();
    Ok((meta, image))
}

// ---- Endpoint & Attach files --------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EndpointInfo {
    pub protocol: u8,
    pub pid: u32,
    pub port: u16,
    pub token: String,
    pub mode: String,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub project_path: String,
    #[serde(default)]
    pub unity_version: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AttachRequest {
    pub session_id: String,
    pub endpoint_file: String,
    pub created_utc: String,
}

// ---- Photoshoot state DTOs (1:1 with PhotoshootRemoteProtocol.cs) -------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EffectValueDto {
    pub on: bool,
    pub amount: f32,
}

impl Default for EffectValueDto {
    fn default() -> Self {
        Self { on: false, amount: 0.5 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EffectsDto {
    #[serde(default)]
    pub bloom: EffectValueDto,
    #[serde(default)]
    pub halftone: EffectValueDto,
    #[serde(default)]
    pub ambient_occlusion: EffectValueDto,
    #[serde(default)]
    pub depth_of_field: EffectValueDto,
    #[serde(default)]
    pub chromatic_aberration: EffectValueDto,
    #[serde(default)]
    pub grain: EffectValueDto,
    #[serde(default)]
    pub lens_distortion: EffectValueDto,
    #[serde(default)]
    pub vignette: EffectValueDto,
    #[serde(default = "default_comic_colors")]
    pub comic_colors: i32,
    #[serde(default)]
    pub comic_dots: bool,
    #[serde(default = "default_comic_dot_size")]
    pub comic_dot_size: f32,
    /// Ink bleed: its amount is how far the ink bleeds (0 to 1). None from a Toolkit without it (before Ink bleed and
    /// Pencil): N4N0 then shows neither, rather than switches that would do nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink_bleed: Option<EffectValueDto>,
    /// How much of the picture turns to ink (0.2 to 0.9) and the paper's grain (0 to 1).
    #[serde(default = "default_ink_threshold")]
    pub ink_threshold: f32,
    #[serde(default = "default_ink_grain")]
    pub ink_grain: f32,
    /// The ink and paper: 0 black ink, 1 blue, 2 violet, 3 light on dark.
    #[serde(default)]
    pub ink_colors: i32,
    /// Pencil: its amount is the hatching (0 to 1); None as `ink_bleed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pencil: Option<EffectValueDto>,
    #[serde(default = "default_pencil_outline")]
    pub pencil_outline: f32,
    #[serde(default = "default_pencil_darkness")]
    pub pencil_darkness: f32,
    #[serde(default)]
    pub pencil_colors: i32,
    /// Depth of field's focus and lens. None from a Toolkit without them (its depth of field was one amount, focused on the
    /// eyes): N4N0 then shows that amount alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<LensDto>,
}

/// What depth of field focuses on and the lens it blurs with, as the 3D capture's edit has them.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct LensDto {
    /// One of the `FOCUS_*`.
    pub focus: i32,
    /// Where on the picture what is sharp lies, from its top left (0 to 1).
    pub point: [f32; 2],
    /// Metres from the camera (`FOCUS_DISTANCE`).
    pub distance: f32,
    /// 0 gaussian, then the lens's opening: 1 round, 2 hexagon, 3 pentagon, 4 octagon, 5 star.
    pub shape: i32,
    /// How much of the blur shows before the focus and behind it (0 to 1).
    pub near: f32,
    pub far: f32,
    /// How much lights out of focus outweigh what is around them (0 to 1).
    pub bokeh: f32,
}

/// The avatar's eyes (what the camera looks at), what lies under a point of the picture, a distance.
pub const FOCUS_EYES: i32 = 0;
pub const FOCUS_POINT: i32 = 1;
pub const FOCUS_DISTANCE: i32 = 2;
pub const MIN_FOCUS_DISTANCE: f32 = 0.1;
pub const MAX_FOCUS_DISTANCE: f32 = 50.0;

impl Default for LensDto {
    fn default() -> Self {
        Self { focus: FOCUS_EYES, point: [0.5, 0.5], distance: 2.0, shape: 1, near: 1.0, far: 1.0, bokeh: 0.5 }
    }
}

fn default_ink_threshold() -> f32 {
    0.65
}
fn default_ink_grain() -> f32 {
    0.4
}
fn default_pencil_outline() -> f32 {
    0.8
}
fn default_pencil_darkness() -> f32 {
    0.6
}

fn default_comic_colors() -> i32 {
    4
}
fn default_comic_dot_size() -> f32 {
    0.3
}

impl Default for EffectsDto {
    fn default() -> Self {
        Self {
            bloom: EffectValueDto::default(),
            halftone: EffectValueDto::default(),
            ambient_occlusion: EffectValueDto::default(),
            depth_of_field: EffectValueDto::default(),
            chromatic_aberration: EffectValueDto::default(),
            grain: EffectValueDto::default(),
            lens_distortion: EffectValueDto::default(),
            vignette: EffectValueDto::default(),
            comic_colors: 4,
            comic_dots: false,
            comic_dot_size: 0.3,
            ink_bleed: None,
            ink_threshold: default_ink_threshold(),
            ink_grain: default_ink_grain(),
            ink_colors: 0,
            pencil: None,
            pencil_outline: default_pencil_outline(),
            pencil_darkness: default_pencil_darkness(),
            pencil_colors: 0,
            lens: None,
        }
    }
}

impl EffectsDto {
    pub fn active_count(&self) -> usize {
        [
            self.bloom.on,
            self.halftone.on,
            self.ambient_occlusion.on,
            self.depth_of_field.on,
            self.chromatic_aberration.on,
            self.grain.on,
            self.lens_distortion.on,
            self.vignette.on,
            self.ink_bleed.as_ref().is_some_and(|v| v.on),
            self.pencil.as_ref().is_some_and(|v| v.on),
        ]
        .into_iter()
        .filter(|on| *on)
        .count()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TextDto {
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub font: String,
    #[serde(default = "default_text_center")]
    pub center: [f32; 2],
    #[serde(default = "default_text_size")]
    pub size: f32,
    #[serde(default = "default_white")]
    pub color: [f32; 4],
    #[serde(default = "default_text_style")]
    pub style: String,
}

fn default_text_center() -> [f32; 2] {
    [0.5, 0.8]
}
fn default_text_size() -> f32 {
    0.13
}
fn default_white() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}
fn default_text_style() -> String {
    "Outline".into() // i18n: not shown (protocol enum name)
}

impl Default for TextDto {
    fn default() -> Self {
        Self {
            value: String::new(),
            font: String::new(),
            center: default_text_center(),
            size: default_text_size(),
            color: default_white(),
            style: default_text_style(),
        }
    }
}

pub const DEFAULT_BG_COLOR: [f32; 4] = [48.0 / 255.0, 48.0 / 255.0, 48.0 / 255.0, 1.0];
pub const DEFAULT_REFSHEET_BG: [f32; 4] = [31.0 / 255.0, 31.0 / 255.0, 31.0 / 255.0, 1.0];
pub const MIN_ZOOM: f32 = 0.45;
pub const MAX_ZOOM: f32 = 20.0;
pub const DEFAULT_ZOOM: f32 = 1.35;
pub const MAX_TILT: f32 = 80.0;
pub const MAX_PLACEMENT: f32 = 2.0;
pub const MAX_AMBIENT: f32 = 3.0;
pub const MIN_REFSHEET_ZOOM: f32 = 0.5;
pub const MAX_REFSHEET_ZOOM: f32 = 4.0;
pub const MIN_TEXT_SIZE: f32 = 0.03;
pub const MAX_TEXT_SIZE: f32 = 0.45;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StateDto {
    #[serde(default)]
    pub body_pose_index: usize,
    #[serde(default)]
    pub background_index: usize,
    #[serde(default = "default_bg_color")]
    pub background_color: [f32; 4],
    #[serde(default)]
    pub light_preset_index: usize,
    #[serde(default = "default_one")]
    pub ambient_intensity: f32,
    #[serde(default)]
    pub framing_preset: Option<String>,
    #[serde(default = "default_zoom")]
    pub zoom: f32,
    #[serde(default)]
    pub placement: [f32; 2],
    #[serde(default)]
    pub rotation_degrees: f32,
    #[serde(default)]
    pub tilt_degrees: f32,
    #[serde(default = "default_pivot")]
    pub pivot: String,
    #[serde(default)]
    pub look_at_camera: bool,
    #[serde(default = "default_half")]
    pub look_with_eyes: f32,
    #[serde(default)]
    pub selected_face_blendshapes: Vec<String>,
    #[serde(default)]
    pub effects: EffectsDto,
    #[serde(default)]
    pub text: TextDto,
    #[serde(default)]
    pub ref_sheet_open: bool,
    #[serde(default = "default_refsheet_bg")]
    pub ref_sheet_background: [f32; 4],
    #[serde(default)]
    pub ref_sheet_side_faces_right: bool,
    #[serde(default = "default_one")]
    pub ref_sheet_zoom: f32,
    #[serde(default)]
    pub ref_sheet_lift: f32,
}

fn default_bg_color() -> [f32; 4] {
    DEFAULT_BG_COLOR
}
fn default_refsheet_bg() -> [f32; 4] {
    DEFAULT_REFSHEET_BG
}
fn default_one() -> f32 {
    1.0
}
fn default_half() -> f32 {
    0.5
}
fn default_zoom() -> f32 {
    DEFAULT_ZOOM
}
fn default_pivot() -> String {
    "Hips".into() // i18n: not shown (protocol enum name)
}

impl Default for StateDto {
    fn default() -> Self {
        Self {
            body_pose_index: 0,
            background_index: 0,
            background_color: DEFAULT_BG_COLOR,
            light_preset_index: 0,
            ambient_intensity: 1.0,
            framing_preset: None,
            zoom: DEFAULT_ZOOM,
            placement: [0.0, 0.0],
            rotation_degrees: 0.0,
            tilt_degrees: 0.0,
            pivot: default_pivot(),
            look_at_camera: false,
            look_with_eyes: 0.5,
            selected_face_blendshapes: Vec::new(),
            effects: EffectsDto::default(),
            text: TextDto::default(),
            ref_sheet_open: false,
            ref_sheet_background: DEFAULT_REFSHEET_BG,
            ref_sheet_side_faces_right: false,
            ref_sheet_zoom: 1.0,
            ref_sheet_lift: 0.0,
        }
    }
}

/// Whether two states represent the same photoshoot arrangement (matching `PhotoshootSetup.SameArrangement`).
pub fn same_arrangement(a: &StateDto, b: &StateDto) -> bool {
    let approx = |x: f32, y: f32| (x - y).abs() < 1e-3;
    let approx4 = |x: [f32; 4], y: [f32; 4]| x.iter().zip(y).all(|(p, q)| approx(*p, q));
    let mut sa: Vec<String> = a.selected_face_blendshapes.iter().map(|s| s.to_lowercase()).collect();
    let mut sb: Vec<String> = b.selected_face_blendshapes.iter().map(|s| s.to_lowercase()).collect();
    sa.sort();
    sb.sort();
    let same_framing = match (&a.framing_preset, &b.framing_preset) {
        (Some(pa), Some(pb)) => pa.eq_ignore_ascii_case(pb),
        (None, None) => approx(a.zoom, b.zoom) && approx(a.placement[0], b.placement[0]) && approx(a.placement[1], b.placement[1]),
        _ => false,
    };
    a.body_pose_index == b.body_pose_index
        && a.background_index == b.background_index
        && approx4(a.background_color, b.background_color)
        && a.light_preset_index == b.light_preset_index
        && approx(a.ambient_intensity, b.ambient_intensity)
        && same_framing
        && approx(a.rotation_degrees, b.rotation_degrees)
        && approx(a.tilt_degrees, b.tilt_degrees)
        && a.look_at_camera == b.look_at_camera
        && approx(a.look_with_eyes, b.look_with_eyes)
        && sa == sb
        && a.effects == b.effects
        && a.text.value == b.text.value
        && a.text.font == b.text.font
        && a.text.style == b.text.style
        && approx(a.text.size, b.text.size)
        && approx(a.text.center[0], b.text.center[0])
        && approx(a.text.center[1], b.text.center[1])
        && approx4(a.text.color, b.text.color)
}

// ---- Payloads -----------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HelloPayload {
    pub client: String,
    pub protocol: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenAvatarPayload {
    pub blueprint_id: String,
    pub scene: String,
    pub path: String,
    pub name: String,
    /// The studio player: the avatar's built bundle, the avatar's object in it (empty: the first), its project.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bundle: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub object_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project_path: String,
    /// Card pictures N4N0 keeps for this avatar already: the renderer does not render or send them again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cached_swatches: Vec<SwatchRefDto>,
}

/// One card picture, by its kind (`pose`, `light`, `background`) and its key as a Swatch frame names it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SwatchRefDto {
    pub kind: String,
    pub key: String,
}

/// `null` read as the default: a Toolkit's editor sends `"staged": null` (Newtonsoft writes an unset object so).
fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// Files the studio player leaves for N4N0 to put in place (it writes only into its own cache): each `from` copied to
/// its `to`, then each of `remove` deleted.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct StagedFiles {
    pub copy: Vec<StagedCopy>,
    pub remove: Vec<String>,
}
impl StagedFiles {
    pub fn is_empty(&self) -> bool {
        self.copy.is_empty() && self.remove.is_empty()
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct StagedCopy {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReloadLibraryPayload {
    pub kind: String,
    #[serde(default)]
    pub select: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PrepareBundlePayload {
    pub bundle: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryChangePayload {
    pub kind: String,
    #[serde(default)]
    pub select: String,
    #[serde(default)]
    pub files: StagedFiles,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PreparedPayload {
    pub bundle: String,
    pub ok: bool,
    #[serde(default)]
    pub cached: bool,
    /// How long the copy took: a fraction, as the player measures it.
    #[serde(default)]
    pub milliseconds: f64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub error: String,
    /// The names of the assets in the build (an SDK build's avatar is told by its id in one).
    #[serde(default)]
    pub assets: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RenderPayload {
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    pub interactive: bool,
    pub refit: bool,
    pub force_blendshapes: bool,
    /// [`RAW_PIXELS`]: the picture as it is, not encoded (Toolkits before 0.5.30 answer with a JPG or a PNG).
    #[serde(default)]
    pub pixels: String,
    pub state: StateDto,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApplyPresetPayload {
    pub seq: u64,
    pub preset: String,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub pixels: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SeqPayload {
    pub seq: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResetFramingPayload {
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub pixels: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PathPayload {
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AssetPathPayload {
    pub asset_path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CapturePayload {
    pub seq: u64,
    pub kind: String,
    pub save_to_project: bool,
    pub keep_arrangement: bool,
    pub state: StateDto,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KeepArrangementPayload {
    pub seq: u64,
    pub state: StateDto,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ByePayload {
    pub shutdown: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WelcomePayload {
    pub protocol: u8,
    pub mode: String,
    #[serde(default)]
    pub unity_version: String,
    #[serde(default)]
    pub project_path: String,
    /// `staged` from the studio player: project and library files come back as [`StagedFiles`].
    #[serde(default)]
    pub writes: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PoseItemDto {
    pub display_name: String,
    #[serde(default)]
    pub asset_path: String,
    #[serde(default)]
    pub custom: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LightItemDto {
    pub display_name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundItemDto {
    pub display_name: String,
    #[serde(default)]
    pub asset_path: String,
    #[serde(default)]
    pub solid_color: bool,
    #[serde(default)]
    pub custom: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BlendshapeItemDto {
    pub name: String,
    #[serde(default)]
    pub renderer_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FontItemDto {
    #[serde(default)]
    pub asset_path: String,
    pub family_name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPayload {
    pub avatar_name: String,
    #[serde(default)]
    pub blueprint_id: String,
    #[serde(default)]
    pub has_animator: bool,
    #[serde(default)]
    pub missing_arrangement: Option<String>,
    #[serde(default)]
    pub initial_state: StateDto,
    #[serde(default)]
    pub opened_state: StateDto,
    #[serde(default)]
    pub poses: Vec<PoseItemDto>,
    #[serde(default)]
    pub lights: Vec<LightItemDto>,
    #[serde(default)]
    pub backgrounds: Vec<BackgroundItemDto>,
    #[serde(default)]
    pub blendshapes: Vec<BlendshapeItemDto>,
    #[serde(default)]
    pub fonts: Vec<FontItemDto>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FrameMetaPayload {
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub ref_sheet: bool,
    #[serde(default)]
    pub state: StateDto,
    #[serde(default)]
    pub placement_per_frame: Option<[f32; 2]>,
    #[serde(default)]
    pub ref_sheet_lift_per_view: f32,
    #[serde(default)]
    pub text_bounds: Option<[f32; 4]>,
    #[serde(default)]
    pub shot_colors: Vec<[f32; 3]>,
    #[serde(default)]
    pub unsettled: bool,
    /// The distance in focus, in metres; 0 from a Toolkit that does not say.
    #[serde(default)]
    pub focus: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SwatchMetaPayload {
    pub kind: String,
    pub index: usize,
    pub key: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CapturedMetaPayload {
    pub seq: u64,
    pub kind: String,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub local_path: Option<String>,
    #[serde(default)]
    pub arrangement_saved: bool,
    #[serde(default)]
    pub warning: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub staged: StagedFiles,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StateUpdatedPayload {
    pub seq: u64,
    pub state: StateDto,
    #[serde(default)]
    pub placement_per_frame: Option<[f32; 2]>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub staged: StagedFiles,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ErrorPayload {
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A Toolkit without Ink bleed and Pencil sends effects without them: N4N0 reads none (and shows none); one with
    /// them sends them, and N4N0 sends them back as it got them.
    #[test]
    fn depth_of_fields_focus_and_lens_come_only_from_a_toolkit_that_has_them() {
        let older: EffectsDto = serde_json::from_str(r#"{"depthOfField":{"on":true,"amount":1.0}}"#).unwrap();
        assert!(older.depth_of_field.on && older.lens.is_none());
        // And nothing it does not know is sent back to it.
        assert!(serde_json::to_value(&older).unwrap().get("lens").is_none());
        let newer: EffectsDto = serde_json::from_str(
            r#"{"lens":{"focus":1,"point":[0.25,0.75],"distance":3.5,"shape":5,"near":0.5,"far":1.0,"bokeh":0.2}}"#,
        )
        .unwrap();
        let lens = LensDto { focus: FOCUS_POINT, point: [0.25, 0.75], distance: 3.5, shape: 5, near: 0.5, far: 1.0, bokeh: 0.2 };
        assert_eq!(newer.lens, Some(lens.clone()));
        assert_eq!(serde_json::from_value::<EffectsDto>(serde_json::to_value(&newer).unwrap()).unwrap().lens, Some(lens));
    }

    #[test]
    fn ink_bleed_and_pencil_come_only_from_a_toolkit_that_has_them() {
        let older: EffectsDto = serde_json::from_str(r#"{"bloom":{"on":true,"amount":1.2},"comicColors":5}"#).unwrap();
        assert!(older.ink_bleed.is_none() && older.pencil.is_none());
        assert_eq!((older.ink_threshold, older.pencil_outline), (0.65, 0.8));
        assert!(!serde_json::to_string(&older).unwrap().contains("inkBleed"));
        let newer: EffectsDto = serde_json::from_str(
            r#"{"inkBleed":{"on":true,"amount":0.8},"inkThreshold":0.4,"inkGrain":0.9,"inkColors":2,"pencil":{"on":false,"amount":0.35},"pencilOutline":0.3,"pencilDarkness":0.95,"pencilColors":3}"#,
        )
        .unwrap();
        assert_eq!(newer.ink_bleed, Some(EffectValueDto { on: true, amount: 0.8 }));
        assert_eq!((newer.ink_threshold, newer.ink_grain, newer.ink_colors), (0.4, 0.9, 2));
        assert_eq!((newer.pencil_outline, newer.pencil_darkness, newer.pencil_colors), (0.3, 0.95, 3));
        assert_eq!(newer.active_count(), 1);
        let back: EffectsDto = serde_json::from_str(&serde_json::to_string(&newer).unwrap()).unwrap();
        assert_eq!(back, newer);
    }

    #[test]
    fn frame_encode_and_decode_round_trip() {
        let payload = serde_json::to_vec(&HelloPayload { client: "N4N0".into(), protocol: VERSION }).unwrap();
        let bytes = encode_frame(FrameType::Hello as u8, "secret-tok", &payload).unwrap();
        let mut cursor = Cursor::new(bytes);
        let decoded = read_frame(&mut cursor).unwrap();
        assert_eq!(decoded.frame_type, FrameType::Hello as u8);
        assert_eq!(decoded.token, "secret-tok");
        assert_eq!(decoded.payload, payload);
    }

    #[test]
    fn foreign_magic_version_type_and_oversized_headers_are_rejected() {
        let mut good = [0u8; HEADER_BYTES];
        good[..4].copy_from_slice(&MAGIC.to_le_bytes());
        good[4] = VERSION;
        good[5] = FrameType::Ping as u8;
        assert!(decode_header(&good).is_ok());

        let mut bad_magic = good;
        bad_magic[0] ^= 0xFF;
        assert!(decode_header(&bad_magic).is_err());

        let mut bad_ver = good;
        bad_ver[4] = 99;
        assert!(decode_header(&bad_ver).is_err());

        let mut bad_type = good;
        bad_type[5] = 240;
        assert!(decode_header(&bad_type).is_err());

        let mut bad_tok = good;
        bad_tok[6..8].copy_from_slice(&((MAX_TOKEN_BYTES + 1) as u16).to_le_bytes());
        assert!(decode_header(&bad_tok).is_err());

        let mut bad_payload = good;
        bad_payload[8..12].copy_from_slice(&((MAX_PAYLOAD_BYTES + 1) as u32).to_le_bytes());
        assert!(decode_header(&bad_payload).is_err());

        // ProofType (0) is accepted.
        let mut proof = good;
        proof[5] = PROOF_TYPE;
        assert!(decode_header(&proof).is_ok());
    }

    #[test]
    fn hmac_proof_matches_and_rejects_wrong_token_port_or_nonce() {
        let nonce = [7u8; 32];
        let tag = compute_proof("my-token", 43210, &nonce);
        assert!(verify_proof("my-token", 43210, &nonce, &tag));
        assert!(!verify_proof("other-token", 43210, &nonce, &tag));
        assert!(!verify_proof("my-token", 43211, &nonce, &tag));
        let mut bad_nonce = nonce;
        bad_nonce[0] ^= 1;
        assert!(!verify_proof("my-token", 43210, &bad_nonce, &tag));
        assert!(!verify_proof("my-token", 43210, &nonce, &[0u8; 32]));
    }

    #[test]
    fn binary_payload_round_trips_meta_and_raw_image_bytes() {
        let meta = SwatchMetaPayload { kind: "pose".into(), index: 4, key: "salute".into() };
        let img = vec![0x89, 0x50, 0x4E, 0x47, 1, 2, 3, 4];
        let packed = encode_binary(&meta, &img).unwrap();
        let (out_meta, out_img): (SwatchMetaPayload, Vec<u8>) = decode_binary(&packed).unwrap();
        assert_eq!(out_meta, meta);
        assert_eq!(out_img, img);
        assert!(decode_binary::<SwatchMetaPayload>(&[1, 2]).is_err());
        assert!(decode_binary::<SwatchMetaPayload>(&[99, 0, 0, 0, 1, 2]).is_err());
    }

    #[test]
    fn same_arrangement_tracks_meaningful_edits() {
        let a = StateDto::default();
        let mut b = a.clone();
        assert!(same_arrangement(&a, &b));
        b.body_pose_index = 2;
        assert!(!same_arrangement(&a, &b));
        b.body_pose_index = 0;
        b.framing_preset = Some("Portrait".into());
        assert!(!same_arrangement(&a, &b));
        let mut c = b.clone();
        c.zoom = 5.0; // Zoom derived from preset does not count as different arrangement.
        assert!(same_arrangement(&b, &c));
    }
}

#[cfg(test)]
mod staged_null_tests {
    use super::*;

    #[test]
    fn an_editors_capture_and_kept_arrangement_with_staged_null_are_read() {
        let meta: CapturedMetaPayload = serde_json::from_str(r#"{"seq":3,"kind":"thumbnail","width":1200,"height":900,"localPath":null,"arrangementSaved":false,"warning":null,"staged":null}"#).unwrap();
        assert_eq!((meta.seq, meta.staged), (3, StagedFiles::default()));
        let upd: StateUpdatedPayload = serde_json::from_str(&format!(r#"{{"seq":4,"state":{},"placementPerFrame":null,"staged":null}}"#, serde_json::to_string(&StateDto::default()).unwrap())).unwrap();
        assert_eq!(upd.staged, StagedFiles::default());
    }
}

#[cfg(test)]
mod prepared_tests {
    use super::*;

    /// The player's own answer, as it sends it (batch 1211: a fraction of a millisecond made every prepared build look
    /// like no build at all in the real window).
    #[test]
    fn a_players_prepared_answer_with_a_fraction_of_a_millisecond_is_read() {
        let json = r#"{"bundle":"C:/p/Library/Orbiters/Studio/obj-1-pc.vrca","ok":true,"cached":false,"milliseconds":240.7612,"error":null,"assets":["assets/x/avatar.prefab"]}"#;
        let p: PreparedPayload = serde_json::from_str(json).expect("the player's answer is read");
        assert!(p.ok && !p.cached);
        assert!((p.milliseconds - 240.7612).abs() < 1e-9);
        assert_eq!(p.error, "");
        assert_eq!(p.assets, vec!["assets/x/avatar.prefab".to_string()]);
    }
}
