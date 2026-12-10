use std::path::PathBuf;

use crate::util;

#[derive(Clone, Debug, Default)]
pub struct MediaMeta {
    pub duration: f64,
    pub fps: f64,
    pub width: u32,
    pub height: u32,
    pub video_codec: String,
    pub pixel_format: String,
    pub audio_codec: String,
    pub audio_layout: String,
    pub sample_rate: u32,
    pub bitrate: u64,
    pub size_bytes: u64,
    pub has_audio: bool,
    pub has_video: bool,
}

impl MediaMeta {
    pub fn resolution(&self) -> String {
        if self.width > 0 && self.height > 0 {
            format!("{}×{}", self.width, self.height)
        } else {
            "—".to_owned()
        }
    }

    pub fn fps_label(&self) -> String {
        if self.fps > 0.0 {
            if (self.fps - self.fps.round()).abs() < 0.01 {
                format!("{:.0} fps", self.fps)
            } else {
                format!("{:.2} fps", self.fps)
            }
        } else {
            "—".to_owned()
        }
    }

    pub fn size_label(&self) -> String {
        let bytes = self.size_bytes;
        if bytes == 0 {
            return "—".to_owned();
        }
        let mb = bytes as f64 / 1_000_000.0;
        if mb >= 1000.0 {
            format!("{:.2} GB", mb / 1000.0)
        } else {
            format!("{:.1} MB", mb)
        }
    }

