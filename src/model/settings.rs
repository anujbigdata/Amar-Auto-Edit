use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::util;

fn default_true() -> bool {
    true
}

fn default_audio_threshold() -> f32 {
    4.0
}

fn default_motion_threshold() -> f32 {
    0.02
}

fn default_video_bitrate() -> String {
    "13M".to_owned()
}

fn default_scale() -> f32 {
    1.0
}

fn default_crf() -> f32 {
    18.0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DetectionMethod {
    #[default]
    Audio,
    Motion,
    AudioOrMotion,
    Subtitle,
    All,
    None,
    Custom,
}

impl DetectionMethod {
    pub fn label(self) -> &'static str {
        match self {
            Self::Audio => "Audio silence",
            Self::Motion => "Visual motion",
            Self::AudioOrMotion => "Audio + Motion",
            Self::Subtitle => "Subtitle match",
            Self::All => "Keep all",
            Self::None => "Cut all",
            Self::Custom => "Custom expr",
        }
    }

    pub const ALL: [Self; 7] = [
        Self::Audio,
        Self::Motion,
        Self::AudioOrMotion,
        Self::Subtitle,
        Self::All,
        Self::None,
        Self::Custom,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioStreamSel {
    #[default]
    DefaultTrack,
    All,
    Track1,
    Track2,
}

impl AudioStreamSel {
    pub fn label(self) -> &'static str {
        match self {
            Self::DefaultTrack => "Track 1 (default)",
            Self::All => "All audio tracks",
            Self::Track1 => "Stream 0",
            Self::Track2 => "Stream 1",
        }
    }

    pub const ALL: [Self; 4] = [Self::DefaultTrack, Self::All, Self::Track1, Self::Track2];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    #[default]
    Podcast,
    TalkingHead,
    Lecture6Pct,
    Vlog,
    Cinematic,
    Custom,
}

impl Preset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Podcast => "Podcast",
            Self::TalkingHead => "Talking head",
            Self::Lecture6Pct => "Lecture 6%",
            Self::Vlog => "Vlog",
            Self::Cinematic => "Cinematic",
            Self::Custom => "Custom",
        }
    }

    pub const ALL: [Self; 5] = [
        Self::Podcast,
        Self::TalkingHead,
        Self::Lecture6Pct,
        Self::Vlog,
        Self::Cinematic,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InactiveAction {
    #[default]
    Cut,
    Mute,
    Speed2,
    Speed4,
    Keep,
}

impl InactiveAction {
    pub fn cli(self) -> &'static str {
        match self {
            Self::Cut => "cut",
            // Auto-Editor 31.11.0 uses `volume:0` rather than `mute`.
            Self::Mute => "volume:0",
            Self::Speed2 => "speed:2",
            Self::Speed4 => "speed:4",
            Self::Keep => "nil",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActiveAction {
    #[default]
    Keep,
    Speed15,
    Speed2,
}

impl ActiveAction {
    pub fn cli(self) -> &'static str {
        match self {
            Self::Keep => "nil",
            Self::Speed15 => "speed:1.5",
            Self::Speed2 => "speed:2",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransitionKind {
    #[default]
    Dissolve,
    Push,
    ClockWipe,
    ConstantPower,
    ExponentialFade,
}

impl TransitionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dissolve => "Dissolve (video + audio)",
            Self::Push => "Push (Premiere)",
            Self::ClockWipe => "Clock wipe (Premiere)",
            Self::ConstantPower => "Constant power (audio)",
            Self::ExponentialFade => "Exponential fade (audio)",
        }
    }

    pub fn cli(self) -> &'static str {
        match self {
            Self::Dissolve => "dissolve",
            Self::Push => "push",
            Self::ClockWipe => "clock-wipe",
            Self::ConstantPower => "constant-power",
            Self::ExponentialFade => "exponential-fade",
        }
    }

    pub const ALL: [Self; 5] = [
        Self::Dissolve,
        Self::Push,
        Self::ClockWipe,
        Self::ConstantPower,
        Self::ExponentialFade,
    ];
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TransitionSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub kind: TransitionKind,
    #[serde(default = "default_trans_dur")]
    pub duration: f32,
    #[serde(default = "default_trans_min")]
    pub min_cut: f32,
}

fn default_trans_dur() -> f32 {
    0.25
}

fn default_trans_min() -> f32 {
    1.0
}

impl Default for TransitionSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: TransitionKind::Dissolve,
            duration: 0.25,
            min_cut: 1.0,
        }
    }
}

impl TransitionSettings {
    pub fn sanitize(&mut self) {
        self.duration = sanitize_f32(self.duration, 0.25, 0.05, 2.0);
        self.min_cut = sanitize_f32(self.min_cut, 1.0, 0.0, 5.0);
    }

