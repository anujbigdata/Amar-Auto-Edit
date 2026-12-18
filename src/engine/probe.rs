use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::SyncSender;
use std::time::Duration;

use serde_json::Value;

use crate::engine::{readable_error, run_bounded};
use crate::model::MediaMeta;
use crate::util;

/// Auto-Editor's info JSON is a few KiB even for complex containers. Reject
/// anything far larger instead of parsing attacker/engine-controlled blobs.
const MAX_INFO_JSON_BYTES: usize = 1024 * 1024;
const MAX_INFO_FIELD_CHARS: usize = 96;
const MAX_RATE_TEXT_CHARS: usize = 64;

#[derive(Debug)]
pub enum ProbeMsg {
    Done { id: u64, meta: MediaMeta },
    Failed { id: u64, error: String },
}

pub fn probe_async(
    exe: PathBuf,
    id: u64,
    path: PathBuf,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    tx: SyncSender<ProbeMsg>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let message = match probe(&exe, &path, &cancel) {
            Ok(meta) => ProbeMsg::Done { id, meta },
            Err(error) => ProbeMsg::Failed { id, error },
        };
        let _ = tx.send(message);
    })
}

fn probe(
    exe: &Path,
    path: &Path,
    cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<MediaMeta, String> {
    let abs_path = util::resolve_abs_path(path)?;
    let mut cmd = Command::new(exe);
    cmd.arg("info").arg(&abs_path).arg("--json");
    let output = run_bounded(&mut cmd, Duration::from_secs(45), Some(cancel))
        .map_err(|e| format!("Could not run the media probe: {e}"))?;

    if !output.success {
        return Err(readable_error(&output.stderr));
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let mut meta = parse_info(&text)?;
    meta.size_bytes = std::fs::metadata(&abs_path).map(|m| m.len()).unwrap_or(0);
    Ok(meta)
}

pub fn parse_info(text: &str) -> Result<MediaMeta, String> {
    if text.len() > MAX_INFO_JSON_BYTES {
        return Err("The info command returned an unexpectedly large document.".to_owned());
    }
    let root: Value = serde_json::from_str(text).map_err(|e| format!("Invalid info JSON: {e}"))?;
    let object = root
        .as_object()
        .ok_or_else(|| "The info command returned no object.".to_owned())?;
    let media = object
        .values()
        .find(|value| value.get("type").and_then(Value::as_str) == Some("media"))
        .ok_or_else(|| "The file does not look like a supported media file.".to_owned())?;

    let video = media
        .get("video")
        .and_then(Value::as_array)
        .and_then(|v| v.first());
    let audio = media
        .get("audio")
        .and_then(Value::as_array)
        .and_then(|v| v.first());
    let container = media.get("container");

    let duration = container
        .and_then(|c| c.get("duration"))
        .and_then(Value::as_f64)
        .or_else(|| {
            video
                .and_then(|v| v.get("duration"))
                .and_then(Value::as_f64)
        })
        .or_else(|| {
            audio
                .and_then(|a| a.get("duration"))
                .and_then(Value::as_f64)
        })
        .filter(|d| d.is_finite() && *d >= 0.0)
        .unwrap_or(0.0);

    let resolution = video
        .and_then(|v| v.get("resolution"))
        .and_then(Value::as_array);
    let width = resolution
        .and_then(|r| r.first())
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    let height = resolution
        .and_then(|r| r.get(1))
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);

    let fps = video
        .and_then(|v| v.get("fps"))
        .map(parse_rate)
        .filter(|f| f.is_finite() && *f > 0.0)
        .unwrap_or(0.0);

    Ok(MediaMeta {
        duration,
        fps,
        width,
        height,
        video_codec: clean_field(video.and_then(|v| v.get("codec"))),
        pixel_format: clean_field(video.and_then(|v| v.get("pix_fmt"))),
        audio_codec: clean_field(audio.and_then(|a| a.get("codec"))),
        audio_layout: clean_field(audio.and_then(|a| a.get("layout"))),
        sample_rate: audio
            .and_then(|a| a.get("samplerate"))
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0),
        bitrate: container
            .and_then(|c| c.get("bitrate"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        size_bytes: 0,
        has_audio: audio.is_some(),
        has_video: video.is_some(),
    })
}

fn clean_field(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .map(|text| {
            util::sanitize_display_text(text)
                .chars()
                .take(MAX_INFO_FIELD_CHARS)
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_rate(value: &Value) -> f64 {
    if let Some(number) = value.as_f64() {
        return if number.is_finite() && number > 0.0 {
            number
        } else {
            0.0
        };
    }
    if let Some(text) = value.as_str() {
        if text.len() > MAX_RATE_TEXT_CHARS {
            return 0.0;
        }
        if let Some((a, b)) = text.split_once('/') {
            if let (Ok(a), Ok(b)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
                if a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0 {
                    let rate = a / b;
                    if rate.is_finite() && rate > 0.0 {
                        return rate;
                    }
                }
            }
        }
        if let Ok(number) = text.trim().parse::<f64>() {
            if number.is_finite() && number > 0.0 {
                return number;
            }
        }
    }
    0.0
}