    pub fn is_audio_only(&self) -> bool {
        !self.has_video && self.has_audio
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SegmentKind {
    #[default]
    Keep,
    Muted,
    Speed(f64),
}

impl SegmentKind {
    pub fn badge(self) -> Option<String> {
        match self {
            Self::Keep => None,
            Self::Muted => Some("MUTED".to_owned()),
            Self::Speed(rate) => Some(format!("{rate:.1}×")),
        }
    }

    pub fn approx_eq(self, other: Self) -> bool {
        match (self, other) {
            (Self::Keep, Self::Keep) | (Self::Muted, Self::Muted) => true,
            (Self::Speed(a), Self::Speed(b)) => (a - b).abs() < 0.01,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Segment {
    /// Source start in seconds.
    pub start: f64,
    /// Source end in seconds (exclusive).
    pub end: f64,
    /// Action applied to this segment (normal keep, muted `volume:0`, or speed factor).
    pub kind: SegmentKind,
}

impl Segment {
    pub fn source_duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    pub fn output_duration(&self) -> f64 {
        let dur = self.source_duration();
        match self.kind {
            SegmentKind::Speed(rate) if rate.is_finite() && rate > 0.05 => dur / rate,
            _ => dur,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TimelineSlice {
    pub index: usize,
    pub start: f64,
    pub end: f64,
    pub removed: bool,
    pub kind: SegmentKind,
}

impl TimelineSlice {
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
}

#[derive(Clone, Debug, Default)]
pub struct AnalysisStats {
    /// Output duration in seconds (accounting for cuts and speed changes).
    pub kept: f64,
    /// Time removed or compressed from the original duration.
    pub removed: f64,
    pub clips: usize,
    pub percent_removed: f32,
    pub fps: f64,
}

pub struct MediaItem {
    pub id: u64,
    pub path: PathBuf,
    pub name: String,
    pub meta: Option<MediaMeta>,
    pub probe_error: Option<String>,
    pub segments: Vec<Segment>,
    pub levels: Vec<f32>,
    pub analysis_key: Option<String>,
    pub analyzing: bool,
    pub analysis_error: Option<String>,
    pub stats: Option<AnalysisStats>,
    /// Prevents an automatic analysis loop when probing fails or the cut map
    /// comes back empty for the current settings.
    pub auto_analysis_attempted: bool,
}

impl MediaItem {
    pub fn new(id: u64, path: PathBuf) -> Self {
        let name = util::file_name_or_default(&path);
        Self {
            id,
            path,
            name,
            meta: None,
            probe_error: None,
            segments: Vec::new(),
            levels: Vec::new(),
            analysis_key: None,
            analyzing: false,
            analysis_error: None,
            stats: None,
            auto_analysis_attempted: false,
        }
    }

    pub fn duration(&self) -> f64 {
        self.meta.as_ref().map(|m| m.duration).unwrap_or(0.0)
    }

    pub fn fps(&self) -> f64 {
        self.stats
            .as_ref()
            .map(|s| s.fps)
            .or_else(|| self.meta.as_ref().map(|m| m.fps))
            .filter(|f| f.is_finite() && *f > 1.0)
            .unwrap_or(30.0)
    }

    pub fn is_audio_only(&self) -> bool {
        if let Some(meta) = &self.meta {
            return meta.is_audio_only();
        }
        matches!(
            self.path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_lowercase()
                .as_str(),
            "wav" | "mp3" | "m4a" | "aac" | "flac" | "ogg" | "opus"
        )
    }

    pub fn extension(&self) -> String {
        self.path
            .extension()
            .map(|e| util::sanitize_display_text(&e.to_string_lossy()).to_uppercase())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| "MEDIA".to_owned())
    }

    pub fn meta_line(&self) -> String {
        if let Some(meta) = &self.meta {
            format!(
                "{} · {} · {}",
                util::format_duration(meta.duration),
                meta.resolution(),
                meta.fps_label()
            )
        } else if let Some(error) = &self.probe_error {
            error.clone()
        } else {
            "Reading media…".to_owned()
        }
    }

    pub fn has_analysis(&self) -> bool {
        self.analysis_key.is_some() && !self.segments.is_empty()
    }

    pub fn removed_ranges(&self) -> Vec<(f64, f64)> {
        let duration = self.duration();
        if self.segments.is_empty() || duration <= 0.0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut cursor = 0.0;
        for segment in &self.segments {
            let start = segment.start.clamp(0.0, duration);
            let end = segment.end.clamp(0.0, duration);
            if start > cursor + 0.001 {
                out.push((cursor, start));
            }
            cursor = cursor.max(end);
        }
        if cursor < duration - 0.001 {
            out.push((cursor, duration));
        }
        out
    }

    /// Chronological list of all kept/modified clips and removed cut ranges,
    /// used by the FCP-style Timeline Index and cut-boundary navigation.
    pub fn timeline_slices(&self) -> Vec<TimelineSlice> {
        let duration = self.duration();
        if duration <= 0.0 {
            return Vec::new();
        }
        if self.segments.is_empty() {
            return vec![TimelineSlice {
                index: 1,
                start: 0.0,
                end: duration,
                removed: false,
                kind: SegmentKind::Keep,
            }];
        }

        let mut slices = Vec::new();
        let mut cursor = 0.0;
        let mut clip_num = 1usize;

        for segment in &self.segments {
            let start = segment.start.clamp(0.0, duration);
            let end = segment.end.clamp(0.0, duration);
            if start > cursor + 0.001 {
                slices.push(TimelineSlice {
                    index: 0,
                    start: cursor,
                    end: start,
                    removed: true,
                    kind: SegmentKind::Keep,
                });
            }
            if end > start + 0.001 {
                slices.push(TimelineSlice {
                    index: clip_num,
                    start,
                    end,
                    removed: false,
                    kind: segment.kind,
                });
                clip_num += 1;
            }
            cursor = cursor.max(end);
        }

        if cursor < duration - 0.001 {
            slices.push(TimelineSlice {
                index: 0,
                start: cursor,
                end: duration,
                removed: true,
                kind: SegmentKind::Keep,
            });
        }
        slices
    }

    /// Returns `(slice_number_if_kept, Option<SegmentKind>)` at playhead `t`.
    /// `None` means `t` is currently inside a removed silence/cut range.
    pub fn status_at(&self, t: f64) -> Option<(usize, SegmentKind)> {
        for (i, seg) in self.segments.iter().enumerate() {
            if t >= seg.start - 0.0005 && t <= seg.end + 0.0005 {
                return Some((i + 1, seg.kind));
            }
        }
        None
    }

    /// Snap points (clip starts & ends) sorted in ascending order.
    pub fn cut_boundaries(&self) -> Vec<f64> {
        let dur = self.duration();
        let mut points = vec![0.0];
        for seg in &self.segments {
            if seg.start > 0.001 && seg.start < dur - 0.001 {
                points.push(seg.start);
            }
            if seg.end > 0.001 && seg.end < dur - 0.001 {
                points.push(seg.end);
            }
        }
        if dur > 0.0 {
            points.push(dur);
        }
        points.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        points.dedup_by(|a, b| (*a - *b).abs() < 0.002);
        points
    }

    pub fn next_boundary(&self, playhead: f64) -> Option<f64> {
        self.cut_boundaries()
            .into_iter()
            .find(|&p| p > playhead + 0.015)
    }

    pub fn prev_boundary(&self, playhead: f64) -> Option<f64> {
        self.cut_boundaries()
            .into_iter()
            .rev()
            .find(|&p| p < playhead - 0.015)
    }
}