    pub fn cli_arg(&self) -> String {
        format!(
            "{}:{:.2}s:{:.2}s",
            self.kind.cli(),
            self.duration,
            self.min_cut
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeSpan {
    pub start: String,
    pub end: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpeedRange {
    pub speed: f32,
    pub start: String,
    pub end: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkerColor {
    #[default]
    Blue,
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Purple,
    Pink,
    White,
}

impl MarkerColor {
    pub fn cli(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Cyan => "cyan",
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::White => "white",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Red => "Red",
            Self::Orange => "Orange",
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Cyan => "Cyan",
            Self::Purple => "Purple",
            Self::Pink => "Pink",
            Self::White => "White",
        }
    }

    pub const ALL: [Self; 9] = [
        Self::Blue,
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Cyan,
        Self::Purple,
        Self::Pink,
        Self::White,
    ];
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineMarker {
    pub time: String,
    pub name: String,
    #[serde(default)]
    pub color: MarkerColor,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EditSettings {
    pub method: DetectionMethod,
    #[serde(default = "default_audio_threshold")]
    pub audio_threshold: f32,
    #[serde(default = "default_motion_threshold")]
    pub motion_threshold: f32,
    #[serde(default)]
    pub audio_stream: AudioStreamSel,
    #[serde(default)]
    pub subtitle_pattern: String,
    #[serde(default)]
    pub custom_expr: String,
    pub margin_before: f32,
    pub margin_after: f32,
    pub smooth_min_cut: f32,
    pub smooth_min_clip: f32,
    pub when_inactive: InactiveAction,
    pub when_active: ActiveAction,
    #[serde(default = "default_true")]
    pub keep_audio: bool,
    #[serde(default = "default_true")]
    pub keep_video: bool,
    #[serde(default = "default_true")]
    pub keep_subtitles: bool,
    #[serde(default = "default_true")]
    pub keep_data: bool,
    #[serde(default = "default_true")]
    pub use_cache: bool,
    #[serde(default)]
    pub transition: TransitionSettings,
    #[serde(default)]
    pub cut_outs: Vec<TimeSpan>,
    #[serde(default)]
    pub add_ins: Vec<TimeSpan>,
    #[serde(default)]
    pub speed_ranges: Vec<SpeedRange>,
    #[serde(default)]
    pub markers: Vec<TimelineMarker>,
    pub preset: Preset,
}

impl Default for EditSettings {
    fn default() -> Self {
        let mut settings = Self {
            method: DetectionMethod::Audio,
            audio_threshold: 4.0,
            motion_threshold: 0.02,
            audio_stream: AudioStreamSel::DefaultTrack,
            subtitle_pattern: String::new(),
            custom_expr: "audio:threshold=6%".to_owned(),
            margin_before: 0.20,
            margin_after: 0.30,
            smooth_min_cut: 0.30,
            smooth_min_clip: 0.15,
            when_inactive: InactiveAction::Cut,
            when_active: ActiveAction::Keep,
            keep_audio: true,
            keep_video: true,
            keep_subtitles: true,
            keep_data: true,
            use_cache: true,
            transition: TransitionSettings::default(),
            cut_outs: Vec::new(),
            add_ins: Vec::new(),
            speed_ranges: Vec::new(),
            markers: Vec::new(),
            preset: Preset::Podcast,
        };
        settings.apply_preset(Preset::Podcast);
        settings
    }
}

impl EditSettings {
    pub fn sanitize(&mut self) {
        self.audio_threshold = sanitize_f32(self.audio_threshold, 4.0, 0.5, 30.0);
        self.motion_threshold = sanitize_f32(self.motion_threshold, 0.02, 0.005, 0.25);
        self.margin_before = sanitize_f32(self.margin_before, 0.20, 0.0, 2.0);
        self.margin_after = sanitize_f32(self.margin_after, 0.30, 0.0, 2.0);
        self.smooth_min_cut = sanitize_f32(self.smooth_min_cut, 0.30, 0.0, 1.5);
        self.smooth_min_clip = sanitize_f32(self.smooth_min_clip, 0.15, 0.0, 1.5);
        self.subtitle_pattern = sanitize_cli_fragment(&self.subtitle_pattern, 64);
        self.custom_expr = sanitize_cli_fragment(&self.custom_expr, 160);
        self.transition.sanitize();
        self.cut_outs.truncate(64);
        self.add_ins.truncate(64);
        self.speed_ranges.truncate(64);
        self.markers.truncate(128);
        for span in self.cut_outs.iter_mut().chain(self.add_ins.iter_mut()) {
            span.start = sanitize_time_token(&span.start);
            span.end = sanitize_time_token(&span.end);
        }
        for sr in &mut self.speed_ranges {
            sr.speed = sanitize_f32(sr.speed, 2.0, 0.25, 16.0);
            sr.start = sanitize_time_token(&sr.start);
            sr.end = sanitize_time_token(&sr.end);
        }
        for m in &mut self.markers {
            m.time = sanitize_time_token(&m.time);
            m.name = sanitize_cli_fragment(&m.name, 48).replace(',', " ");
        }
    }

    fn audio_expr(&self) -> String {
        let pct = format_clean_percent(self.audio_threshold);
        match self.audio_stream {
            AudioStreamSel::DefaultTrack => format!("audio:threshold={pct}%"),
            AudioStreamSel::All => format!("audio:threshold={pct}%,stream=all"),
            AudioStreamSel::Track1 => format!("audio:threshold={pct}%,stream=0"),
            AudioStreamSel::Track2 => format!("audio:threshold={pct}%,stream=1"),
        }
    }

    pub fn edit_expr(&self) -> String {
        match self.method {
            DetectionMethod::Audio => self.audio_expr(),
            DetectionMethod::Motion => format!("motion:threshold={:.3}", self.motion_threshold),
            DetectionMethod::AudioOrMotion => format!(
                "(or {} motion:threshold={:.3})",
                self.audio_expr(),
                self.motion_threshold
            ),
            DetectionMethod::Subtitle => {
                let pat: String = sanitize_cli_fragment(&self.subtitle_pattern, 64)
                    .chars()
                    .filter(|c| !matches!(c, ',' | '(' | ')') && !c.is_whitespace())
                    .collect();
                if pat.is_empty() {
                    "subtitle:pattern=.*".to_owned()
                } else {
                    format!("subtitle:pattern={pat}")
                }
            }
            DetectionMethod::All => "all".to_owned(),
            DetectionMethod::None => "none".to_owned(),
            DetectionMethod::Custom => {
                let expr = sanitize_cli_fragment(&self.custom_expr, 160);
                if expr.is_empty() || expr.starts_with('-') {
                    "audio:threshold=4%".to_owned()
                } else {
                    expr
                }
            }
        }
    }

    pub fn apply_preset(&mut self, preset: Preset) {
        self.preset = preset;
        match preset {
            Preset::Podcast => {
                self.method = DetectionMethod::Audio;
                self.audio_threshold = 4.0;
                self.margin_before = 0.20;
                self.margin_after = 0.30;
                self.smooth_min_cut = 0.30;
                self.smooth_min_clip = 0.15;
                self.when_inactive = InactiveAction::Cut;
                self.when_active = ActiveAction::Keep;
            }
            Preset::TalkingHead => {
                self.method = DetectionMethod::Audio;
                self.audio_threshold = 3.0;
                self.margin_before = 0.12;
                self.margin_after = 0.20;
                self.smooth_min_cut = 0.20;
                self.smooth_min_clip = 0.10;
                self.when_inactive = InactiveAction::Cut;
                self.when_active = ActiveAction::Keep;
            }
            Preset::Lecture6Pct => {
                self.method = DetectionMethod::Audio;
                self.audio_threshold = 6.0;
                self.margin_before = 0.20;
                self.margin_after = 0.30;
                self.smooth_min_cut = 0.20;
                self.smooth_min_clip = 0.10;
                self.when_inactive = InactiveAction::Cut;
                self.when_active = ActiveAction::Keep;
            }
            Preset::Vlog => {
                self.method = DetectionMethod::Audio;
                self.audio_threshold = 5.0;
                self.margin_before = 0.30;
                self.margin_after = 0.35;
                self.smooth_min_cut = 0.15;
                self.smooth_min_clip = 0.08;
                self.when_inactive = InactiveAction::Cut;
                self.when_active = ActiveAction::Keep;
            }
            Preset::Cinematic => {
                self.method = DetectionMethod::Audio;
                self.audio_threshold = 2.0;
                self.margin_before = 0.50;
                self.margin_after = 0.60;
                self.smooth_min_cut = 0.40;
                self.smooth_min_clip = 0.20;
                self.when_inactive = InactiveAction::Cut;
                self.when_active = ActiveAction::Keep;
            }
            Preset::Custom => {}
        }
    }

    /// Editing flags shared by analysis and rendering. Stream selectors are
    /// excluded here so cut analysis can inspect the full timeline.
    pub fn analysis_args(&self) -> Vec<String> {
        let mut args = vec![
            "--edit".to_owned(),
            self.edit_expr(),
            "--margin".to_owned(),
            format!(
                "{},{}",
                format_clean_secs(self.margin_before),
                format_clean_secs(self.margin_after)
            ),
            "--smooth".to_owned(),
            format!(
                "{},{}",
                format_clean_secs(self.smooth_min_cut),
                format_clean_secs(self.smooth_min_clip)
            ),
        ];
        if self.when_inactive != InactiveAction::Cut {
            args.push("--when-inactive".to_owned());
            args.push(self.when_inactive.cli().to_owned());
        }
        if self.when_active != ActiveAction::Keep {
            args.push("--when-active".to_owned());
            args.push(self.when_active.cli().to_owned());
        }
        if self.transition.enabled {
            args.push("--transition".to_owned());
            args.push(self.transition.cli_arg());
        }
        let valid_cuts: Vec<String> = self.cut_outs.iter().filter_map(valid_span).collect();
        if !valid_cuts.is_empty() {
            args.push("--cut-out".to_owned());
            args.extend(valid_cuts);
        }
        let valid_keeps: Vec<String> = self.add_ins.iter().filter_map(valid_span).collect();
        if !valid_keeps.is_empty() {
            args.push("--add-in".to_owned());
            args.extend(valid_keeps);
        }
        let valid_speeds: Vec<String> = self
            .speed_ranges
            .iter()
            .filter_map(|sr| {
                let s = sanitize_time_token(&sr.start);
                let e = sanitize_time_token(&sr.end);
                if s.is_empty() || e.is_empty() {
                    None
                } else {
                    Some(format!("{:.2},{s},{e}", sr.speed.clamp(0.25, 16.0)))
                }
            })
            .collect();
        if !valid_speeds.is_empty() {
            args.push("--set-speed".to_owned());
            args.extend(valid_speeds);
        }
        for marker in &self.markers {
            let t = sanitize_time_token(&marker.time);
            if t.is_empty() {
                continue;
            }
            let name = sanitize_cli_fragment(&marker.name, 48).replace(',', " ");
            args.push("--marker".to_owned());
            if name.is_empty() {
                args.push(t);
            } else {
                args.push(format!("{t},{name},{}", marker.color.cli()));
            }
        }
        if !self.use_cache {
            args.push("--no-cache".to_owned());
        }
        args
    }

    pub fn analysis_key(&self) -> String {
        self.analysis_args().join("\u{1f}")
    }

    pub fn render_args(&self) -> Vec<String> {
        let mut args = self.analysis_args();
        if !self.keep_audio {
            args.push("-an".to_owned());
        }
        if !self.keep_video {
            args.push("-vn".to_owned());
        }
        if !self.keep_subtitles {
            args.push("-sn".to_owned());
        }
        if !self.keep_data {
            args.push("-dn".to_owned());
        }
        args
    }
}

fn valid_span(span: &TimeSpan) -> Option<String> {
    let s = sanitize_time_token(&span.start);
    let e = sanitize_time_token(&span.end);
    if s.is_empty() || e.is_empty() {
        None
    } else {
        Some(format!("{s},{e}"))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutputFormat {
    #[default]
    Video,
    Audio,
    Timeline,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportPreset {
    #[default]
    Custom,
    NvencHigh13M,
    X264Crf18High,
    FastDraft,
    PremiereXml,
}

impl ExportPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Custom => "Custom",
            Self::NvencHigh13M => "NVENC 13M High",
            Self::X264Crf18High => "x264 CRF 18 High",
            Self::FastDraft => "Fast Draft",
            Self::PremiereXml => "Premiere XML",
        }
    }

    pub const QUICK: [Self; 4] = [
        Self::NvencHigh13M,
        Self::X264Crf18High,
        Self::FastDraft,
        Self::PremiereXml,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Container {
    #[default]
    Mp4,
    Mov,
    Mkv,
}

impl Container {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4",
            Self::Mov => "MOV",
            Self::Mkv => "MKV",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Mkv => "mkv",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoCodec {
    Auto,
    #[default]
    H264,
    H264Nvenc,
    H264Amf,
    Hevc,
    HevcNvenc,
    HevcAmf,
    Av1,
    Vp9,
    ProRes,
}

impl VideoCodec {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (default)",
            Self::H264 => "H.264 (libx264)",
            Self::H264Nvenc => "H.264 NVENC (GPU)",
            Self::H264Amf => "H.264 AMF (AMD)",
            Self::Hevc => "HEVC (libx265)",
            Self::HevcNvenc => "HEVC NVENC (GPU)",
            Self::HevcAmf => "HEVC AMF (AMD)",
            Self::Av1 => "AV1 (SVT-AV1)",
            Self::Vp9 => "VP9",
            Self::ProRes => "ProRes (MOV/MKV)",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::H264 => "libx264",
            Self::H264Nvenc => "h264_nvenc",
            Self::H264Amf => "h264_amf",
            Self::Hevc => "libx265",
            Self::HevcNvenc => "hevc_nvenc",
            Self::HevcAmf => "hevc_amf",
            Self::Av1 => "libsvtav1",
            Self::Vp9 => "libvpx-vp9",
            Self::ProRes => "prores_ks",
        }
    }

    pub fn encoder(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            _ => Some(self.short()),
        }
    }

    pub fn supports_h264_profile(self) -> bool {
        matches!(
            self,
            Self::Auto | Self::H264 | Self::H264Nvenc | Self::H264Amf
        )
    }

    pub fn is_hardware(self) -> bool {
        matches!(
            self,
            Self::H264Nvenc | Self::H264Amf | Self::HevcNvenc | Self::HevcAmf
        )
    }

    pub const ALL: [Self; 10] = [
        Self::H264,
        Self::H264Nvenc,
        Self::H264Amf,
        Self::Hevc,
        Self::HevcNvenc,
        Self::HevcAmf,
        Self::Av1,
        Self::Vp9,
        Self::ProRes,
        Self::Auto,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RateControlMode {
    #[default]
    Crf,
    Bitrate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncoderSpeed {
    Auto,
    Ultrafast,
    Veryfast,
    Fast,
    #[default]
    Balanced,
    Slow,
    Slower,
    Veryslow,
}

impl EncoderSpeed {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Ultrafast => "Ultrafast",
            Self::Veryfast => "Veryfast",
            Self::Fast => "Fast",
            Self::Balanced => "Medium (balanced)",
            Self::Slow => "Slow (high quality)",
            Self::Slower => "Slower",
            Self::Veryslow => "Veryslow",
        }
    }

    pub fn cli(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Ultrafast => Some("ultrafast"),
            Self::Veryfast => Some("veryfast"),
            Self::Fast => Some("fast"),
            Self::Balanced => Some("medium"),
            Self::Slow => Some("slow"),
            Self::Slower => Some("slower"),
            Self::Veryslow => Some("veryslow"),
        }
    }

    pub const ALL: [Self; 8] = [
        Self::Auto,
        Self::Ultrafast,
        Self::Veryfast,
        Self::Fast,
        Self::Balanced,
        Self::Slow,
        Self::Slower,
        Self::Veryslow,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoProfile {
    #[default]
    Auto,
    High,
    Main,
    Baseline,
}

impl VideoProfile {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::High => "High",
            Self::Main => "Main",
            Self::Baseline => "Baseline",
        }
    }

    pub fn cli(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::High => Some("high"),
            Self::Main => Some("main"),
            Self::Baseline => Some("baseline"),
        }
    }

    pub const ALL: [Self; 4] = [Self::Auto, Self::High, Self::Main, Self::Baseline];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PixelFormat {
    #[default]
    Auto,
    Yuv420p,
    Yuv420p10le,
    Nv12,
}

impl PixelFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Yuv420p => "yuv420p (8-bit)",
            Self::Yuv420p10le => "yuv420p10le (10-bit)",
            Self::Nv12 => "nv12 (NVENC)",
        }
    }

    pub fn cli(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Yuv420p => Some("yuv420p"),
            Self::Yuv420p10le => Some("yuv420p10le"),
            Self::Nv12 => Some("nv12"),
        }
    }

    pub const ALL: [Self; 4] = [Self::Auto, Self::Yuv420p, Self::Yuv420p10le, Self::Nv12];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolutionPreset {
    #[default]
    Source,
    Uhd4k,
    Qhd1440,
    Fhd1080,
    Hd720,
    Vertical1080x1920,
}

impl ResolutionPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Source => "Source (unchanged)",
            Self::Uhd4k => "3840×2160 (4K)",
            Self::Qhd1440 => "2560×1440 (QHD)",
            Self::Fhd1080 => "1920×1080 (1080p)",
            Self::Hd720 => "1280×720 (720p)",
            Self::Vertical1080x1920 => "1080×1920 (Reels/Shorts)",
        }
    }

