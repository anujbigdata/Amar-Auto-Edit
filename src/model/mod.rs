//! Pure domain models for edit/export settings, media items, timeline segments,
//! and render queue state. No `egui` or process-spawning code lives here.

pub mod media;
pub mod queue;
pub mod settings;

pub use media::{AnalysisStats, MediaItem, MediaMeta, Segment, SegmentKind, TimelineSlice};
pub use queue::{
    ActiveJob, CustomExportPreset, PersistedState, Progress, QueueItem, QueueStatus, ThemeMode,
};
pub use settings::{
    ActiveAction, AudioBitrate, AudioCodec, AudioContainer, AudioLayout, AudioNorm, AudioStreamSel,
    Container, DetectionMethod, EditSettings, EncoderSpeed, ExportPreset, ExportSettings,
    FrameRatePreset, InactiveAction, MarkerColor, OutputFormat, PixelFormat, Preset,
    RateControlMode, ResolutionPreset, SampleRate, SpeedRange, TimeSpan, TimelineFormat,
    TimelineMarker, TransitionKind, VideoCodec, VideoProfile,
};
