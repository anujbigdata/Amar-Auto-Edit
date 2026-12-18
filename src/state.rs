//! Application state, background channel polling, keyboard shortcuts,
//! and action dispatch.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use std::time::Duration;

use eframe::CreationContext;

use crate::engine::audio::AudioEngine;
use crate::engine::video::{FilmstripMsg, VideoEngine, VideoMsg};
use crate::engine::{self, AnalysisMsg, CancelOutcome, Job, JobEvent, JobSpec, ProbeMsg};
use crate::model::{
    ActiveJob, CustomExportPreset, EditSettings, ExportSettings, MarkerColor, MediaItem,
    OutputFormat, PersistedState, Progress, QueueItem, QueueStatus, SegmentKind, SpeedRange,
    ThemeMode, TimeSpan, TimelineMarker,
};
use crate::ui::theme::{self, Palette};
use crate::ui::widgets::{Toast, ToastKind};
use crate::util;

pub const MAX_LOG_LINES: usize = 1600;
/// Persisted UI state is tiny unless corrupted; refuse to parse huge blobs.
const MAX_PERSISTED_STATE_BYTES: usize = 2 * 1024 * 1024;
/// Bounded queue between background probe/analysis workers and the UI.
const MAX_QUEUED_WORKER_MESSAGES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorTab {
    Edit,
    Export,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BottomTab {
    Timeline,
    Console,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaFilter {
    All,
    Video,
    Audio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexFilter {
    All,
    Kept,
    Removed,
}

pub enum Action {
    Import,
    LocateEngine,
    SelectMedia(u64),
    RemoveMedia(u64),
    BrowseOutput,
    RevealOutput,
    OpenLastOutput,
    Analyze,
    ExportNow,
    Enqueue,
    EnqueueAll,
    PickBatchDir,
    ClearBatchDir,
    StartQueue,
    ClearFinishedQueue,
    RemoveQueue(u64),
    CancelJob,
    ToggleTheme,
    ToggleMediaBin,
    ToggleInspector,
    ToggleTimelineIndex,
    ToggleSnapping,
    ToggleWaveforms,
    TogglePreviewCuts,
    ToggleAutoReanalyze,
    ToggleAudioMute,
    ToggleShortcuts,
    ClearLogs,
    SaveCustomPreset(String),
    ApplyCustomPreset(usize),
    DeleteCustomPreset(usize),
    SetInspector(InspectorTab),
    SetBottom(BottomTab),
    SetExportFormat(OutputFormat),
    TogglePlay,
    SeekStart,
    SeekEnd,
    SeekTime(f64),
    PrevCut,
    NextCut,
    SetInPoint(Option<f64>),
    SetOutPoint(Option<f64>),
    AddCutOutSpan(f64, f64),
    AddKeepSpan(f64, f64),
    AddSpeedSpan(f64, f64, f32),
    AddMarkerAt(f64),
}

pub struct CachedFrame {
    pub media_id: u64,
    pub bucket: i64,
    pub time_secs: f64,
    pub image: Arc<egui::ColorImage>,
}

pub struct FilmThumb {
    pub time_secs: f64,
    pub texture: egui::TextureHandle,
}

/// Hard cap on decoded preview frames. Each 960×540 RGBA frame is ~2 MB,
/// so a byte budget is far more predictable than a frame count.
const MAX_CACHED_FRAMES: usize = 24;
const MAX_FRAME_CACHE_BYTES: usize = 24 * 1024 * 1024;
/// Filmstrip textures are GPU resources; cap per-media and total thumbnails
/// so importing many clips cannot accumulate unbounded textures.
const MAX_FILMSTRIP_THUMBS_PER_MEDIA: usize = 24;
const MAX_FILMSTRIP_TEXTURES_TOTAL: usize = 256;
const MAX_PREVIEW_DIMENSION: usize = 4096;
const MAX_THUMB_DIMENSION: usize = 640;
const MAX_PREVIEW_ERROR_CHARS: usize = 512;

pub struct App {
    pub theme_mode: ThemeMode,
    pub palette: Palette,
    pub exe: Option<PathBuf>,
    pub exe_version: Option<String>,
    pub backend_error: Option<String>,
    pub media: Vec<MediaItem>,
    pub active_media: Option<u64>,
    pub next_id: u64,
    pub edit: EditSettings,
    pub export: ExportSettings,
    pub inspector_tab: InspectorTab,
    pub bottom_tab: BottomTab,
    pub media_filter: MediaFilter,
    pub index_filter: IndexFilter,
    pub index_search: String,
    pub search: String,
    pub show_media_bin: bool,
    pub show_inspector: bool,
    pub show_timeline_index: bool,
    pub media_bin_width: f32,
    pub inspector_width: f32,
    pub snapping: bool,
    pub show_waveforms: bool,
    pub preview_cuts: bool,
    pub auto_reanalyze: bool,
    pub show_shortcuts: bool,
    pub playing: bool,
    pub shuttle_rate: f64,
    pub playhead: f64,
    pub in_point: Option<f64>,
    pub out_point: Option<f64>,
    pub timeline_zoom: f32,
    pub timeline_scroll: f64,
    pub timeline_height: f32,
    pub logs: Vec<String>,
    pub unread_console_errors: bool,
    pub job: Option<ActiveJob>,
    pub status: String,
    pub last_output: Option<PathBuf>,
    pub queue: Vec<QueueItem>,
    pub queue_running: bool,
    queue_current: Option<u64>,
    pub batch_output_dir: Option<PathBuf>,
    pub custom_presets: Vec<CustomExportPreset>,
    pub custom_preset_name: String,
    probe_tx: SyncSender<ProbeMsg>,
    probe_rx: Receiver<ProbeMsg>,
    probe_cancels: HashMap<u64, Arc<AtomicBool>>,
    probe_threads: HashMap<u64, std::thread::JoinHandle<()>>,
    analysis_tx: SyncSender<AnalysisMsg>,
    analysis_rx: Receiver<AnalysisMsg>,
    analysis_cancels: HashMap<u64, Arc<AtomicBool>>,
    analysis_threads: HashMap<u64, std::thread::JoinHandle<()>>,
    pub last_dir: Option<PathBuf>,
    pub toast: Option<Toast>,
    pub drop_active: bool,
    pub frame_time: f64,
    pub last_edit_key: String,
    pub last_edit_change_at: Option<f64>,
    pub output_custom: bool,
    pub video_engine: VideoEngine,
    pub audio_engine: AudioEngine,
    pub audio_volume: f32,
    pub audio_muted: bool,
    pub viewer_texture: Option<egui::TextureHandle>,
    pub viewer_frame_media: Option<u64>,
    pub viewer_frame_time: f64,
    pub frame_cache: VecDeque<CachedFrame>,
    pub filmstrips: HashMap<u64, Vec<FilmThumb>>,
    pub filmstrip_requested: HashSet<u64>,
    pub preview_errors: HashMap<u64, String>,
    pub timeline_skim: Option<f64>,
    pub scrub_skim: Option<f64>,
}

impl Drop for App {
    fn drop(&mut self) {
        for flag in self.analysis_cancels.values() {
            flag.store(true, Ordering::Relaxed);
        }
        for flag in self.probe_cancels.values() {
            flag.store(true, Ordering::Relaxed);
        }
        if let Some(mut active) = self.job.take() {
            active.job.cancel();
        }
        let handles: Vec<_> = self
            .analysis_threads
            .drain()
            .map(|(_, handle)| handle)
            .chain(self.probe_threads.drain().map(|(_, handle)| handle))
            .collect();
        util::join_threads_bounded(handles, Duration::from_millis(2000));
    }
}

impl App {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        theme::install_fonts(&cc.egui_ctx);

        let mut persisted = cc
            .storage
            .and_then(|storage| storage.get_string("amar-state"))
            .filter(|text| text.len() <= MAX_PERSISTED_STATE_BYTES)
            .and_then(|text| serde_json::from_str::<PersistedState>(&text).ok())
            .unwrap_or_default();
        persisted.sanitize();

        let (probe_tx, probe_rx) = sync_channel(MAX_QUEUED_WORKER_MESSAGES);
        let (analysis_tx, analysis_rx) = sync_channel(MAX_QUEUED_WORKER_MESSAGES);
        let palette = Palette::get(persisted.theme);
        theme::apply(&cc.egui_ctx, persisted.theme);

        let initial_key = persisted.edit.analysis_key();
        let mut app = Self {
            theme_mode: persisted.theme,
            palette,
            exe: None,
            exe_version: None,
            backend_error: None,
            media: Vec::new(),
            active_media: None,
            next_id: 1,
            edit: persisted.edit,
            export: persisted.export,
            inspector_tab: InspectorTab::Edit,
            bottom_tab: BottomTab::Timeline,
            media_filter: MediaFilter::All,
            index_filter: IndexFilter::All,
            index_search: String::new(),
            search: String::new(),
            show_media_bin: persisted.show_media_bin,
            show_inspector: persisted.show_inspector,
            show_timeline_index: persisted.show_timeline_index,
            media_bin_width: persisted.media_bin_width,
            inspector_width: persisted.inspector_width,
            snapping: persisted.snapping,
            show_waveforms: persisted.show_waveforms,
            preview_cuts: persisted.preview_cuts,
            auto_reanalyze: persisted.auto_reanalyze,
            show_shortcuts: false,
            playing: false,
            shuttle_rate: 1.0,
            playhead: 0.0,
            in_point: None,
            out_point: None,
            timeline_zoom: 1.0,
            timeline_scroll: 0.0,
            timeline_height: persisted.timeline_height,
            logs: Vec::new(),
            unread_console_errors: false,
            job: None,
            status: "Ready".to_owned(),
            last_output: None,
            queue: Vec::new(),
            queue_running: false,
            queue_current: None,
            batch_output_dir: persisted.batch_output_dir,
            custom_presets: persisted.custom_presets,
            custom_preset_name: String::new(),
            probe_tx,
            probe_rx,
            probe_cancels: HashMap::new(),
            probe_threads: HashMap::new(),
            analysis_tx,
            analysis_rx,
            analysis_cancels: HashMap::new(),
            analysis_threads: HashMap::new(),
            last_dir: persisted.last_dir,
            toast: None,
            drop_active: false,
            frame_time: 0.0,
            last_edit_key: initial_key,
            last_edit_change_at: None,
            output_custom: false,
            video_engine: VideoEngine::start(),
            audio_engine: AudioEngine::start(),
            audio_volume: persisted.audio_volume,
            audio_muted: persisted.audio_muted,
            viewer_texture: None,
            viewer_frame_media: None,
            viewer_frame_time: -1.0,
            frame_cache: VecDeque::with_capacity(MAX_CACHED_FRAMES),
            filmstrips: HashMap::new(),
            filmstrip_requested: HashSet::new(),
            preview_errors: HashMap::new(),
            timeline_skim: None,
            scrub_skim: None,
        };

        app.locate_engine_on_startup();

        // Support drag-to-exe / "Open with" / `amar-auto-edit clip.mp4`.
        if let Some(path) = std::env::args_os()
            .skip(1)
            .map(PathBuf::from)
            .find(|path| path.is_file())
        {
            app.add_media(path);
        }
        app.push_log("Amar Studio ready. Import media or drop a clip to begin.");
        if let Some(version) = &app.exe_version {
            app.status = format!("Engine {version} ready");
        }
        app
    }

    pub fn active_item(&self) -> Option<&MediaItem> {
        let id = self.active_media?;
        self.media.iter().find(|m| m.id == id)
    }

    pub fn preview_target_time(&self) -> f64 {
        self.timeline_skim
            .or(self.scrub_skim)
            .unwrap_or(self.playhead)
    }

    pub fn is_skimming(&self) -> bool {
        self.timeline_skim.is_some() || self.scrub_skim.is_some()
    }

    pub fn active_preview_texture(&self) -> Option<(&egui::TextureHandle, bool)> {
        let id = self.active_media?;
        let target = self.preview_target_time();
        if self.viewer_frame_media == Some(id) {
            if let Some(tex) = &self.viewer_texture {
                // If user jumped/skimmed far from the current full-res frame, show the
                // nearest filmstrip thumbnail immediately while the full-res frame decodes.
                if (self.viewer_frame_time - target).abs() > 0.65 {
                    if let Some(thumb) = self.nearest_filmstrip_thumb(id, target) {
                        if (thumb.time_secs - target).abs()
                            < (self.viewer_frame_time - target).abs()
                        {
                            return Some((&thumb.texture, true));
                        }
                    }
                }
                return Some((tex, false));
            }
        }
        self.nearest_filmstrip_thumb(id, target)
            .map(|t| (&t.texture, true))
    }

    pub fn nearest_filmstrip_thumb(&self, media_id: u64, time_secs: f64) -> Option<&FilmThumb> {
        let strip = self.filmstrips.get(&media_id)?;
        strip.iter().min_by(|a, b| {
            let da = (a.time_secs - time_secs).abs();
            let db = (b.time_secs - time_secs).abs();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
    }

    pub fn queue_pending(&self) -> usize {
        self.queue
            .iter()
            .filter(|item| item.status == QueueStatus::Pending)
            .count()
    }

    pub fn queue_finished_count(&self) -> usize {
        self.queue
            .iter()
            .filter(|item| matches!(item.status, QueueStatus::Done | QueueStatus::Failed))
            .count()
    }

    pub fn is_queue_current(&self, id: u64) -> bool {
        self.queue_current == Some(id)
    }

    pub fn refresh_output_for_format(&mut self) {
        self.output_custom = false;
        self.refresh_default_output();
    }

    pub fn notify(&mut self, text: impl Into<String>, kind: ToastKind) {
        // Central sanitization: toasts often include filenames, engine errors or
        // paths, which may carry control/bidi characters from untrusted media.
        let clean = util::truncate_middle(
            &util::sanitize_display_text(&text.into()),
            240,
        );
        self.toast = Some(Toast::new(clean, kind));
    }

    pub fn push_log(&mut self, line: impl Into<String>) {
        let clean = util::sanitize_terminal_text(&line.into());
        let clean = util::truncate_middle(&clean, 2048);
        if (clean.starts_with("Error!") || clean.to_lowercase().contains("failed"))
            && self.bottom_tab != BottomTab::Console
        {
            self.unread_console_errors = true;
        }
        self.logs.push(clean);
        if self.logs.len() > MAX_LOG_LINES {
            let excess = self.logs.len() - MAX_LOG_LINES;
            self.logs.drain(..excess);
        }
    }

    pub fn analysis_key(&self) -> String {
        self.edit.analysis_key()
    }

    pub fn active_has_stale_cuts(&self) -> bool {
        self.active_item()
            .map(|m| {
                m.analysis_key.is_some()
                    && m.analysis_key.as_deref() != Some(self.analysis_key().as_str())
            })
            .unwrap_or(false)
    }

    fn persisted(&self) -> PersistedState {
        PersistedState {
            theme: self.theme_mode,
            edit: self.edit.clone(),
            export: self.export.clone(),
            last_dir: self.last_dir.clone(),
            timeline_height: self.timeline_height,
            media_bin_width: self.media_bin_width,
            inspector_width: self.inspector_width,
            show_media_bin: self.show_media_bin,
            show_inspector: self.show_inspector,
            show_timeline_index: self.show_timeline_index,
            snapping: self.snapping,
            show_waveforms: self.show_waveforms,
            preview_cuts: self.preview_cuts,
            auto_reanalyze: self.auto_reanalyze,
            audio_volume: self.audio_volume,
            audio_muted: self.audio_muted,
            batch_output_dir: self.batch_output_dir.clone(),
            custom_presets: self.custom_presets.clone(),
        }
    }

    fn locate_engine_on_startup(&mut self) {
        match engine::locate_engine() {
            Ok(located) => {
                self.exe = Some(located.exe);
                self.exe_version = Some(located.version);
                self.backend_error = None;
            }
            Err(err) => {
                self.exe = None;
                self.exe_version = None;
                self.backend_error = Some(err);
            }
        }
    }

    fn import_dialog(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter(
            "Video & Audio",
            &[
                "mp4", "mov", "mkv", "webm", "avi", "m4v", "wmv", "flv", "ts", "mts", "wav", "mp3",
                "m4a", "aac", "flac", "ogg", "opus",
            ],
        );
        if let Some(dir) = &self.last_dir {
            if dir.is_dir() {
                dialog = dialog.set_directory(dir);
            }
        }
        if let Some(files) = dialog.pick_files() {
            for path in files {
                self.add_media(path);
            }
        }
    }

    fn add_media(&mut self, raw_path: PathBuf) {
        let path = match util::resolve_abs_path(&raw_path) {
            Ok(path) => path,
            Err(error) => {
                self.notify(format!("Could not import file: {error}"), ToastKind::Error);
                return;
            }
        };
        if !path.is_file() {
            self.notify("That file no longer exists.", ToastKind::Error);
            return;
        }
        if let Some(existing) = self.media.iter().find(|m| util::same_path(&m.path, &path)) {
            self.active_media = Some(existing.id);
            self.playhead = 0.0;
            self.playing = false;
            self.shuttle_rate = 1.0;
            self.in_point = None;
            self.out_point = None;
            self.timeline_zoom = 1.0;
            self.timeline_scroll = 0.0;
            if !self.output_custom {
                self.refresh_default_output();
            }
            return;
        }

        let id = self.next_id;
        self.next_id += 1;
        let mut item = MediaItem::new(id, path.clone());
        if let Some(exe) = &self.exe {
            let cancel = Arc::new(AtomicBool::new(false));
            let handle = engine::probe_async(
                exe.clone(),
                id,
                path.clone(),
                Arc::clone(&cancel),
                self.probe_tx.clone(),
            );
            self.probe_cancels.insert(id, cancel);
            if let Some(old) = self.probe_threads.insert(id, handle) {
                util::join_thread_bounded(Some(old), Duration::from_millis(250));
            }
        } else {
            item.probe_error = Some("Engine not located".to_owned());
        }

        self.media.push(item);
        self.active_media = Some(id);
        self.playhead = 0.0;
        self.playing = false;
        self.timeline_zoom = 1.0;
        self.timeline_scroll = 0.0;
        self.output_custom = false;
        self.refresh_default_output();
        self.last_dir = path.parent().map(Path::to_path_buf);
        self.status = "Reading media…".to_owned();
        self.bottom_tab = BottomTab::Timeline;
    }

    fn remove_media(&mut self, id: u64) {
        let Some(index) = self.media.iter().position(|m| m.id == id) else {
            return;
        };
        if let Some(cancel) = self.analysis_cancels.remove(&id) {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(handle) = self.analysis_threads.remove(&id) {
            util::join_thread_bounded(Some(handle), Duration::from_millis(250));
        }
        if let Some(cancel) = self.probe_cancels.remove(&id) {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(handle) = self.probe_threads.remove(&id) {
            util::join_thread_bounded(Some(handle), Duration::from_millis(250));
        }
        self.media.remove(index);
        self.filmstrips.remove(&id);
        self.filmstrip_requested.remove(&id);
        self.preview_errors.remove(&id);
        self.frame_cache.retain(|f| f.media_id != id);
        if self.viewer_frame_media == Some(id) {
            self.viewer_frame_media = None;
        }
        if self.active_media == Some(id) {
            self.active_media = self.media.last().map(|m| m.id);
            self.playhead = 0.0;
            self.playing = false;
            self.timeline_skim = None;
            self.scrub_skim = None;
            self.video_engine.clear_last_request();
            self.timeline_zoom = 1.0;
            self.timeline_scroll = 0.0;
            self.output_custom = false;
            self.refresh_default_output();
        }
    }

    fn refresh_default_output(&mut self) {
        if self.output_custom {
            return;
        }
        let Some(media) = self.active_item() else {
            self.export.output = None;
            return;
        };
        let candidate = default_output(media, &self.export, self.batch_output_dir.as_deref());
        let reserved = if util::same_path(&candidate, &media.path) {
            vec![media.path.clone()]
        } else {
            Vec::new()
        };
        let final_candidate = if reserved.is_empty() {
            candidate.clone()
        } else {
            match util::resolve_abs_path(&candidate)
                .and_then(|abs| util::unique_output_path(&abs, &reserved))
            {
                Ok(path) => path,
                Err(_) => candidate,
            }
        };
        self.export.output = Some(final_candidate);
    }

    fn ensure_output(&mut self) -> Result<PathBuf, String> {
        if let Some(path) = self.export.output.clone() {
            let path = util::resolve_abs_path(&self.export.with_extension(&path))?;
            self.export.output = Some(path.clone());
            return Ok(path);
        }
        let media = self
            .active_item()
            .ok_or_else(|| "Choose a media file first.".to_owned())?;
        let path = util::resolve_abs_path(&default_output(
            media,
            &self.export,
            self.batch_output_dir.as_deref(),
        ))?;
        self.export.output = Some(path.clone());
        Ok(path)
    }

    fn reserved_outputs(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self
            .queue
            .iter()
            .filter(|q| matches!(q.status, QueueStatus::Pending | QueueStatus::Current))
            .map(|q| q.output.clone())
            .collect();
        if let Some(active) = &self.job {
            out.push(active.output.clone());
        }
        out
    }

    fn browse_output(&mut self) {
        let extension = self.export.extension();
        let suggested = self
            .export
            .output
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .or_else(|| {
                self.active_item().map(|media| {
                    format!(
                        "{}{}.{}",
                        util::stem_or_default(&media.path),
                        self.export.suffix(),
                        extension
                    )
                })
            })
            .unwrap_or_else(|| format!("edited.{extension}"));

        let mut dialog = rfd::FileDialog::new().set_file_name(suggested).add_filter(
            match self.export.format {
                OutputFormat::Video => "Video",
                OutputFormat::Audio => "Audio",
                OutputFormat::Timeline => "Timeline",
            },
            &[extension],
        );
        if let Some(dir) = &self.last_dir {
            if dir.is_dir() {
                dialog = dialog.set_directory(dir);
            }
        }
        if let Some(path) = dialog.save_file() {
            match util::resolve_abs_path(&self.export.with_extension(&path)) {
                Ok(path) => {
                    self.last_dir = path.parent().map(Path::to_path_buf);
                    self.export.output = Some(path);
                    self.output_custom = true;
                }
                Err(error) => {
                    self.notify(
                        format!("Could not use that output path: {error}"),
                        ToastKind::Error,
                    );
                }
            }
        }
    }

    fn reveal_output(&mut self) {
        let Some(path) = self
            .last_output
            .clone()
            .filter(|p| p.exists())
            .or_else(|| self.export.output.clone().filter(|p| p.exists()))
            .or_else(|| self.export.output.clone())
            .or_else(|| self.last_output.clone())
        else {
            return;
        };
        if let Err(msg) = util::reveal_in_explorer(&path) {
            self.notify(msg, ToastKind::Warning);
        }
    }

    fn start_analysis(&mut self, id: u64) {
        let Some(exe) = self.exe.clone() else {
            self.notify("Locate auto-editor.exe before analyzing.", ToastKind::Error);
            return;
        };
        let Some((path, duration, key)) = self
            .media
            .iter()
            .find(|m| m.id == id && !m.analyzing && m.meta.is_some())
            .map(|m| (m.path.clone(), m.duration(), self.analysis_key()))
        else {
            return;
        };

        let cancel = Arc::new(AtomicBool::new(false));
        self.analysis_cancels.insert(id, Arc::clone(&cancel));

        if let Some(media) = self.media.iter_mut().find(|m| m.id == id) {
            media.analyzing = true;
            media.analysis_error = None;
            media.auto_analysis_attempted = true;
        }
        self.status = "Analyzing cuts…".to_owned();
        self.push_log(format!(
            "> analyzing cuts · {}",
            util::file_name_or_default(&path)
        ));
        let handle = engine::analyze_async(
            engine::AnalysisRequest {
                exe,
                id,
                path,
                duration,
                edit_args: self.edit.analysis_args(),
                key,
                cancel,
            },
            self.analysis_tx.clone(),
        );
        if let Some(old) = self.analysis_threads.insert(id, handle) {
            util::join_thread_bounded(Some(old), Duration::from_millis(250));
        }
    }

    fn open_last_output(&mut self) {
        let Some(path) = self
            .last_output
            .clone()
            .or_else(|| self.export.output.clone())
        else {
            self.notify("No exported file yet.", ToastKind::Info);
            return;
        };
        if let Err(msg) = util::open_file(&path) {
            self.notify(msg, ToastKind::Warning);
        }
    }

    fn pick_batch_dir(&mut self) {
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = self.batch_output_dir.as_ref().or(self.last_dir.as_ref()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(folder) = dialog.pick_folder() {
            let canonical = match util::canonicalize_existing_dir(&folder) {
                Ok(dir) if !util::is_network_or_device_path(&dir) => dir,
                Ok(_) => {
                    self.notify(
                        "Network or device paths cannot be used as the batch output folder.",
                        ToastKind::Error,
                    );
                    return;
                }
                Err(err) => {
                    self.notify(format!("Could not use that folder: {err}"), ToastKind::Error);
                    return;
                }
            };
            self.last_dir = Some(canonical.clone());
            self.batch_output_dir = Some(canonical.clone());
            if !self.output_custom {
                self.refresh_default_output();
            }
            self.notify(
                format!("Batch output folder: {}", util::sanitize_path_text(&canonical)),
                ToastKind::Info,
            );
        }
    }

    fn clear_batch_dir(&mut self) {
        self.batch_output_dir = None;
        if !self.output_custom {
            self.refresh_default_output();
        }
        self.notify(
            "Batch outputs will save next to each source clip.",
            ToastKind::Info,
        );
    }

    fn maybe_auto_analyze(&mut self, ctx: &egui::Context) {
        let key = self.analysis_key();
        if key != self.last_edit_key {
            self.last_edit_key = key;
            self.last_edit_change_at = Some(self.frame_time);
        }

        if self.job.is_some() {
            return;
        }
        let Some((id, needs_initial, can_reanalyze)) = self.active_item().map(|m| {
            (
                m.id,
                m.meta.is_some()
                    && !m.analyzing
                    && !m.auto_analysis_attempted
                    && m.analysis_key.is_none(),
                m.meta.is_some() && !m.analyzing && self.active_has_stale_cuts(),
            )
        }) else {
            return;
        };

        if needs_initial {
            self.start_analysis(id);
            return;
        }

        if self.auto_reanalyze && can_reanalyze {
            if ctx.input(|i| i.pointer.any_down()) || ctx.egui_wants_keyboard_input() {
                self.last_edit_change_at = Some(self.frame_time);
                return;
            }
            let elapsed = self.frame_time - self.last_edit_change_at.unwrap_or(0.0);
            if elapsed >= 0.55 {
                self.start_analysis(id);
            }
        }
    }

    fn finish_probe_worker(&mut self, id: u64) {
        self.probe_cancels.remove(&id);
        if let Some(handle) = self.probe_threads.remove(&id) {
            util::join_thread_bounded(Some(handle), Duration::from_millis(500));
        }
    }

    fn finish_analysis_worker(&mut self, id: u64) {
        self.analysis_cancels.remove(&id);
        if let Some(handle) = self.analysis_threads.remove(&id) {
            util::join_thread_bounded(Some(handle), Duration::from_millis(500));
        }
    }

    fn poll_probe(&mut self) {
        let mut messages = Vec::new();
        while let Ok(message) = self.probe_rx.try_recv() {
            messages.push(message);
        }
        for message in messages {
            match message {
                ProbeMsg::Done { id, meta } => {
                    self.finish_probe_worker(id);
                    if let Some(media) = self.media.iter_mut().find(|m| m.id == id) {
                        media.meta = Some(meta);
                        media.probe_error = None;
                        let duration = media.duration();
                        if self.active_media == Some(id) {
                            self.status = format!("{} loaded", media.name);
                            if self.playhead > duration {
                                self.playhead = 0.0;
                            }
                        }
                    }
                    if self.active_media == Some(id) {
                        // Initial analysis runs right after in `logic() -> maybe_auto_analyze(ctx)`.
                    }
                }
                ProbeMsg::Failed { id, error } => {
                    self.finish_probe_worker(id);
                    if error == "Cancelled" {
                        continue;
                    }
                    let clean_err = util::sanitize_display_text(&error);
                    if let Some(media) = self.media.iter_mut().find(|m| m.id == id) {
                        media.probe_error = Some(clean_err.clone());
                        media.meta = None;
                    }
                    self.notify(
                        format!("Could not read media: {clean_err}"),
                        ToastKind::Error,
                    );
                    self.push_log(format!("Error! {clean_err}"));
                }
            }
        }
    }

    fn poll_analysis(&mut self) {
        let mut messages = Vec::new();
        while let Ok(message) = self.analysis_rx.try_recv() {
            messages.push(message);
        }
        for message in messages {
            match message {
                AnalysisMsg::Done { id, result } => {
                    self.finish_analysis_worker(id);
                    let Some(media) = self.media.iter_mut().find(|m| m.id == id) else {
                        continue;
                    };
                    let name = media.name.clone();
                    media.analyzing = false;
                    media.analysis_error = None;
                    media.segments = result.segments;
                    media.levels = result.levels;
                    media.stats = Some(result.stats.clone());
                    media.analysis_key = Some(result.key);
                    if self.active_media == Some(id) {
                        self.status = format!("Cut map ready · {name}");
                    }
                    self.push_log(format!(
                        "· cuts analyzed · {:.2}s kept · {} clips",
                        result.stats.kept, result.stats.clips
                    ));
                }
                AnalysisMsg::Failed { id, error } => {
                    self.finish_analysis_worker(id);
                    let Some(media) = self.media.iter_mut().find(|m| m.id == id) else {
                        continue;
                    };
                    let name = media.name.clone();
                    media.analyzing = false;
                    if error == "Cancelled" {
                        continue;
                    }
                    let clean_err = util::sanitize_display_text(&error);
                    media.analysis_error = Some(clean_err.clone());
                    if self.active_media == Some(id) {
                        self.status = "Cut analysis failed".to_owned();
                    }
                    self.notify(
                        format!("Analysis failed for {name}: {clean_err}"),
                        ToastKind::Warning,
                    );
                    self.push_log(format!("Error! {clean_err}"));
                }
            }
        }
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let mut events = Vec::new();
        if let Some(active) = &self.job {
            for _ in 0..128 {
                match active.job.rx.try_recv() {
                    Ok(event) => events.push(event),
                    Err(_) => break,
                }
            }
        }
        for event in events {
            self.on_job_event(event);
        }

        let done = self.job.as_mut().and_then(|active| active.job.poll());
        if let Some(event) = done {
            let mut tail = Vec::new();
            if let Some(active) = &self.job {
                for _ in 0..256 {
                    match active.job.rx.try_recv() {
                        Ok(event) => tail.push(event),
                        Err(_) => break,
                    }
                }
            }
            for event in tail {
                self.on_job_event(event);
            }
            self.on_job_event(event);
            self.job = None;
            ctx.request_repaint();
            if self.queue_running {
                self.start_next_queue();
            }
        }
    }

    fn on_job_event(&mut self, event: JobEvent) {
        match event {
            JobEvent::Line(line) => {
                if line.starts_with("Error!") {
                    self.status = line.clone();
                    self.bottom_tab = BottomTab::Console;
                } else if line.starts_with("Finished.") {
                    self.status = "Finishing…".to_owned();
                }
                self.push_log(line);
            }
            JobEvent::Progress {
                title,
                done,
                total,
                eta,
            } => {
                if let Some(active) = &mut self.job {
                    active.progress = Some(Progress {
                        title,
                        done,
                        total,
                        eta,
                    });
                }
            }
            JobEvent::Done {
                ok,
                code,
                output,
                seconds,
                error,
            } => {
                let queue_id = self.job.as_ref().and_then(|j| j.queue_id);
                if let Some(active) = &mut self.job {
                    active.progress = None;
                }
                let failure_message = if ok {
                    None
                } else {
                    Some(
                        error
                            .unwrap_or_else(|| format!("Export failed (exit code {:?})", code)),
                    )
                };
                if let Some(queue_id) = queue_id {
                    if let Some(item) = self.queue.iter_mut().find(|i| i.id == queue_id) {
                        item.status = if ok {
                            QueueStatus::Done
                        } else {
                            QueueStatus::Failed
                        };
                        if let Some(message) = &failure_message {
                            item.error = Some(message.clone());
                        }
                    }
                }
                self.queue_current = None;
                if ok {
                    self.last_output = Some(output.clone());
                    self.status = format!("Export complete in {seconds:.1}s");
                    self.notify(
                        format!("Saved {}", util::file_name_or_default(&output)),
                        ToastKind::Success,
                    );
                    self.push_log(format!("Finished. saved to {}", output.display()));
                } else {
                    let message = failure_message
                        .unwrap_or_else(|| "Export failed.".to_owned());
                    let clean = util::sanitize_display_text(&message);
                    self.status = clean.clone();
                    self.notify(
                        format!("{clean} Open Console for details."),
                        ToastKind::Error,
                    );
                    self.push_log(format!("Error! {clean}"));
                    self.bottom_tab = BottomTab::Console;
                }
                self.playing = false;
            }
        }
    }

    fn build_job(&mut self, dedupe_output: bool) -> Result<(JobSpec, String, PathBuf), String> {
        let exe = self
            .exe
            .clone()
            .ok_or_else(|| "Locate auto-editor.exe first.".to_owned())?;
        let media = self
            .active_item()
            .ok_or_else(|| "Choose a media file first.".to_owned())?;
        let meta = media
            .meta
            .as_ref()
            .ok_or_else(|| "Wait for the media probe to finish.".to_owned())?;
        let has_video = meta.has_video;
        let has_audio = meta.has_audio;
        let input = media.path.clone();
        let name = media.name.clone();

        let mut output = self.ensure_output()?;
        if dedupe_output {
            let mut reserved = self.reserved_outputs();
            reserved.push(input.clone());
            output = util::unique_output_path(&output, &reserved)?;
        }
        if util::same_path(&output, &input) {
            return Err("The output cannot replace the source file.".to_owned());
        }
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create the output folder: {e}"))?;
        }

        let args = self.export.render_args(&self.edit, has_video, has_audio)?;
        let label = format!(
            "{} → {} · {}",
            name,
            util::file_name_or_default(&output),
            self.export.format_name()
        );
        let multi_file_output = self.export.is_multi_file_export();
        Ok((
            JobSpec {
                exe,
                input,
                output: output.clone(),
                args,
                multi_file_output,
            },
            label,
            output,
        ))
    }

    fn start_export(&mut self) {
        if self.job.is_some() {
            self.notify("An export is already running.", ToastKind::Warning);
            return;
        }
        match self.build_job(false) {
            Ok((spec, label, output)) => {
                self.push_log(format!(
                    "> auto-editor \"{}\" -o \"{}\" {}",
                    spec.input.display(),
                    spec.output.display(),
                    spec.args.join(" ")
                ));
                match Job::start(spec) {
                    Ok(job) => {
                        self.job = Some(ActiveJob {
                            job,
                            label,
                            output,
                            queue_id: None,
                            progress: None,
                        });
                        self.queue_current = None;
                        self.status = "Rendering…".to_owned();
                        self.bottom_tab = BottomTab::Timeline;
                        self.playing = false;
                    }
                    Err(error) => {
                        self.status = error.clone();
                        self.notify(error.clone(), ToastKind::Error);
                        self.push_log(format!("Error! {error}"));
                    }
                }
            }
            Err(error) => {
                self.status = error.clone();
                self.notify(error, ToastKind::Error);
            }
        }
    }

    fn enqueue_export(&mut self) {
        match self.build_job(true) {
            Ok((spec, label, output)) => {
                let id = self.next_id;
                self.next_id += 1;
                self.queue.push(QueueItem {
                    id,
                    label: label.clone(),
                    input: spec.input,
                    output: output.clone(),
                    args: spec.args,
                    multi_file_output: spec.multi_file_output,
                    status: QueueStatus::Pending,
                    error: None,
                });
                self.notify(
                    format!("Queued {}", util::file_name_or_default(&output)),
                    ToastKind::Info,
                );
                self.push_log(format!("· queued {label}"));
            }
            Err(error) => {
                self.notify(error, ToastKind::Error);
            }
        }
    }

    fn enqueue_all(&mut self) {
        if self.exe.is_none() {
            self.notify("Locate auto-editor.exe first.", ToastKind::Error);
            return;
        }
        if self.media.is_empty() {
            self.notify("Import clips before queueing.", ToastKind::Info);
            return;
        }
        let mut reserved = self.reserved_outputs();
        let multi_file_output = self.export.is_multi_file_export();
        let format_name = self.export.format_name();
        let batch_dir = self.batch_output_dir.clone();
        struct BatchClipSnap {
            name: String,
            path: PathBuf,
            streams: Option<(bool, bool)>,
        }
        let snapshot: Vec<BatchClipSnap> = self
            .media
            .iter()
            .map(|m| BatchClipSnap {
                name: m.name.clone(),
                path: m.path.clone(),
                streams: m.meta.as_ref().map(|meta| (meta.has_video, meta.has_audio)),
            })
            .collect();

        let mut added = 0usize;
        let mut skipped = 0usize;
        let mut new_logs = Vec::new();
        for (idx, snap) in snapshot.iter().enumerate() {
            let Some((has_video, has_audio)) = snap.streams else {
                skipped += 1;
                continue;
            };
            let args = match self.export.render_args(&self.edit, has_video, has_audio) {
                Ok(a) => a,
                Err(_) => {
                    skipped += 1;
                    continue;
                }
            };
            let output = match resolve_batch_output(
                &self.media[idx],
                &self.export,
                batch_dir.as_deref(),
                &reserved,
            ) {
                Ok(output) => output,
                Err(_) => {
                    skipped += 1;
                    continue;
                }
            };
            if util::same_path(&output, &snap.path) {
                skipped += 1;
                continue;
            }
            if let Some(parent) = output.parent() {
                if std::fs::create_dir_all(parent).is_err() {
                    skipped += 1;
                    continue;
                }
            }
            reserved.push(output.clone());
            let id = self.next_id;
            self.next_id += 1;
            let label = format!(
                "{} → {} · {}",
                snap.name,
                util::file_name_or_default(&output),
                format_name
            );
            new_logs.push(format!("· batch queued {label}"));
            self.queue.push(QueueItem {
                id,
                label,
                input: snap.path.clone(),
                output,
                args,
                multi_file_output,
                status: QueueStatus::Pending,
                error: None,
            });
            added += 1;
        }
        for line in new_logs {
            self.push_log(line);
        }

        if added == 0 {
            self.notify(
                "No clips could be queued yet (wait for probe or check stream settings).",
                ToastKind::Warning,
            );
        } else if skipped > 0 {
            self.notify(
                format!("Queued {added} clips ({skipped} skipped)."),
                ToastKind::Info,
            );
        } else {
            self.notify(
                format!("Queued {added} clips for batch render."),
                ToastKind::Success,
            );
        }
    }

    fn save_custom_preset(&mut self, raw_name: String) {
        let cleaned = crate::model::settings::sanitize_cli_fragment(&raw_name, 36);
        let name = if cleaned.is_empty() {
            format!("Preset {}", self.custom_presets.len() + 1)
        } else {
            cleaned
        };
        let mut export_snapshot = self.export.clone();
        export_snapshot.output = None;
        let preset = CustomExportPreset {
            name: name.clone(),
            edit: self.edit.clone(),
            export: export_snapshot,
        };
        if let Some(existing) = self
            .custom_presets
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(&name))
        {
            *existing = preset;
            self.notify(format!("Updated preset \"{name}\""), ToastKind::Success);
        } else {
            if self.custom_presets.len() >= 24 {
                self.custom_presets.remove(0);
            }
            self.custom_presets.push(preset);
            self.notify(format!("Saved preset \"{name}\""), ToastKind::Success);
        }
        self.custom_preset_name.clear();
    }

    fn apply_custom_preset(&mut self, idx: usize) {
        let Some(preset) = self.custom_presets.get(idx).cloned() else {
            return;
        };
        let keep_output = if self.output_custom {
            self.export.output.clone()
        } else {
            None
        };
        self.edit = preset.edit;
        self.edit.sanitize();
        self.export = preset.export;
        self.export.sanitize();
        if let Some(path) = keep_output {
            self.export.output = Some(self.export.with_extension(&path));
        } else {
            self.output_custom = false;
            self.refresh_default_output();
        }
        self.notify(
            format!("Loaded preset \"{}\"", preset.name),
            ToastKind::Info,
        );
    }

    fn delete_custom_preset(&mut self, idx: usize) {
        if idx < self.custom_presets.len() {
            let removed = self.custom_presets.remove(idx);
            self.notify(
                format!("Removed preset \"{}\"", removed.name),
                ToastKind::Info,
            );
        }
    }

    fn start_queue(&mut self) {
        if self.job.is_some() {
            self.notify("An export is already running.", ToastKind::Warning);
            return;
        }
        if self.queue_pending() == 0 {
            self.notify("The queue is empty.", ToastKind::Info);
            return;
        }
        self.queue_running = true;
        self.start_next_queue();
    }

    fn start_next_queue(&mut self) {
        if self.job.is_some() || !self.queue_running {
            return;
        }
        let Some(exe) = self.exe.clone() else {
            self.queue_running = false;
            return;
        };

        loop {
            let Some(index) = self
                .queue
                .iter()
                .position(|item| item.status == QueueStatus::Pending)
            else {
                self.queue_running = false;
                self.queue_current = None;
                self.status = "Queue complete".to_owned();
                self.notify("Queue complete", ToastKind::Success);
                return;
            };
            let item = &mut self.queue[index];
            item.status = QueueStatus::Current;
            let id = item.id;
            let label = item.label.clone();
            let input = item.input.clone();
            let output = item.output.clone();
            let args = item.args.clone();
            let multi_file_output = item.multi_file_output;

            self.queue_current = Some(id);
            self.push_log(format!("> queue · {label}"));
            match Job::start(JobSpec {
                exe: exe.clone(),
                input,
                output: output.clone(),
                args,
                multi_file_output,
            }) {
                Ok(job) => {
                    self.job = Some(ActiveJob {
                        job,
                        label: label.clone(),
                        output,
                        queue_id: Some(id),
                        progress: None,
                    });
                    self.status = format!("Rendering queue · {label}");
                    self.bottom_tab = BottomTab::Timeline;
                    self.playing = false;
                    return;
                }
                Err(error) => {
                    if let Some(item) = self.queue.iter_mut().find(|i| i.id == id) {
                        item.status = QueueStatus::Failed;
                        item.error = Some(error.clone());
                    }
                    self.push_log(format!("Error! {error}"));
                    self.notify(error, ToastKind::Error);
                    self.queue_current = None;
                }
            }
        }
    }

    fn cancel_job(&mut self) {
        let Some(mut active) = self.job.take() else {
            return;
        };
        let outcome = active.job.cancel();
        if let Some(queue_id) = active.queue_id {
            if let Some(item) = self.queue.iter_mut().find(|i| i.id == queue_id) {
                item.status = QueueStatus::Failed;
                item.error = Some("Cancelled".to_owned());
            }
        }
        self.queue_running = false;
        self.queue_current = None;
        let (status, log_line) = match outcome {
            CancelOutcome::Removed => (
                "Cancelled · partial file removed".to_owned(),
                "· cancelled; partial output removed".to_owned(),
            ),
            CancelOutcome::Clean => ("Cancelled".to_owned(), "· cancelled".to_owned()),
            CancelOutcome::CleanupFailed(error) => {
                let clean = util::sanitize_display_text(&error);
                (
                    format!("Cancelled · partial file cleanup failed: {clean}"),
                    format!("Error! cancelled; partial output cleanup failed: {clean}"),
                )
            }
        };
        self.status = status.clone();
        self.notify(status, ToastKind::Warning);
        self.push_log(log_line);
        self.playing = false;
        self.shuttle_rate = 1.0;
        self.audio_engine
            .update(None, 0.0, false, self.audio_volume, self.audio_muted, 1.0);
    }

    pub fn range_bounds(&self) -> Option<(f64, f64)> {
        match (self.in_point, self.out_point) {
            (Some(a), Some(b)) if (b - a).abs() >= 0.02 => Some((a.min(b), a.max(b))),
            _ => None,
        }
    }

    pub fn cli_command_preview(&self) -> Option<String> {
        let media = self.active_item()?;
        let (has_video, has_audio) = media
            .meta
            .as_ref()
            .map(|m| (m.has_video, m.has_audio))
            .unwrap_or((true, true));
        let args = self
            .export
            .render_args(&self.edit, has_video, has_audio)
            .ok()?;
        let out = self.export.output.clone().unwrap_or_else(|| {
            default_output(media, &self.export, self.batch_output_dir.as_deref())
        });
        let mut parts = vec![
            "auto-editor".to_owned(),
            quote_cli_arg(&media.path.display().to_string()),
            "-o".to_owned(),
            quote_cli_arg(&out.display().to_string()),
        ];
        for arg in args {
            parts.push(quote_cli_arg(&arg));
        }
        Some(parts.join(" "))
    }

    pub fn handle_actions(&mut self, actions: Vec<Action>, ctx: &egui::Context) {
        for action in actions {
            match action {
                Action::Import => self.import_dialog(),
                Action::LocateEngine => self.pick_engine_dialog(),
                Action::SelectMedia(id) => {
                    if self.active_media != Some(id) {
                        self.active_media = Some(id);
                        self.playhead = 0.0;
                        self.playing = false;
                        self.shuttle_rate = 1.0;
                        self.in_point = None;
                        self.out_point = None;
                        self.timeline_zoom = 1.0;
                        self.timeline_scroll = 0.0;
                        if !self.output_custom {
                            self.refresh_default_output();
                        }
                        self.maybe_auto_analyze(ctx);
                    }
                }
                Action::RemoveMedia(id) => self.remove_media(id),
                Action::BrowseOutput => self.browse_output(),
                Action::RevealOutput => self.reveal_output(),
                Action::OpenLastOutput => self.open_last_output(),
                Action::Analyze => {
                    if let Some(id) = self.active_media {
                        self.start_analysis(id);
                    }
                }
                Action::ExportNow => self.start_export(),
                Action::Enqueue => self.enqueue_export(),
                Action::EnqueueAll => self.enqueue_all(),
                Action::PickBatchDir => self.pick_batch_dir(),
                Action::ClearBatchDir => self.clear_batch_dir(),
                Action::StartQueue => self.start_queue(),
                Action::ClearFinishedQueue => {
                    let before = self.queue.len();
                    self.queue.retain(|item| {
                        matches!(item.status, QueueStatus::Pending | QueueStatus::Current)
                    });
                    if self.queue.len() == before {
                        self.notify("No finished jobs to clear.", ToastKind::Info);
                    } else {
                        self.notify("Finished queue items cleared", ToastKind::Info);
                    }
                }
                Action::RemoveQueue(id) => {
                    if self.queue_current != Some(id) {
                        self.queue.retain(|item| item.id != id);
                    }
                }
                Action::CancelJob => self.cancel_job(),
                Action::ToggleTheme => {
                    self.theme_mode = self.theme_mode.toggled();
                    self.palette = Palette::get(self.theme_mode);
                    theme::apply(ctx, self.theme_mode);
                }
                Action::ToggleMediaBin => self.show_media_bin = !self.show_media_bin,
                Action::ToggleInspector => self.show_inspector = !self.show_inspector,
                Action::ToggleTimelineIndex => self.show_timeline_index = !self.show_timeline_index,
                Action::ToggleSnapping => self.snapping = !self.snapping,
                Action::ToggleWaveforms => self.show_waveforms = !self.show_waveforms,
                Action::TogglePreviewCuts => {
                    self.preview_cuts = !self.preview_cuts;
                }
                Action::ToggleAutoReanalyze => {
                    self.auto_reanalyze = !self.auto_reanalyze;
                    if self.auto_reanalyze {
                        self.last_edit_change_at = Some(self.frame_time);
                    }
                }
                Action::ToggleAudioMute => self.audio_muted = !self.audio_muted,
                Action::ToggleShortcuts => self.show_shortcuts = !self.show_shortcuts,
                Action::ClearLogs => {
                    self.logs.clear();
                    self.unread_console_errors = false;
                }
                Action::SaveCustomPreset(name) => self.save_custom_preset(name),
                Action::ApplyCustomPreset(idx) => self.apply_custom_preset(idx),
                Action::DeleteCustomPreset(idx) => self.delete_custom_preset(idx),
                Action::SetInspector(tab) => {
                    self.inspector_tab = tab;
                    self.show_inspector = true;
                }
                Action::SetBottom(tab) => {
                    self.bottom_tab = tab;
                    if tab == BottomTab::Console {
                        self.unread_console_errors = false;
                    }
                }
                Action::SetExportFormat(fmt) => {
                    self.export.format = fmt;
                    self.refresh_output_for_format();
                }
                Action::TogglePlay => self.toggle_play(),
                Action::SeekStart => {
                    self.playhead = 0.0;
                    self.playing = false;
                    self.shuttle_rate = 1.0;
                    self.audio_engine.force_seek(0.0);
                }
                Action::SeekEnd => {
                    let end = self.active_item().map(|m| m.duration()).unwrap_or(0.0);
                    self.playhead = end;
                    self.playing = false;
                    self.shuttle_rate = 1.0;
                    self.audio_engine.force_seek(end);
                }
                Action::SeekTime(t) => {
                    let dur = self.active_item().map(|m| m.duration()).unwrap_or(0.0);
                    self.playhead = t.clamp(0.0, dur);
                    self.playing = false;
                    self.shuttle_rate = 1.0;
                    self.audio_engine.force_seek(self.playhead);
                    self.ensure_playhead_visible();
                }
                Action::PrevCut => {
                    if let Some(target) = self
                        .active_item()
                        .and_then(|m| m.prev_boundary(self.playhead))
                    {
                        self.playhead = target;
                        self.playing = false;
                        self.shuttle_rate = 1.0;
                        self.audio_engine.force_seek(target);
                        self.ensure_playhead_visible();
                    }
                }
                Action::NextCut => {
                    if let Some(target) = self
                        .active_item()
                        .and_then(|m| m.next_boundary(self.playhead))
                    {
                        self.playhead = target;
                        self.playing = false;
                        self.shuttle_rate = 1.0;
                        self.audio_engine.force_seek(target);
                        self.ensure_playhead_visible();
                    }
                }
                Action::SetInPoint(pt) => {
                    let dur = self.active_item().map(|m| m.duration()).unwrap_or(0.0);
                    self.in_point = pt.map(|t| t.clamp(0.0, dur));
                    if let (Some(i), Some(o)) = (self.in_point, self.out_point) {
                        if o <= i {
                            self.out_point = None;
                        }
                    }
                }
                Action::SetOutPoint(pt) => {
                    let dur = self.active_item().map(|m| m.duration()).unwrap_or(0.0);
                    self.out_point = pt.map(|t| t.clamp(0.0, dur));
                    if let (Some(i), Some(o)) = (self.in_point, self.out_point) {
                        if o <= i {
                            self.in_point = None;
                        }
                    }
                }
                Action::AddCutOutSpan(a, b) => {
                    let (s, e) = (a.min(b), a.max(b));
                    if e > s + 0.02 && self.edit.cut_outs.len() < 64 {
                        self.edit.cut_outs.push(TimeSpan {
                            start: crate::model::settings::format_time_token(s),
                            end: crate::model::settings::format_time_token(e),
                        });
                        self.notify(format!("Marked cut-out {s:.2}s – {e:.2}s"), ToastKind::Info);
                    }
                }
                Action::AddKeepSpan(a, b) => {
                    let (s, e) = (a.min(b), a.max(b));
                    if e > s + 0.02 && self.edit.add_ins.len() < 64 {
                        self.edit.add_ins.push(TimeSpan {
                            start: crate::model::settings::format_time_token(s),
                            end: crate::model::settings::format_time_token(e),
                        });
                        self.notify(format!("Forced keep {s:.2}s – {e:.2}s"), ToastKind::Info);
                    }
                }
                Action::AddSpeedSpan(a, b, speed) => {
                    let (s, e) = (a.min(b), a.max(b));
                    let spd = speed.clamp(0.25, 16.0);
                    if e > s + 0.02 && self.edit.speed_ranges.len() < 64 {
                        self.edit.speed_ranges.push(SpeedRange {
                            speed: spd,
                            start: crate::model::settings::format_time_token(s),
                            end: crate::model::settings::format_time_token(e),
                        });
                        self.notify(
                            format!("Set {spd:.2}× speed {s:.2}s – {e:.2}s"),
                            ToastKind::Info,
                        );
                    }
                }
                Action::AddMarkerAt(t) => {
                    if self.edit.markers.len() < 128 {
                        let dur = self.active_item().map(|m| m.duration()).unwrap_or(0.0);
                        let clamped = t.clamp(0.0, dur.max(0.0));
                        let idx = self.edit.markers.len() + 1;
                        self.edit.markers.push(TimelineMarker {
                            time: crate::model::settings::format_time_token(clamped),
                            name: format!("Marker {idx}"),
                            color: MarkerColor::Blue,
                        });
                        self.notify(format!("Marker {idx} at {clamped:.2}s"), ToastKind::Info);
                    }
                }
            }
        }
    }

    fn pick_engine_dialog(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter("Auto-Editor executable", &["exe"]);
        if let Some(dir) = &self.last_dir {
            if dir.is_dir() {
                dialog = dialog.set_directory(dir);
            }
        }
        let Some(path) = dialog.pick_file() else {
            return;
        };
        match engine::validate_exe(&path) {
            Ok(version) => {
                let abs = match util::resolve_abs_path(&path) {
                    Ok(abs) => abs,
                    Err(error) => {
                        self.notify(error, ToastKind::Error);
                        return;
                    }
                };
                self.exe = Some(abs.clone());
                self.exe_version = Some(version.clone());
                self.backend_error = None;
                self.last_dir = abs.parent().map(Path::to_path_buf);
                self.status = format!("Engine {version} ready");
                self.notify(format!("Engine {version} located"), ToastKind::Success);
                self.push_log(format!("· engine set to {}", abs.display()));
                let retry_ids: Vec<(u64, PathBuf)> = self
                    .media
                    .iter_mut()
                    .filter(|m| m.meta.is_none() && m.probe_error.is_some())
                    .map(|m| {
                        m.probe_error = None;
                        (m.id, m.path.clone())
                    })
                    .collect();
                for (id, path) in retry_ids {
                    let cancel = Arc::new(AtomicBool::new(false));
                    if let Some(old) = self.probe_cancels.insert(id, Arc::clone(&cancel)) {
                        old.store(true, Ordering::Relaxed);
                    }
                    let handle = engine::probe_async(
                        abs.clone(),
                        id,
                        path,
                        cancel,
                        self.probe_tx.clone(),
                    );
                    if let Some(old) = self.probe_threads.insert(id, handle) {
                        util::join_thread_bounded(Some(old), Duration::from_millis(250));
                    }
                }
            }
            Err(error) => {
                self.notify(error, ToastKind::Error);
            }
        }
    }

    fn toggle_play(&mut self) {
        if let Some(media) = self.active_item() {
            let duration = media.duration();
            self.playing = !self.playing;
            self.shuttle_rate = 1.0;
            if self.playing && duration > 0.0 && self.playhead >= duration - 0.01 {
                self.playhead = 0.0;
            }
        }
    }

    fn shuttle_backward(&mut self) {
        if self.active_item().is_none() {
            return;
        }
        if !self.playing {
            if self.playhead > 0.01 {
                self.playing = true;
                self.shuttle_rate = -1.0;
            }
        } else if self.shuttle_rate > 1.5 {
            self.shuttle_rate *= 0.5;
        } else if self.shuttle_rate > 0.0 {
            self.shuttle_rate = -1.0;
        } else {
            self.shuttle_rate = (self.shuttle_rate * 2.0).max(-4.0);
        }
    }

    fn shuttle_forward(&mut self) {
        let Some(duration) = self.active_item().map(|m| m.duration()) else {
            return;
        };
        if !self.playing {
            self.playing = true;
            self.shuttle_rate = 1.0;
            if duration > 0.0 && self.playhead >= duration - 0.01 {
                self.playhead = 0.0;
            }
        } else if self.shuttle_rate < -1.5 {
            self.shuttle_rate *= 0.5;
        } else if self.shuttle_rate < 0.0 {
            self.shuttle_rate = 1.0;
        } else {
            self.shuttle_rate = (self.shuttle_rate * 2.0).min(4.0);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.show_shortcuts && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.show_shortcuts = false;
            return;
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let mut actions = Vec::new();
        let (
            space,
            f_key,
            i_key,
            p_key,
            m_key,
            j_key,
            k_key,
            l_key,
            open_bracket,
            close_bracket,
            backslash,
            help_key,
            home,
            end,
            left,
            right,
            shift,
            ctrl,
            o_key,
            plus,
            minus,
        ) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::Space),
                input.key_pressed(egui::Key::F),
                input.key_pressed(egui::Key::I),
                input.key_pressed(egui::Key::P),
                input.key_pressed(egui::Key::M),
                input.key_pressed(egui::Key::J),
                input.key_pressed(egui::Key::K),
                input.key_pressed(egui::Key::L),
                input.key_pressed(egui::Key::OpenBracket),
                input.key_pressed(egui::Key::CloseBracket),
                input.key_pressed(egui::Key::Backslash),
                input.key_pressed(egui::Key::F1)
                    || input.key_pressed(egui::Key::Questionmark)
                    || (input.key_pressed(egui::Key::Slash) && input.modifiers.shift),
                input.key_pressed(egui::Key::Home),
                input.key_pressed(egui::Key::End),
                input.key_pressed(egui::Key::ArrowLeft),
                input.key_pressed(egui::Key::ArrowRight),
                input.modifiers.shift,
                input.modifiers.ctrl || input.modifiers.command,
                input.key_pressed(egui::Key::O),
                input.key_pressed(egui::Key::Equals) || input.key_pressed(egui::Key::Plus),
                input.key_pressed(egui::Key::Minus),
            )
        });

        if ctrl && o_key {
            actions.push(Action::Import);
        }
        if help_key && !ctrl {
            actions.push(Action::ToggleShortcuts);
        }
        if space {
            actions.push(Action::TogglePlay);
        }
        if j_key && !ctrl {
            self.shuttle_backward();
        }
        if k_key && !ctrl {
            self.playing = false;
            self.shuttle_rate = 1.0;
        }
        if l_key && !ctrl {
            self.shuttle_forward();
        }
        if p_key && !ctrl {
            actions.push(Action::TogglePreviewCuts);
        }
        if m_key && !ctrl && self.active_item().is_some() {
            actions.push(Action::AddMarkerAt(self.playhead));
        }
        if open_bracket && !ctrl && self.active_item().is_some() {
            actions.push(Action::SetInPoint(Some(self.playhead)));
        }
        if close_bracket && !ctrl && self.active_item().is_some() {
            actions.push(Action::SetOutPoint(Some(self.playhead)));
        }
        if backslash && !ctrl {
            actions.push(Action::SetInPoint(None));
            actions.push(Action::SetOutPoint(None));
        }
        if f_key && !ctrl {
            self.fit_timeline();
        }
        if i_key && !ctrl {
            actions.push(Action::ToggleTimelineIndex);
        }
        if home {
            actions.push(Action::SeekStart);
        }
        if end {
            actions.push(Action::SeekEnd);
        }
        if left {
            if shift {
                actions.push(Action::PrevCut);
            } else if let Some(media) = self.active_item() {
                let step = 1.0 / media.fps().max(1.0);
                actions.push(Action::SeekTime(self.playhead - step));
            }
        }
        if right {
            if shift {
                actions.push(Action::NextCut);
            } else if let Some(media) = self.active_item() {
                let step = 1.0 / media.fps().max(1.0);
                actions.push(Action::SeekTime(self.playhead + step));
            }
        }
        if plus {
            let anchor = self.playhead;
            self.set_zoom_around(self.timeline_zoom * 1.35, anchor);
        }
        if minus {
            let anchor = self.playhead;
            self.set_zoom_around(self.timeline_zoom / 1.35, anchor);
        }

        if !actions.is_empty() {
            self.handle_actions(actions, ctx);
        }
    }

    fn poll_dropped_files(&mut self, ctx: &egui::Context) {
        let (dropped, hovering) = ctx.input(|input| {
            let dropped = input
                .raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect::<Vec<_>>();
            (dropped, !input.raw.hovered_files.is_empty())
        });
        self.drop_active = hovering;
        for path in dropped {
            self.add_media(path);
        }
    }

    fn tick_playback(&mut self, ctx: &egui::Context) {
        let mut eff_audio_speed = self.shuttle_rate.abs().clamp(0.25, 4.0);
        if self.playing {
            let Some(media) = self.active_item() else {
                self.playing = false;
                self.sync_audio(1.0);
                return;
            };
            let dt = ctx.input(|i| i.stable_dt).min(0.1) as f64;
            let (next_pos, still_playing, rate) = compute_preview_step(
                media,
                self.playhead,
                dt,
                self.shuttle_rate,
                self.preview_cuts,
            );
            self.playhead = next_pos;
            self.playing = still_playing;
            if !still_playing {
                self.shuttle_rate = 1.0;
            }
            eff_audio_speed = rate;
            self.ensure_playhead_visible();
            ctx.request_repaint();
        }
        self.sync_audio(eff_audio_speed);
    }

    fn sync_audio(&mut self, effective_speed: f64) {
        let play_audio = self.playing && effective_speed > 0.0;
        let (source, segment_muted) = match self.active_item() {
            Some(m) => {
                let seg_muted = self.preview_cuts
                    && matches!(m.status_at(self.playhead), Some((_, SegmentKind::Muted)));
                (Some((m.id, m.path.clone())), seg_muted)
            }
            None => (None, false),
        };
        let speed = effective_speed.abs().clamp(0.25, 4.0);
        self.audio_engine.update(
            source,
            self.playhead,
            play_audio,
            self.audio_volume,
            self.audio_muted || segment_muted,
            speed,
        );
    }

    pub fn ensure_playhead_visible(&mut self) {
        let duration = self.active_item().map(|m| m.duration()).unwrap_or(0.0);
        if duration <= 0.0 {
            return;
        }
        let visible = duration / self.timeline_zoom.max(1.0) as f64;
        let max_scroll = (duration - visible).max(0.0);
        if self.playhead < self.timeline_scroll || self.playhead > self.timeline_scroll + visible {
            self.timeline_scroll = (self.playhead - visible * 0.35).clamp(0.0, max_scroll);
        }
    }

    pub fn set_zoom_around(&mut self, new_zoom: f32, anchor_time: f64) {
        let duration = self.active_item().map(|m| m.duration()).unwrap_or(0.0);
        if duration <= 0.0 {
            self.timeline_zoom = new_zoom.clamp(1.0, 24.0);
            self.timeline_scroll = 0.0;
            return;
        }
        let old_visible = duration / self.timeline_zoom.max(1.0) as f64;
        let anchor_ratio = ((anchor_time - self.timeline_scroll) / old_visible).clamp(0.0, 1.0);
        self.timeline_zoom = new_zoom.clamp(1.0, 24.0);
        let new_visible = duration / self.timeline_zoom as f64;
        self.timeline_scroll = (anchor_time - anchor_ratio * new_visible)
            .clamp(0.0, (duration - new_visible).max(0.0));
    }

    pub fn scroll_timeline(&mut self, delta_seconds: f64) {
        let duration = self.active_item().map(|m| m.duration()).unwrap_or(0.0);
        let visible = duration / self.timeline_zoom.max(1.0) as f64;
        self.timeline_scroll =
            (self.timeline_scroll + delta_seconds).clamp(0.0, (duration - visible).max(0.0));
    }

    pub fn fit_timeline(&mut self) {
        self.timeline_zoom = 1.0;
        self.timeline_scroll = 0.0;
    }

    fn poll_video(&mut self, ctx: &egui::Context) {
        let mut got_update = false;

        while let Ok(msg) = self.video_engine.frame_rx.try_recv() {
            match msg {
                VideoMsg::Frame(frame) => {
                    if !valid_rgba_layout(
                        frame.width,
                        frame.height,
                        frame.rgba.len(),
                        MAX_PREVIEW_DIMENSION,
                    ) {
                        continue;
                    }
                    let image = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
                        [frame.width, frame.height],
                        &frame.rgba,
                    ));
                    let bucket = (frame.time_secs * 25.0).round() as i64;
                    if let Some(pos) = self
                        .frame_cache
                        .iter()
                        .position(|c| c.media_id == frame.media_id && c.bucket == bucket)
                    {
                        self.frame_cache.remove(pos);
                    }
                    if self.frame_cache.len() >= MAX_CACHED_FRAMES {
                        self.frame_cache.pop_front();
                    }
                    self.frame_cache.push_back(CachedFrame {
                        media_id: frame.media_id,
                        bucket,
                        time_secs: frame.time_secs,
                        image: Arc::clone(&image),
                    });
                    self.trim_frame_cache();

                    if self.active_media == Some(frame.media_id) {
                        self.set_viewer_image(
                            ctx,
                            frame.media_id,
                            frame.time_secs,
                            Arc::clone(&image),
                        );
                        self.preview_errors.remove(&frame.media_id);
                        got_update = true;
                    }
                }
                VideoMsg::Unavailable { media_id, reason } => {
                    let reason: String = util::sanitize_display_text(&reason)
                        .chars()
                        .take(MAX_PREVIEW_ERROR_CHARS)
                        .collect();
                    self.preview_errors.insert(media_id, reason);
                    got_update = true;
                }
            }
        }

        while let Ok(msg) = self.video_engine.strip_rx.try_recv() {
            match msg {
                FilmstripMsg::Thumb {
                    media_id,
                    time_secs,
                    width,
                    height,
                    rgba,
                } => {
                    let valid = valid_rgba_layout(
                        width,
                        height,
                        rgba.len(),
                        MAX_THUMB_DIMENSION,
                    );
                    let media_exists = self.media.iter().any(|m| m.id == media_id);
                    let has_room = self
                        .filmstrips
                        .get(&media_id)
                        .map(|list| list.len() < MAX_FILMSTRIP_THUMBS_PER_MEDIA)
                        .unwrap_or(true);
                    if valid && media_exists && has_room && time_secs.is_finite() {
                        let image =
                            egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba);
                        let texture = ctx.load_texture(
                            format!("strip-{media_id}-{time_secs:.3}"),
                            image,
                            egui::TextureOptions::LINEAR,
                        );
                        let list = self.filmstrips.entry(media_id).or_default();
                        list.push(FilmThumb { time_secs, texture });
                        list.sort_by(|a, b| {
                            a.time_secs
                                .partial_cmp(&b.time_secs)
                                .unwrap_or(std::cmp::Ordering::Equal)
                        });
                        self.trim_filmstrips(media_id);
                        got_update = true;
                    }
                }
                FilmstripMsg::Finished => {
                    got_update = true;
                }
            }
        }

        if got_update {
            ctx.request_repaint();
        }
    }

    /// Keep total filmstrip GPU textures bounded by evicting whole strips for
    /// inactive media (which also clears their requested marker so they can be
    /// regenerated if the user returns to them). The active strip is small
    /// enough (<= MAX_FILMSTRIP_THUMBS_PER_MEDIA) to always fit under the cap.
    fn trim_filmstrips(&mut self, keep_media: u64) {
        let counts: Vec<(u64, usize)> = self
            .filmstrips
            .iter()
            .map(|(id, list)| (*id, list.len()))
            .collect();
        for id in
            filmstrip_eviction_ids(&counts, keep_media, MAX_FILMSTRIP_TEXTURES_TOTAL)
        {
            self.filmstrips.remove(&id);
            self.filmstrip_requested.remove(&id);
        }
    }

    /// Evict oldest decoded frames until both the count and the byte budget
    /// fit. This keeps scrubbing history bounded (~24 MB) no matter how long
    /// playback runs or how many clips are loaded.
    fn trim_frame_cache(&mut self) {
        let frame_bytes = |frame: &CachedFrame| frame.image.pixels().len() * 4;
        let mut bytes: usize = self.frame_cache.iter().map(frame_bytes).sum();
        while self.frame_cache.len() > 1
            && (self.frame_cache.len() > MAX_CACHED_FRAMES || bytes > MAX_FRAME_CACHE_BYTES)
        {
            let Some(oldest) = self.frame_cache.pop_front() else {
                break;
            };
            bytes = bytes.saturating_sub(frame_bytes(&oldest));
        }
    }

    fn set_viewer_image(
        &mut self,
        ctx: &egui::Context,
        media_id: u64,
        time_secs: f64,
        image: Arc<egui::ColorImage>,
    ) {
        // Hand the shared frame straight to egui: no deep pixel copy per video
        // frame, and the texture upload references the same allocation that is
        // already in the scrub cache.
        if let Some(tex) = &mut self.viewer_texture {
            tex.set(image, egui::TextureOptions::LINEAR);
        } else {
            self.viewer_texture =
                Some(ctx.load_texture("viewer-preview", image, egui::TextureOptions::LINEAR));
        }
        self.viewer_frame_media = Some(media_id);
        self.viewer_frame_time = time_secs;
    }

    fn update_video_requests(&mut self, ctx: &egui::Context) {
        let Some((id, path, duration, audio_only, has_meta)) = self.active_item().map(|m| {
            (
                m.id,
                m.path.clone(),
                m.duration(),
                m.is_audio_only(),
                m.meta.is_some(),
            )
        }) else {
            self.viewer_frame_media = None;
            return;
        };

        if audio_only {
            self.viewer_frame_media = None;
            return;
        }

        if has_meta && duration > 0.0 && !self.filmstrip_requested.contains(&id) {
            self.filmstrip_requested.insert(id);
            self.video_engine
                .request_filmstrip(id, path.clone(), duration, 18);
        }

        if self.preview_errors.contains_key(&id) {
            return;
        }

        let target = self.preview_target_time();
        let bucket = (target * 25.0).round() as i64;
        if let Some(cached) = self
            .frame_cache
            .iter()
            .find(|c| c.media_id == id && c.bucket == bucket)
        {
            let img = Arc::clone(&cached.image);
            let t = cached.time_secs;
            if self.viewer_frame_media != Some(id) || (self.viewer_frame_time - t).abs() > 0.005 {
                self.set_viewer_image(ctx, id, t, img);
                ctx.request_repaint();
            }
            return;
        }

        self.video_engine.request_frame(id, path, target);
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame_time = ctx.input(|i| i.time);
        self.poll_probe();
        self.poll_analysis();
        self.poll_job(ctx);
        self.poll_video(ctx);
        self.poll_dropped_files(ctx);
        self.maybe_auto_analyze(ctx);
        self.handle_shortcuts(ctx);
        self.tick_playback(ctx);
        self.update_video_requests(ctx);

        if let Some(toast) = &self.toast {
            if toast.created.elapsed() > Duration::from_millis(5400) {
                self.toast = None;
            }
        }

        if self.job.is_some()
            || self.active_item().map(|m| m.analyzing).unwrap_or(false)
            || (self.auto_reanalyze && self.active_has_stale_cuts())
        {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        if self.playing {
            ctx.request_repaint();
        }
        if self.toast.is_some() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let mut actions = Vec::new();
        crate::ui::show(self, ui, &mut actions);
        let ctx = ui.ctx().clone();
        self.handle_actions(actions, &ctx);
        self.update_video_requests(&ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Ok(text) = serde_json::to_string(&self.persisted()) {
            storage.set_string("amar-state", text);
        }
    }

    fn auto_save_interval(&self) -> Duration {
        Duration::from_secs(20)
    }
}

fn default_output(media: &MediaItem, export: &ExportSettings, batch_dir: Option<&Path>) -> PathBuf {
    let dir = batch_dir
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(|| {
            media
                .path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
        })
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    dir.join(format!(
        "{}{}.{}",
        util::stem_or_default(&media.path),
        export.suffix(),
        export.extension()
    ))
}

fn valid_rgba_layout(
    width: usize,
    height: usize,
    byte_len: usize,
    max_dimension: usize,
) -> bool {
    width > 0
        && height > 0
        && width <= max_dimension
        && height <= max_dimension
        && width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(4))
            == Some(byte_len)
}