    pub fn cli(self) -> Option<&'static str> {
        match self {
            Self::Source => None,
            Self::Uhd4k => Some("3840,2160"),
            Self::Qhd1440 => Some("2560,1440"),
            Self::Fhd1080 => Some("1920,1080"),
            Self::Hd720 => Some("1280,720"),
            Self::Vertical1080x1920 => Some("1080,1920"),
        }
    }

    pub const ALL: [Self; 6] = [
        Self::Source,
        Self::Uhd4k,
        Self::Qhd1440,
        Self::Fhd1080,
        Self::Hd720,
        Self::Vertical1080x1920,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameRatePreset {
    #[default]
    Source,
    Fps23976,
    Fps24,
    Fps25,
    Fps2997,
    Fps30,
    Fps50,
    Fps60,
}

impl FrameRatePreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Source => "Source (unchanged)",
            Self::Fps23976 => "23.976 fps",
            Self::Fps24 => "24 fps",
            Self::Fps25 => "25 fps",
            Self::Fps2997 => "29.97 fps",
            Self::Fps30 => "30 fps",
            Self::Fps50 => "50 fps",
            Self::Fps60 => "60 fps",
        }
    }

    pub fn cli(self) -> Option<&'static str> {
        match self {
            Self::Source => None,
            Self::Fps23976 => Some("24000/1001"),
            Self::Fps24 => Some("24"),
            Self::Fps25 => Some("25"),
            Self::Fps2997 => Some("30000/1001"),
            Self::Fps30 => Some("30"),
            Self::Fps50 => Some("50"),
            Self::Fps60 => Some("60"),
        }
    }

    pub const ALL: [Self; 8] = [
        Self::Source,
        Self::Fps23976,
        Self::Fps24,
        Self::Fps25,
        Self::Fps2997,
        Self::Fps30,
        Self::Fps50,
        Self::Fps60,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioNorm {
    #[default]
    None,
    Ebu,
    Peak,
}

impl AudioNorm {
    pub fn cli(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Ebu => Some("ebu"),
            Self::Peak => Some("peak"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioBitrate {
    #[default]
    Auto,
    K128,
    K192,
    K256,
    K320,
}

impl AudioBitrate {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::K128 => "128k",
            Self::K192 => "192k",
            Self::K256 => "256k",
            Self::K320 => "320k",
        }
    }

    pub fn cli(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::K128 => Some("128k"),
            Self::K192 => Some("192k"),
            Self::K256 => Some("256k"),
            Self::K320 => Some("320k"),
        }
    }

    pub const ALL: [Self; 5] = [Self::Auto, Self::K128, Self::K192, Self::K256, Self::K320];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioCodec {
    #[default]
    Auto,
    Aac,
    Mp3,
    Opus,
    Flac,
    Pcm16,
    Pcm24,
}

impl AudioCodec {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Aac => "AAC (aac)",
            Self::Mp3 => "MP3 (libmp3lame)",
            Self::Opus => "Opus (libopus)",
            Self::Flac => "FLAC (flac)",
            Self::Pcm16 => "PCM 16-bit",
            Self::Pcm24 => "PCM 24-bit",
        }
    }

    pub fn cli(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Aac => Some("aac"),
            Self::Mp3 => Some("libmp3lame"),
            Self::Opus => Some("libopus"),
            Self::Flac => Some("flac"),
            Self::Pcm16 => Some("pcm_s16le"),
            Self::Pcm24 => Some("pcm_s24le"),
        }
    }

    pub const ALL: [Self; 7] = [
        Self::Auto,
        Self::Aac,
        Self::Mp3,
        Self::Opus,
        Self::Flac,
        Self::Pcm16,
        Self::Pcm24,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SampleRate {
    #[default]
    Source,
    Hz44100,
    Hz48000,
    Hz96000,
}

impl SampleRate {
    pub fn label(self) -> &'static str {
        match self {
            Self::Source => "Source",
            Self::Hz44100 => "44.1 kHz",
            Self::Hz48000 => "48 kHz",
            Self::Hz96000 => "96 kHz",
        }
    }

    pub fn cli(self) -> Option<&'static str> {
        match self {
            Self::Source => None,
            Self::Hz44100 => Some("44100"),
            Self::Hz48000 => Some("48000"),
            Self::Hz96000 => Some("96000"),
        }
    }

    pub const ALL: [Self; 4] = [Self::Source, Self::Hz44100, Self::Hz48000, Self::Hz96000];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioLayout {
    #[default]
    Source,
    Mono,
    Stereo,
    Surround51,
}

