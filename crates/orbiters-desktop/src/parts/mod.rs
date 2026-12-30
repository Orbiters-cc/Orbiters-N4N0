//! What the shared state carries of features whose service is in `controller`: their status types, below the service
//! (`layers`: the state reaches nothing above it). `controller` re-exports each under its old path.

pub mod on_home;
pub mod public_avatars;
pub mod social;
pub mod vrchat_service;
pub mod vrchat_cache;
pub mod quit_all;
pub mod video_cacher;
pub mod quick_clean;
pub mod db_import;
pub mod other_tools;
pub mod footprint;
pub mod move_pictures;
pub mod vrchat_link;
pub mod social_notice;
