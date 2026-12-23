//! Live translation of the text seen in VR (Orbiters - N4N0's orbit menu, Translation). The overlay process reads the
//! headset's eye pictures a few times a second on a low-priority thread; this crate does the rest without SteamVR, so
//! that every step can be tested on still pictures:
//!
//! - [`ocr`]: lines of text found and read (PaddleOCR's PP-OCR models through ONNX Runtime), [`models`] downloads them,
//! - [`geometry`] and [`place`]: rays from an eye's pixels into the room, a line's distance from both eyes, its plane,
//! - [`runs`]: a detected line cut to the runs of letters it holds (arrows and pictograms left visible),
//! - [`track`]: lines followed from look to look, so that a translation stays put,
//! - [`motion`]: where VRChat's world is in tracking space as the person walks and turns with the sticks, [`replay`]
//!   how well it follows, measured on recorded runs,
//! - [`language`]: which lines need translating at all,
//! - [`provider`]: who translates (an AI server on this computer or the network, Orbiters), [`builtin`] the model
//!   built in for a computer without one,
//! - [`paint`]: a translation drawn as the world's own text,
//! - [`pipeline`] and [`core`]: one look from pictures to quads, and the whole of it with the translator's thread,
//! - [`picture`]: pictures, text drawn with the interface's fonts, stand-in eyes for the tests,
//! - [`view_track`]: VRChat's desktop view followed frame by frame (its turns, from the frames), [`scene_sim`] a made-up
//!   room to measure it on.

#[cfg(test)]
mod anchor_sim;
mod addresses;
mod roundtrip;
pub mod builtin;
pub mod core;
pub mod desk_follow;
pub mod desk_rest;
pub mod follow;
pub mod fuse;
pub mod geometry;
mod labels;
mod phrases;
pub mod language;
pub mod lm_parts;
pub mod models;
pub mod motion;
pub mod mouse_view;
pub mod ocr;
pub mod paint;
pub mod pane;
pub mod picture;
pub mod pipeline;
pub mod place;
pub mod provider;
pub mod replay;
mod rows;
pub mod runs;
pub mod scene_sim;
pub mod spelling;
pub mod track;
pub mod view_track;