impl AudioLayout {
    pub fn label(self) -> &'static str {
        match self {
            Self::Source => "Source",
            Self::Mono => "Mono",
            Self::Stereo => "Stereo",
            Self::Surround51 => "5.1 Surround",
        }
    }

    pub fn cli(self) -> Option<&'static str> {
        match self {
            Self::Source => None,
            Self::Mono => Some("mono"),
            Self::Stereo => Some("stereo"),
            Self::Surround51 => Some("5.1"),
        }
    }

    pub const ALL: [Self; 4] = [Self::Source, Self::Mono, Self::Stereo, Self::Surround51];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioContainer {
    #[default]
    M4a,
    Mp3,
    Wav,
}

impl AudioContainer {
    pub fn label(self) -> &'static str {
        match self {
            Self::M4a => "M4A",
            Self::Mp3 => "MP3",
            Self::Wav => "WAV",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::M4a => "m4a",
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimelineFormat {
    #[default]
    Premiere,
    Resolve,
    FinalCutPro,
    Shotcut,
    Kdenlive,
    Edl,
    JsonV3,
    ClipSequence,
}

impl TimelineFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Premiere => "Premiere Pro",
            Self::Resolve => "DaVinci Resolve",
            Self::FinalCutPro => "Final Cut Pro",
            Self::Shotcut => "Shotcut",
            Self::Kdenlive => "Kdenlive",
            Self::Edl => "EDL",
            Self::JsonV3 => "JSON v3",
            Self::ClipSequence => "Clip sequence (individual files)",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::Premiere => "XML",
            Self::Resolve => "FCPXML",
            Self::FinalCutPro => "FCPXML",
            Self::Shotcut => "MLT",
            Self::Kdenlive => "KDENLIVE",
            Self::Edl => "EDL",
            Self::JsonV3 => "JSON",
            Self::ClipSequence => "CLIPS",
        }
    }

    pub fn cli(self) -> &'static str {
        match self {
            Self::Premiere => "premiere",
            Self::Resolve => "resolve",
            Self::FinalCutPro => "final-cut-pro",
            Self::Shotcut => "shotcut",
            Self::Kdenlive => "kdenlive",
            Self::Edl => "edl",
            Self::JsonV3 => "v3",
            Self::ClipSequence => "clip-sequence",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Premiere => "xml",
            Self::Resolve => "fcpxml",
            Self::FinalCutPro => "fcpxml",
            Self::Shotcut => "mlt",
            Self::Kdenlive => "kdenlive",
            Self::Edl => "edl",
            Self::JsonV3 => "v3",
            Self::ClipSequence => "mp4",
        }
    }

    pub const ALL: [Self; 8] = [
        Self::Premiere,
        Self::Resolve,
        Self::FinalCutPro,
        Self::Shotcut,
        Self::Kdenlive,
        Self::Edl,
        Self::JsonV3,
        Self::ClipSequence,
    ];
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportSettings {
    #[serde(default)]
    pub preset: ExportPreset,
    pub format: OutputFormat,
    pub container: Container,
    pub codec: VideoCodec,
    #[serde(default)]
    pub rate_control: RateControlMode,
    #[serde(default = "default_crf")]
    pub crf: f32,
    #[serde(default = "default_video_bitrate")]
    pub video_bitrate: String,
    pub speed: EncoderSpeed,
    #[serde(default)]
    pub video_profile: VideoProfile,
    #[serde(default)]
    pub pixel_format: PixelFormat,
    #[serde(default)]
    pub gop: u32,
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default)]
    pub resolution: ResolutionPreset,
    #[serde(default)]
    pub frame_rate: FrameRatePreset,
    #[serde(default)]
    pub background: String,
    #[serde(default)]
    pub audio_norm: AudioNorm,
    #[serde(default)]
    pub audio_bitrate: AudioBitrate,
    #[serde(default)]
    pub audio_codec: AudioCodec,
    #[serde(default)]
    pub sample_rate: SampleRate,
    #[serde(default)]
    pub audio_layout: AudioLayout,
    #[serde(default)]
    pub mix_audio_streams: bool,
    #[serde(default = "default_true")]
    pub faststart: bool,
    #[serde(default)]
    pub fragmented: bool,
    #[serde(default = "default_true")]
    pub chapters: bool,
    #[serde(default)]
    pub no_seek: bool,
    #[serde(default)]
    pub no_partial_lossless: bool,
    pub audio_container: AudioContainer,
    pub timeline_format: TimelineFormat,
    #[serde(skip)]
    pub output: Option<PathBuf>,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            preset: ExportPreset::Custom,
            format: OutputFormat::Video,
            container: Container::Mp4,
            codec: VideoCodec::H264,
            rate_control: RateControlMode::Crf,
            crf: 18.0,
            video_bitrate: "13M".to_owned(),
            speed: EncoderSpeed::Slow,
            video_profile: VideoProfile::High,
            pixel_format: PixelFormat::Auto,
            gop: 0,
            scale: 1.0,
            resolution: ResolutionPreset::Source,
            frame_rate: FrameRatePreset::Source,
            background: String::new(),
            audio_norm: AudioNorm::Ebu,
            audio_bitrate: AudioBitrate::K320,
            audio_codec: AudioCodec::Auto,
            sample_rate: SampleRate::Source,
            audio_layout: AudioLayout::Source,
            mix_audio_streams: false,
            faststart: true,
            fragmented: false,
            chapters: true,
            no_seek: false,
            no_partial_lossless: false,
            audio_container: AudioContainer::M4a,
            timeline_format: TimelineFormat::Premiere,
            output: None,
        }
    }
}