/// Choose whole filmstrips to evict (oldest media ids first, never the active
/// strip) until the total thumbnail count fits under the GPU texture budget.
fn filmstrip_eviction_ids(counts: &[(u64, usize)], keep_media: u64, cap: usize) -> Vec<u64> {
    let total = counts
        .iter()
        .fold(0usize, |acc, (_, len)| acc.saturating_add(*len));
    if total <= cap {
        return Vec::new();
    }
    let mut order: Vec<(u64, usize)> = counts
        .iter()
        .copied()
        .filter(|(id, _)| *id != keep_media)
        .collect();
    order.sort_unstable_by_key(|(id, _)| *id);
    let mut total = total;
    let mut evicted = Vec::new();
    for (id, len) in order {
        if total <= cap {
            break;
        }
        total = total.saturating_sub(len);
        evicted.push(id);
    }
    evicted
}

pub fn resolve_batch_output(
    media: &MediaItem,
    export: &ExportSettings,
    batch_dir: Option<&Path>,
    reserved: &[PathBuf],
) -> Result<PathBuf, String> {
    let candidate = default_output(media, export, batch_dir);
    let abs_candidate = util::resolve_abs_path(&candidate)?;
    let mut local_reserved = reserved.to_vec();
    if !local_reserved
        .iter()
        .any(|p| util::same_path(p, &media.path))
    {
        local_reserved.push(media.path.clone());
    }
    util::unique_output_path(&abs_candidate, &local_reserved)
}

