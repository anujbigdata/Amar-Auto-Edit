use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::engine::probe::parse_rate;
use crate::engine::{readable_error, run_bounded};
use crate::model::{AnalysisStats, Segment, SegmentKind};
use crate::util::{self, TempDirGuard};

#[derive(Debug)]
pub struct AnalysisResult {
    pub segments: Vec<Segment>,
    pub levels: Vec<f32>,
    pub stats: AnalysisStats,
    pub key: String,
}

#[derive(Debug)]
pub enum AnalysisMsg {
    Done { id: u64, result: AnalysisResult },
    Failed { id: u64, error: String },
}

pub struct AnalysisRequest {
    pub exe: PathBuf,
    pub id: u64,
    pub path: PathBuf,
    pub duration: f64,
    pub edit_args: Vec<String>,
    pub key: String,
    pub cancel: Arc<AtomicBool>,
}

pub fn analyze_async(req: AnalysisRequest, tx: Sender<AnalysisMsg>) {
    std::thread::spawn(move || {
        match analyze(
            &req.exe,
            &req.path,
            req.duration,
            &req.edit_args,
            req.key,
            &req.cancel,
        ) {
            Ok(result) => {
                let _ = tx.send(AnalysisMsg::Done { id: req.id, result });
            }
            Err(error) => {
                let _ = tx.send(AnalysisMsg::Failed { id: req.id, error });
            }
        }
    });
}

fn analyze(
    exe: &Path,
    path: &Path,
    duration: f64,
    edit_args: &[String],
    key: String,
    cancel: &Arc<AtomicBool>,
) -> Result<AnalysisResult, String> {
    let abs_path = util::resolve_abs_path(path);
    let temp_dir = TempDirGuard::create("analysis")?;
    let base = temp_dir.path().join("timeline");

    let mut cmd = Command::new(exe);
    cmd.arg(&abs_path)
        .args(edit_args)
        .arg("--export")
        .arg("v3")
        .arg("-o")
        .arg(&base)
        .arg("--no-open");

    let output = run_bounded(&mut cmd, Duration::from_secs(600), Some(cancel))
        .map_err(|e| format!("Could not run cut analysis: {e}"))?;
    if !output.success {
        return Err(readable_error(&output.stderr));
    }

    let timeline_path = base.with_extension("v3");
    let text = std::fs::read_to_string(&timeline_path)
        .map_err(|e| format!("Could not read the cut analysis: {e}"))?;
    let parsed = parse_v3(&text, duration)?;

    let levels = run_levels(exe, &abs_path, cancel).unwrap_or_default();

    let kept_output: f64 = parsed
        .segments
        .iter()
        .filter(|s| s.kind != SegmentKind::Muted)
        .map(Segment::output_duration)
        .sum();
    let total = duration.max(parsed.segments.last().map(|s| s.end).unwrap_or(0.0));
    let removed = (total - kept_output).max(0.0);
    let active_clips = parsed
        .segments
        .iter()
        .filter(|s| s.kind != SegmentKind::Muted)
        .count();

    let stats = AnalysisStats {
        kept: kept_output,
        removed,
        clips: active_clips,
        percent_removed: if total > 0.0 {
            (removed / total * 100.0) as f32
        } else {
            0.0
        },
        fps: parsed.fps,
    };

    Ok(AnalysisResult {
        segments: parsed.segments,
        levels,
        stats,
        key,
    })
}

pub struct ParsedTimeline {
    pub segments: Vec<Segment>,
    pub fps: f64,
}

#[derive(Deserialize)]
struct V3Timeline {
    timebase: String,
    #[serde(default)]
    v: Vec<Vec<V3Clip>>,
    #[serde(default)]
    a: Vec<Vec<V3Clip>>,
}

#[derive(Deserialize)]
struct V3Clip {
    #[allow(dead_code)]
    start: f64,
    dur: f64,
    /// Source frame offset scaled by `1 / speed` when a `speed:*` effect is active.
    offset: f64,
    #[serde(default)]
    effects: Vec<String>,
}