impl ExportSettings {
    pub fn sanitize(&mut self) {
        self.crf = sanitize_f32(self.crf, 18.0, 0.0, 51.0).round();
        self.scale = sanitize_f32(self.scale, 1.0, 0.1, 4.0);
        if self.gop > 600 {
            self.gop = 600;
        }
        self.video_bitrate = sanitize_bitrate_token(&self.video_bitrate, "13M");
        self.background = sanitize_hex_color(&self.background);
    }

    pub fn apply_preset(&mut self, preset: ExportPreset) {
        self.preset = preset;
        match preset {
            ExportPreset::NvencHigh13M => {
                self.format = OutputFormat::Video;
                self.container = Container::Mp4;
                self.codec = VideoCodec::H264Nvenc;
                self.rate_control = RateControlMode::Bitrate;
                self.video_bitrate = "13M".to_owned();
                self.speed = EncoderSpeed::Slow;
                self.video_profile = VideoProfile::High;
                self.audio_norm = AudioNorm::Ebu;
                self.audio_bitrate = AudioBitrate::K320;
            }
            ExportPreset::X264Crf18High => {
                self.format = OutputFormat::Video;
                self.container = Container::Mp4;
                self.codec = VideoCodec::H264;
                self.rate_control = RateControlMode::Crf;
                self.crf = 18.0;
                self.speed = EncoderSpeed::Slow;
                self.video_profile = VideoProfile::High;
                self.audio_norm = AudioNorm::Ebu;
                self.audio_bitrate = AudioBitrate::K320;
            }
            ExportPreset::FastDraft => {
                self.format = OutputFormat::Video;
                self.container = Container::Mp4;
                self.codec = VideoCodec::H264;
                self.rate_control = RateControlMode::Crf;
                self.crf = 23.0;
                self.speed = EncoderSpeed::Veryfast;
                self.video_profile = VideoProfile::Auto;
                self.audio_norm = AudioNorm::None;
                self.audio_bitrate = AudioBitrate::Auto;
            }
            ExportPreset::PremiereXml => {
                self.format = OutputFormat::Timeline;
                self.timeline_format = TimelineFormat::Premiere;
            }
            ExportPreset::Custom => {}
        }
    }

