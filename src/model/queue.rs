use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::engine::Job;
use crate::model::settings::{EditSettings, ExportSettings};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueStatus {
    Pending,
    Current,
    Done,
    Failed,
}

#[derive(Clone)]
pub struct QueueItem {
    pub id: u64,
    pub label: String,
    pub input: PathBuf,
    pub output: PathBuf,
    pub args: Vec<String>,
    pub multi_file_output: bool,
    pub status: QueueStatus,
    pub error: Option<String>,
}

pub struct Progress {
    pub title: String,
    pub done: f64,
    pub total: f64,
    pub eta: f64,
}

pub struct ActiveJob {
    pub job: Job,
    pub label: String,
    pub output: PathBuf,
    pub queue_id: Option<u64>,
    pub progress: Option<Progress>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomExportPreset {
    pub name: String,
    pub edit: EditSettings,
    pub export: ExportSettings,
}

#[derive(Serialize, Deserialize)]
pub struct PersistedState {
    pub theme: ThemeMode,
    pub edit: EditSettings,
    pub export: ExportSettings,
    pub last_dir: Option<PathBuf>,
    pub timeline_height: f32,
    #[serde(default = "default_media_bin_width")]
    pub media_bin_width: f32,
    #[serde(default = "default_inspector_width")]
    pub inspector_width: f32,
    #[serde(default = "default_true")]
    pub show_media_bin: bool,
    #[serde(default = "default_true")]
    pub show_inspector: bool,
    #[serde(default)]
    pub show_timeline_index: bool,
    #[serde(default = "default_true")]
    pub snapping: bool,
    #[serde(default = "default_true")]
    pub show_waveforms: bool,
    #[serde(default)]
    pub preview_cuts: bool,
    #[serde(default)]
    pub auto_reanalyze: bool,
    #[serde(default = "default_volume")]
    pub audio_volume: f32,
    #[serde(default)]
    pub audio_muted: bool,
    #[serde(default)]
    pub batch_output_dir: Option<PathBuf>,
    #[serde(default)]
    pub custom_presets: Vec<CustomExportPreset>,
}

fn default_true() -> bool {
    true
}

fn default_media_bin_width() -> f32 {
    264.0
}

fn default_inspector_width() -> f32 {
    346.0
}

fn default_volume() -> f32 {
    1.0
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            edit: EditSettings::default(),
            export: ExportSettings::default(),
            last_dir: None,
            timeline_height: 280.0,
            media_bin_width: default_media_bin_width(),
            inspector_width: default_inspector_width(),
            show_media_bin: true,
            show_inspector: true,
            show_timeline_index: false,
            snapping: true,
            show_waveforms: true,
            preview_cuts: false,
            auto_reanalyze: false,
            audio_volume: 1.0,
            audio_muted: false,
            batch_output_dir: None,
            custom_presets: Vec::new(),
        }
    }
}

/// Keep a persisted folder only when it is an existing local absolute
/// directory. Relative, device/UNC, missing, or reparse-swapped entries are
/// discarded rather than trusted on the next launch.
fn sanitize_optional_dir(slot: &mut Option<PathBuf>) {
    let Some(path) = slot.take() else {
        return;
    };
    if path.as_os_str().is_empty()
        || !path.is_absolute()
        || crate::util::is_network_or_device_path(&path)
    {
        return;
    }
    if let Ok(canonical) = crate::util::canonicalize_existing_dir(&path) {
        // Re-check after following any junction/symlink: a local-looking path
        // can resolve to a UNC/device target.
        if !crate::util::is_network_or_device_path(&canonical) {
            *slot = Some(canonical);
        }
    }
}

impl PersistedState {
    pub fn sanitize(&mut self) {
        self.edit.sanitize();
        self.export.sanitize();
        sanitize_optional_dir(&mut self.last_dir);
        sanitize_optional_dir(&mut self.batch_output_dir);
        if !self.timeline_height.is_finite() || self.timeline_height < 180.0 {
            self.timeline_height = 280.0;
        } else {
            self.timeline_height = self.timeline_height.clamp(180.0, 560.0);
        }
        if !self.media_bin_width.is_finite() {
            self.media_bin_width = default_media_bin_width();
        } else {
            self.media_bin_width = self.media_bin_width.clamp(210.0, 420.0);
        }
        if !self.inspector_width.is_finite() {
            self.inspector_width = default_inspector_width();
        } else {
            self.inspector_width = self.inspector_width.clamp(290.0, 520.0);
        }
        if !self.audio_volume.is_finite() {
            self.audio_volume = 1.0;
        } else {
            self.audio_volume = self.audio_volume.clamp(0.0, 1.0);
        }
        self.custom_presets.truncate(24);
        for p in &mut self.custom_presets {
            p.name = crate::model::settings::sanitize_cli_fragment(&p.name, 36);
            p.edit.sanitize();
            p.export.sanitize();
            p.export.output = None;
        }
        self.custom_presets
            .retain(|p| !p.name.trim().is_empty());
    }
}
