//! Remote avatar thumbnail photoshoot worker: protocol framing, lifecycle state machine, and Unity worker transport.

pub mod lifecycle;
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
    FrameMetaPayload, KeepArrangementPayload, LightItemDto, PathPayload, PoseItemDto, RenderPayload,
    ResetFramingPayload, SeqPayload, StateDto, StateUpdatedPayload, SwatchMetaPayload, TextDto, DEFAULT_BG_COLOR,
    DEFAULT_REFSHEET_BG, DEFAULT_ZOOM, MAX_AMBIENT, MAX_PLACEMENT, MAX_REFSHEET_ZOOM, MAX_TEXT_SIZE, MAX_TILT,
    MAX_ZOOM, MIN_REFSHEET_ZOOM, MIN_TEXT_SIZE, MIN_ZOOM,
};
pub use swatches::{
    avatar_cache_id, default_cache_dir, is_builtin_light, load_background_thumb, render_light_icon,
    resolve_background_file, SwatchDiskCache, SwatchKey, SwatchKind, SwatchLoader, BACKGROUND_THUMB_H,
    BACKGROUND_THUMB_W, LIGHT_ICON_SIZE,
};
pub use worker::{AvatarTarget, DecodedImage, PhotoshootWorker, WorkerCommand, WorkerUpdate};