    pub fn extension(&self) -> &'static str {
        match self.format {
            OutputFormat::Video => self.container.ext(),
            OutputFormat::Audio => self.audio_container.ext(),
            OutputFormat::Timeline => match self.timeline_format {
                TimelineFormat::ClipSequence => self.container.ext(),
                other => other.ext(),
            },
        }
    }

    pub fn suffix(&self) -> &'static str {
        match self.format {
            OutputFormat::Timeline => "_timeline",
            _ => "_edited",
        }
    }

    pub fn is_multi_file_export(&self) -> bool {
        self.format == OutputFormat::Timeline
            && self.timeline_format == TimelineFormat::ClipSequence
    }

    pub fn format_name(&self) -> String {
        match self.format {
            OutputFormat::Video => format!("{} · {}", self.container.label(), self.codec.short()),
            OutputFormat::Audio => self.audio_container.label().to_owned(),
            OutputFormat::Timeline => {
                format!(
                    "{} · {}",
                    self.timeline_format.label(),
                    self.timeline_format.short()
                )
            }
        }
    }

    pub fn summary(&self, kept: f64) -> String {
        let len = if kept > 0.0 {
            util::format_duration(kept)
        } else {
            "full length".to_owned()
        };
        match self.format {
            OutputFormat::Video => {
                let rc = match self.rate_control {
                    RateControlMode::Crf => format!("CRF {:.0}", self.crf),
                    RateControlMode::Bitrate => {
                        format!("{}bps", sanitize_bitrate_token(&self.video_bitrate, "13M"))
                    }
                };
                let norm = self
                    .audio_norm
                    .cli()
                    .map(|n| format!(" · norm:{n}"))
                    .unwrap_or_default();
                format!(
                    "{} · {} · {rc}{norm} · {len}",
                    self.container.label(),
                    self.codec.short()
                )
            }
            OutputFormat::Audio => {
                let br = self
                    .audio_bitrate
                    .cli()
                    .map(|b| format!(" · {b}"))
                    .unwrap_or_default();
                format!("{}{br} · {len}", self.audio_container.label())
            }
            OutputFormat::Timeline => self.timeline_format.label().to_owned(),
        }
    }

    pub fn with_extension(&self, path: &Path) -> PathBuf {
        let mut out = path.to_path_buf();
        out.set_extension(self.extension());
        out
    }

    pub fn render_args(
        &self,
        edit: &EditSettings,
        has_video: bool,
        has_audio: bool,
    ) -> Result<Vec<String>, String> {
        let mut args = edit.render_args();

        // Global timeline geometry / rate options apply to both rendered media & timelines.
        if let Some(res) = self.resolution.cli() {
            args.push("-res".to_owned());
            args.push(res.to_owned());
        }
        if let Some(fps) = self.frame_rate.cli() {
            args.push("-fps".to_owned());
            args.push(fps.to_owned());
        }
        if let Some(sr) = self.sample_rate.cli() {
            args.push("-ar".to_owned());
            args.push(sr.to_owned());
        }

        match self.format {
            OutputFormat::Video => {
                if !edit.keep_video {
                    return Err("Video export needs 'Include video' enabled.".to_owned());
                }
                if !has_video {
                    return Err(
                        "This source clip has no video stream. Switch Export Format to Audio."
                            .to_owned(),
                    );
                }
                if self.codec == VideoCodec::ProRes && self.container == Container::Mp4 {
                    return Err("ProRes requires MOV or MKV container (not MP4).".to_owned());
                }

                if let Some(enc) = self.codec.encoder() {
                    args.push("--video-codec".to_owned());
                    args.push(enc.to_owned());
                }
                match self.rate_control {
                    RateControlMode::Crf => {
                        args.push("-crf".to_owned());
                        args.push(format!("{:.0}", self.crf.clamp(0.0, 51.0).round()));
                    }
                    RateControlMode::Bitrate => {
                        args.push("--video-bitrate".to_owned());
                        args.push(sanitize_bitrate_token(&self.video_bitrate, "13M"));
                    }
                }
                if let Some(preset) = self.speed.cli() {
                    args.push("--preset".to_owned());
                    args.push(preset.to_owned());
                }
                if self.codec.supports_h264_profile() {
                    if let Some(prof) = self.video_profile.cli() {
                        args.push("-vprofile".to_owned());
                        args.push(prof.to_owned());
                    }
                }
                if let Some(pix) = self.pixel_format.cli() {
                    args.push("--pix-fmt".to_owned());
                    args.push(pix.to_owned());
                }
                if self.gop > 0 {
                    args.push("-g".to_owned());
                    args.push(self.gop.to_string());
                }
                if (self.scale - 1.0).abs() > 0.01 {
                    args.push("--scale".to_owned());
                    args.push(format!("{:.2}", self.scale.clamp(0.1, 4.0)));
                }
                let bg = sanitize_hex_color(&self.background);
                if !bg.is_empty() {
                    args.push("-bg".to_owned());
                    args.push(bg);
                }

                self.push_audio_render_args(&mut args, edit.keep_audio && has_audio);
                self.push_container_engine_args(&mut args, true);
            }
            OutputFormat::Audio => {
                if !edit.keep_audio {
                    return Err("Audio export needs 'Include audio' enabled.".to_owned());
                }
                if !has_audio {
                    return Err("This source clip has no audio stream.".to_owned());
                }
                if !args.iter().any(|a| a == "-vn") {
                    args.push("-vn".to_owned());
                }
                self.push_audio_render_args(&mut args, true);
                self.push_container_engine_args(&mut args, false);
            }
            OutputFormat::Timeline => {
                args.retain(|arg| arg != "-an" && arg != "-vn" && arg != "-sn" && arg != "-dn");
                args.push("--export".to_owned());
                args.push(self.timeline_format.cli().to_owned());
            }
        }

        args.push("--no-open".to_owned());
        args.push("--progress".to_owned());
        args.push("machine".to_owned());
        Ok(args)
    }

    fn push_audio_render_args(&self, args: &mut Vec<String>, include_audio: bool) {
        if !include_audio {
            return;
        }
        if let Some(codec) = self.audio_codec.cli() {
            args.push("-c:a".to_owned());
            args.push(codec.to_owned());
        }
        if let Some(br) = self.audio_bitrate.cli() {
            args.push("--audio-bitrate".to_owned());
            args.push(br.to_owned());
        }
        if let Some(layout) = self.audio_layout.cli() {
            args.push("--audio-layout".to_owned());
            args.push(layout.to_owned());
        }
        if self.mix_audio_streams {
            args.push("--mix-audio-streams".to_owned());
        }
        if let Some(norm) = self.audio_norm.cli() {
            args.push("--audio-normalize".to_owned());
            args.push(norm.to_owned());
        }
    }

    fn push_container_engine_args(&self, args: &mut Vec<String>, is_video: bool) {
        if is_video {
            if !self.faststart {
                args.push("--no-faststart".to_owned());
            }
            if self.fragmented {
                args.push("--fragmented".to_owned());
            }
            if self.no_seek {
                args.push("--no-seek".to_owned());
            }
            if self.no_partial_lossless {
                args.push("--no-partial-lossless".to_owned());
            }
        }
        if !self.chapters {
            args.push("--no-chapters".to_owned());
        }
    }
}