/// Parse Auto-Editor v3 timeline JSON into source-time segments, accurately
/// scaling `offset` and `dur` by any `speed:<rate>` effect and preserving
/// `volume:0` muted regions.
pub fn parse_v3(text: &str, duration: f64) -> Result<ParsedTimeline, String> {
    let timeline: V3Timeline =
        serde_json::from_str(text).map_err(|e| format!("Invalid timeline JSON: {e}"))?;
    let fps = {
        let parsed = parse_rate(&Value::String(timeline.timebase.clone()));
        if parsed.is_finite() && parsed > 1.0 {
            parsed
        } else {
            30.0
        }
    };

    let clips = timeline
        .v
        .first()
        .filter(|track| !track.is_empty())
        .or_else(|| timeline.a.first().filter(|track| !track.is_empty()));

    let max_dur = if duration.is_finite() && duration > 0.0 {
        duration
    } else {
        f64::MAX
    };

    let mut segments = Vec::new();
    if let Some(clips) = clips {
        for clip in clips {
            if !clip.offset.is_finite() || !clip.dur.is_finite() || clip.dur <= 0.0 {
                continue;
            }
            let (kind, speed_scale) = parse_clip_effects(&clip.effects);
            let start = (clip.offset * speed_scale) / fps;
            let end = ((clip.offset + clip.dur) * speed_scale) / fps;
            if !start.is_finite() || !end.is_finite() || end <= 0.0 {
                continue;
            }
            let start = start.clamp(0.0, max_dur);
            let end = end.clamp(0.0, max_dur);
            if end > start + 0.001 {
                segments.push(Segment { start, end, kind });
            }
        }
    }

    segments.sort_by(|a, b| {
        a.start
            .partial_cmp(&b.start)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut merged: Vec<Segment> = Vec::new();
    for segment in segments {
        if let Some(last) = merged.last_mut() {
            if segment.start <= last.end + 0.002 && last.kind.approx_eq(segment.kind) {
                last.end = last.end.max(segment.end);
                continue;
            }
        }
        merged.push(segment);
    }

    Ok(ParsedTimeline {
        segments: merged,
        fps,
    })
}

fn parse_clip_effects(effects: &[String]) -> (SegmentKind, f64) {
    let mut speed_scale = 1.0f64;
    let mut muted = false;

    for eff in effects {
        let lower = eff.trim().to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("speed:") {
            if let Ok(rate) = rest.trim().parse::<f64>() {
                if rate.is_finite() && rate > 0.05 && rate < 100.0 {
                    speed_scale = rate;
                }
            }
        } else if let Some(rest) = lower.strip_prefix("volume:") {
            if let Ok(vol) = rest.trim().parse::<f64>() {
                if vol.is_finite() && vol <= 0.001 {
                    muted = true;
                }
            }
        }
    }

    if muted {
        (SegmentKind::Muted, speed_scale)
    } else if (speed_scale - 1.0).abs() > 0.01 {
        (SegmentKind::Speed(speed_scale), speed_scale)
    } else {
        (SegmentKind::Keep, 1.0)
    }
}

fn run_levels(exe: &Path, path: &Path, cancel: &Arc<AtomicBool>) -> Result<Vec<f32>, String> {
    let mut cmd = Command::new(exe);
    cmd.arg("levels").arg(path).arg("--display").arg("d16");
    let output = run_bounded(&mut cmd, Duration::from_secs(90), Some(cancel))?;
    if !output.success {
        return Err(readable_error(&output.stderr));
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let mut levels = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('@') {
            continue;
        }
        for token in line.split(|c: char| c.is_whitespace() || c == ',') {
            if token.is_empty() {
                continue;
            }
            if let Ok(value) = token.parse::<f32>() {
                if !value.is_finite() {
                    continue;
                }
                let normalized = if value.abs() > 1.5 {
                    (value.abs() / 32768.0).clamp(0.0, 1.0)
                } else {
                    value.abs().clamp(0.0, 1.0)
                };
                levels.push(normalized);
            }
        }
    }
    Ok(levels)
}
