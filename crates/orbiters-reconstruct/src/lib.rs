//! Reconstruction for Orbiters - N4N0 (implementation plan, phase 3: replay mode). A session's lossless keyframes,
//! exact poses and exact depth samples train a set of 3D Gaussians on the GPU; the result is a splat PLY.

pub mod aberration;
#[cfg(target_vendor = "apple")]
pub mod apple;
pub mod births;
pub mod camera;
pub mod checkpoint;
pub mod cleanup;
pub mod cpu;
pub mod cull;
pub mod dataset;
pub mod depthfix;
pub mod dof;
pub mod edit;
pub mod export;
pub mod gaussians;
pub mod governor;
pub mod gpu;
pub mod ground;
pub mod init;
pub mod metrics;
pub mod ply;
pub mod portraits;
pub mod prepare;
pub mod priority;
pub mod select;
pub mod sky;
pub mod small;
pub mod timing;
pub mod train;
pub mod tree;
pub mod tree_file;
pub mod tree_tune;
pub mod wearer;
pub mod web;
pub mod mesh;