fn sanitize_f32(value: f32, default: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

pub fn format_clean_percent(value: f32) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < 0.05 {
        format!("{:.0}", rounded)
    } else {
        format!("{rounded:.1}")
    }
}

pub fn format_clean_secs(value: f32) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    let two = format!("{rounded:.2}");
    let trimmed = two.trim_end_matches('0').trim_end_matches('.');
    format!("{trimmed}s")
}

/// Sanitize user-entered text destined for CLI expressions (strips control chars,
/// newlines, quotes, and caps length).
pub fn sanitize_cli_fragment(raw: &str, max_len: usize) -> String {
    util::sanitize_display_text(raw)
        .chars()
        .filter(|&c| c != '\n' && c != '\r' && c != '\0')
        .take(max_len)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub fn sanitize_time_token(raw: &str) -> String {
    util::sanitize_display_text(raw)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':'))
        .take(24)
        .collect()
}

pub fn sanitize_bitrate_token(raw: &str, default: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 10 {
        return default.to_owned();
    }
    let (digits, suffix) = match trimmed.chars().last() {
        Some(c @ ('k' | 'K' | 'm' | 'M')) => (&trimmed[..trimmed.len() - 1], Some(c)),
        _ => (trimmed, None),
    };
    if digits.is_empty()
        || !digits.chars().all(|c| c.is_ascii_digit())
        || !digits.chars().any(|c| c != '0')
    {
        return default.to_owned();
    }
    match suffix {
        Some(c) => format!("{digits}{c}"),
        None => digits.to_owned(),
    }
}

