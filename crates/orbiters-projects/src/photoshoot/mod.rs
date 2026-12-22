//! Remote avatar thumbnail photoshoot worker: protocol framing, lifecycle state machine, and Unity worker transport.

pub mod builds;
pub mod lifecycle;
pub mod player;
pub mod protocol;
pub mod swatches;
pub mod worker;

pub use lifecycle::{
    check_toolkit_package, PackageStatus, ProjectProbe, StartupStage, WorkerAction, WorkerEvent, WorkerMachine,
    WorkerMode, WorkerPhase, MIN_TOOLKIT_VERSION, MY_AVATAR_PACKAGE, TOOLKIT_PACKAGE,
};
pub use protocol::{
    same_arrangement, ApplyPresetPayload, AssetPathPayload, BackgroundItemDto, BlendshapeItemDto, CapturePayload,
    CapturedMetaPayload, CatalogPayload, EffectValueDto, EffectsDto, EndpointInfo, ErrorPayload, FontItemDto,
    FrameMetaPayload, KeepArrangementPayload, LensDto, LibraryChangePayload, LightItemDto, PathPayload, PoseItemDto, PreparedPayload, ReloadLibraryPayload, RenderPayload,
    ResetFramingPayload, SeqPayload, StateDto, StagedCopy, StagedFiles, StateUpdatedPayload, SwatchMetaPayload, TextDto, DEFAULT_BG_COLOR,
    DEFAULT_REFSHEET_BG, DEFAULT_ZOOM, FOCUS_DISTANCE, FOCUS_EYES, FOCUS_POINT, MAX_AMBIENT, MAX_FOCUS_DISTANCE, MAX_PLACEMENT, MAX_REFSHEET_ZOOM, MAX_TEXT_SIZE, MAX_TILT,
    MAX_ZOOM, MIN_FOCUS_DISTANCE, MIN_REFSHEET_ZOOM, MIN_TEXT_SIZE, MIN_ZOOM, RAW_PIXELS,
};
pub use builds::{AvatarBuild, BuildFrom, BuildPlaces, Changed};
pub use player::PlayerConfig;
pub use swatches::{
    avatar_cache_id, default_cache_dir, is_builtin_light, load_background_thumb, render_light_icon,
    resolve_background_file, SwatchDiskCache, SwatchKey, SwatchKind, SwatchLoader, BACKGROUND_THUMB_H,
    BACKGROUND_THUMB_W, LIGHT_ICON_SIZE,
};
pub use worker::{AvatarTarget, DecodedImage, PhotoshootWorker, PlayerRoute, WorkerCommand, WorkerUpdate};