pub fn compute_preview_step(
    media: &MediaItem,
    playhead: f64,
    dt: f64,
    rate: f64,
    preview_cuts: bool,
) -> (f64, bool, f64) {
    let duration = media.duration();
    if duration <= 0.0 || dt <= 0.0 || rate == 0.0 {
        return (playhead.clamp(0.0, duration.max(0.0)), false, rate);
    }

    if !preview_cuts || !media.has_analysis() || media.segments.is_empty() {
        let next = playhead + dt * rate;
        if rate > 0.0 && next >= duration {
            return (duration, false, rate);
        }
        if rate < 0.0 && next <= 0.0 {
            return (0.0, false, rate);
        }
        return (next, true, rate);
    }

    let eps = 0.0005;
    if rate > 0.0 {
        if let Some((idx, seg)) = media
            .segments
            .iter()
            .enumerate()
            .find(|(_, s)| playhead >= s.start - eps && playhead < s.end - eps)
        {
            let eff_rate = rate * segment_speed_factor(seg.kind);
            let next = playhead + dt * eff_rate;
            if next >= seg.end - eps {
                if let Some(next_seg) = media.segments.get(idx + 1) {
                    return (
                        next_seg.start.clamp(0.0, duration),
                        true,
                        rate * segment_speed_factor(next_seg.kind),
                    );
                }
                return (seg.end.min(duration), false, eff_rate);
            }
            return (next, true, eff_rate);
        }
        if let Some(next_seg) = media.segments.iter().find(|s| s.start >= playhead - eps) {
            return (
                next_seg.start.clamp(0.0, duration),
                true,
                rate * segment_speed_factor(next_seg.kind),
            );
        }
        let end = media
            .segments
            .last()
            .map(|s| s.end.min(duration))
            .unwrap_or(duration);
        (end, false, rate)
    } else {
        if let Some((idx, seg)) = media
            .segments
            .iter()
            .enumerate()
            .rev()
            .find(|(_, s)| playhead > s.start + eps && playhead <= s.end + eps)
        {
            let eff_rate = rate * segment_speed_factor(seg.kind);
            let next = playhead + dt * eff_rate;
            if next <= seg.start + eps {
                if idx > 0 {
                    let prev_seg = &media.segments[idx - 1];
                    return (
                        prev_seg.end.clamp(0.0, duration),
                        true,
                        rate * segment_speed_factor(prev_seg.kind),
                    );
                }
                return (seg.start.max(0.0), false, eff_rate);
            }
            return (next, true, eff_rate);
        }
        if let Some(prev_seg) = media
            .segments
            .iter()
            .rev()
            .find(|s| s.end <= playhead + eps)
        {
            return (
                prev_seg.end.clamp(0.0, duration),
                true,
                rate * segment_speed_factor(prev_seg.kind),
            );
        }
        let start = media
            .segments
            .first()
            .map(|s| s.start.max(0.0))
            .unwrap_or(0.0);
        (start, false, rate)
    }
}

fn segment_speed_factor(kind: SegmentKind) -> f64 {
    match kind {
        SegmentKind::Speed(s) => s.max(0.1),
        SegmentKind::Keep | SegmentKind::Muted => 1.0,
    }
}

fn quote_cli_arg(arg: &str) -> String {
    let needs_quote = arg.is_empty()
        || arg.chars().any(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '\''
                        | '&'
                        | '|'
                        | ';'
                        | '('
                        | ')'
                        | '$'
                        | '`'
                        | '%'
                        | '!'
                        | '^'
                        | '<'
                        | '>'
                        | '*'
                        | '?'
                )
        });
    if !needs_quote {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            }
            _ => {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                backslashes = 0;
                out.push(c);
            }
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}