pub fn sanitize_hex_color(raw: &str) -> String {
    let hex: String = raw
        .trim()
        .trim_start_matches('#')
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(6)
        .collect();
    if hex.len() == 6 {
        format!("#{hex}")
    } else {
        String::new()
    }
}

pub fn format_time_token(secs: f64) -> String {
    let s = secs.max(0.0);
    let rounded = (s * 100.0).round() / 100.0;
    let formatted = format!("{rounded:.2}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    format!("{trimmed}s")
}

pub fn parse_time_token(raw: &str) -> Option<f64> {
    let clean = raw.trim();
    if clean.is_empty() {
        return None;
    }
    if let Some(secs_str) = clean.strip_suffix('s').or_else(|| clean.strip_suffix('S')) {
        let v: f64 = secs_str.trim().parse().ok()?;
        return v.is_finite().then_some(v.max(0.0));
    }
    if clean.contains(':') {
        let parts: Vec<&str> = clean.split(':').collect();
        match parts.len() {
            2 => {
                let m: f64 = parts[0].trim().parse().ok()?;
                let s: f64 = parts[1].trim().parse().ok()?;
                let total = m * 60.0 + s;
                return total.is_finite().then_some(total.max(0.0));
            }
            3 => {
                let h: f64 = parts[0].trim().parse().ok()?;
                let m: f64 = parts[1].trim().parse().ok()?;
                let s: f64 = parts[2].trim().parse().ok()?;
                let total = h * 3600.0 + m * 60.0 + s;
                return total.is_finite().then_some(total.max(0.0));
            }
            _ => return None,
        }
    }
    let v: f64 = clean.parse().ok()?;
    v.is_finite().then_some(v.max(0.0))
}
