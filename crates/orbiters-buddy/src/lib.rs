//! The worn avatar out on the desktop (batch 1284): it stands, walks and sits on the windows and the taskbar that are there, plays by
//! itself, and can be picked up. What it does is told apart from where it is shown: [`world`] is a desktop's displays, windows and
//! the ledges they make, [`brain`] what it feels like doing, [`moves`] how its body does that, [`buddy`] all three as time goes on;
//! none of them knows an operating system. [`windows`] is Windows' desktop, read, and the clear window it is drawn in.
//!
//! It is a program of its own for the app (`orbiters-desktop --buddy`): it never takes the keyboard, writes nothing, presses nothing and
//! never moves the pointer; a click that is not on it goes to what is under it.
pub mod brain;
pub mod buddy;
pub mod draw;
pub mod moves;
pub mod unseen;
#[cfg(windows)]
pub mod windows;
pub mod world;

/// How large it can be: hips above the ground, in pixels at 96 dots an inch.
pub const SIZES: [f32; 4] = [64.0, 92.0, 132.0, 190.0];
/// The one it has until somebody chooses.
pub const MEDIUM: usize = 1;
