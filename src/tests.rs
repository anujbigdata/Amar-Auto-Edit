use std::path::PathBuf;

use crate::engine::analysis::{parse_levels_text, parse_v3};
use crate::engine::job::{parse_line, JobEvent};
use crate::engine::probe::{parse_info, parse_rate};
use crate::model::settings::parse_time_token;
use crate::model::{
    AudioBitrate, AudioCodec, AudioLayout, AudioNorm, Container, CustomExportPreset,
    DetectionMethod, EditSettings,
    ExportPreset, ExportSettings, FrameRatePreset, InactiveAction, MarkerColor, MediaItem,
    OutputFormat, PersistedState, PixelFormat, Preset, ResolutionPreset, SampleRate, Segment,
    SegmentKind, SpeedRange, TimeSpan, TimelineMarker, TransitionKind, VideoCodec,
};
use crate::state::{compute_preview_step, resolve_batch_output};
use crate::util::{self, TempDirGuard};

#[test]
fn terminal_sanitizer_strips_csi_osc_controls_and_bidi() {
    let raw = "\u{1b}[96mcodec\u{1b}[0m \u{1b}]0;spoof-title\u{07}ok\u{202E}evil\r\n\x01";
    let clean = util::sanitize_terminal_text(raw);
    assert_eq!(clean, "codec okevil");
}

#[test]
fn terminal_sanitizer_handles_c1_strings_and_unicode_format_chars() {
    let raw = "a\u{009b}31mb\u{009d}0;title\u{009c}c\u{1b}Ppayload\u{1b}\\d\u{FEFF}\u{E0001}e\u{00AD}\n\tg";
    assert_eq!(util::sanitize_terminal_text(raw), "abcde g");
    assert_eq!(util::sanitize_terminal_text("before\u{1b}]unterminated"), "before");

    let path = std::path::Path::new("evil\u{202E}clip\u{1b}[31m.mp4");
    let clean = util::sanitize_path_text(path);
    assert!(!clean.contains('\u{202E}'));
    assert!(!clean.contains('\u{1b}'));
    assert!(clean.contains("clip"));

    let item = MediaItem::new(1, PathBuf::from("evil\u{202E}clip\u{1b}[31m.mp4"));
    assert_eq!(item.name, "evilclip[31m.mp4");
}

#[test]
fn open_and_reveal_helpers_reject_missing_network_and_nonfile_targets() {
    let dir = TempDirGuard::create("shell").expect("temp dir");
    let missing = dir.path().join("missing.mp4");
    assert!(util::open_file(&missing).is_err());
    assert!(util::reveal_in_explorer(&missing).is_err());
    assert!(util::open_file(std::path::Path::new(r"\\server\share\clip.mp4")).is_err());
    assert!(util::reveal_in_explorer(std::path::Path::new(r"\\server\share\clip.mp4")).is_err());
    assert!(util::reveal_in_explorer(dir.path()).is_err());
}

#[test]
fn shell_helpers_reject_reparse_targets() {
    let dir = TempDirGuard::create("shell-reparse").expect("temp dir");
    let target = dir.path().join("target");
    std::fs::create_dir(&target).expect("create target");
    let link = dir.path().join("link");
    if !create_junction(&link, &target) {
        return;
    }
    let open_err = util::open_file(&link).expect_err("junction must be rejected");
    assert!(
        open_err.contains("symbolic link") || open_err.contains("reparse"),
        "unexpected error: {open_err}"
    );
    let reveal_err = util::reveal_in_explorer(&link).expect_err("junction must be rejected");
    assert!(
        reveal_err.contains("symbolic link") || reveal_err.contains("reparse"),
        "unexpected error: {reveal_err}"
    );
    let _ = std::fs::remove_dir(&link);
}

#[test]
fn unique_output_path_respects_reserved_queue_paths() {
    let base = PathBuf::from(r"C:\nonexistent_amar_test_dir\clip_edited.mp4");
    let first = util::unique_output_path(&base, &[]).expect("first output path");
    assert_eq!(first, base);

    let reserved = vec![first.clone()];
    let second = util::unique_output_path(&base, &reserved).expect("second output path");
    assert_ne!(second, first);
    assert!(second.to_string_lossy().contains("clip_edited (2).mp4"));

    // Windows case-insensitivity check.
    let upper_reserved = vec![PathBuf::from(
        r"C:\NONEXISTENT_AMAR_TEST_DIR\CLIP_EDITED.MP4",
    )];
    let third = util::unique_output_path(&base, &upper_reserved).expect("third output path");
    assert_ne!(third, first);
}

#[test]
fn temp_dir_guard_creates_and_cleans_up_on_drop() {
    let path_copy = {
        let guard = TempDirGuard::create("unit-test").expect("create temp dir");
        assert!(guard.path().is_dir());
        guard.path().to_path_buf()
    };
    assert!(!path_copy.exists());
}

#[test]
fn inactive_mute_uses_verified_volume_zero_action() {
    assert_eq!(InactiveAction::Mute.cli(), "volume:0");
}

#[test]
fn edit_default_matches_podcast_preset_and_sanitizes_nan() {
    let def = EditSettings::default();
    let mut pod = EditSettings::default();
    pod.apply_preset(Preset::Podcast);
    assert_eq!(def.smooth_min_cut, pod.smooth_min_cut);
    assert_eq!(def.smooth_min_clip, pod.smooth_min_clip);
    assert_eq!(def.audio_threshold, pod.audio_threshold);

    let mut dirty = EditSettings {
        audio_threshold: f32::NAN,
        motion_threshold: f32::INFINITY,
        margin_before: -5.0,
        margin_after: 99.0,
        smooth_min_cut: f32::NEG_INFINITY,
        smooth_min_clip: 10.0,
        use_cache: false,
        ..Default::default()
    };
    dirty.sanitize();
    assert!(dirty.audio_threshold.is_finite());
    assert!(dirty.motion_threshold.is_finite());
    assert_eq!(dirty.margin_before, 0.0);
    assert_eq!(dirty.margin_after, 2.0);
    assert_eq!(dirty.smooth_min_clip, 1.5);
    assert!(dirty.analysis_args().iter().any(|a| a == "--no-cache"));
}

#[test]
fn export_render_args_validates_stream_presence() {
    let edit = EditSettings::default();
    let export = ExportSettings::default();
    assert!(export.render_args(&edit, true, true).is_ok());
    assert!(export.render_args(&edit, false, true).is_err());

    let audio_export = ExportSettings {
        format: OutputFormat::Audio,
        ..Default::default()
    };
    assert!(audio_export.render_args(&edit, false, true).is_ok());
    assert!(audio_export.render_args(&edit, true, false).is_err());
}

#[test]
fn parse_v3_rescales_speed_segments_and_preserves_muted() {
    let json = r#"{
        "version": "3",
        "timebase": "30/1",
        "v": [],
        "a": [[
            { "start": 0, "dur": 5, "offset": 0, "effects": ["speed:2.0"] },
            { "start": 5, "dur": 33, "offset": 9 },
            { "start": 38, "dur": 6, "offset": 21, "effects": ["speed:2.0"] },
            { "start": 44, "dur": 12, "offset": 54, "effects": ["volume:0.0"] }
        ]]
    }"#;
    let parsed = parse_v3(json, 3.0).expect("parse v3");
    assert_eq!(parsed.segments.len(), 4);

    assert_eq!(parsed.segments[0].kind, SegmentKind::Speed(2.0));
    assert!((parsed.segments[0].start - 0.0).abs() < 1e-4);
    assert!((parsed.segments[0].end - 10.0 / 30.0).abs() < 1e-4);

    assert_eq!(parsed.segments[1].kind, SegmentKind::Keep);
    assert!((parsed.segments[1].start - 9.0 / 30.0).abs() < 1e-4);
    assert!((parsed.segments[1].end - 42.0 / 30.0).abs() < 1e-4);

    // Source span for 2x clip at offset=21, dur=6 is frames 42..54 (1.4s..1.8s).
    assert_eq!(parsed.segments[2].kind, SegmentKind::Speed(2.0));
    assert!((parsed.segments[2].start - 1.4).abs() < 1e-4);
    assert!((parsed.segments[2].end - 1.8).abs() < 1e-4);

    assert_eq!(parsed.segments[3].kind, SegmentKind::Muted);
    assert!((parsed.segments[3].start - 1.8).abs() < 1e-4);
    assert!((parsed.segments[3].end - 2.2).abs() < 1e-4);
}

#[test]
fn parse_v3_skips_nan_and_zero_duration_clips() {
    let json = r#"{
        "version": "3",
        "timebase": "30/1",
        "v": [[
            { "start": 0, "dur": 0, "offset": 0 },
            { "start": 0, "dur": -5, "offset": 10 },
            { "start": 0, "dur": 30, "offset": 30 }
        ]],
        "a": []
    }"#;
    let parsed = parse_v3(json, 5.0).expect("parse v3");
    assert_eq!(parsed.segments.len(), 1);
    assert!((parsed.segments[0].start - 1.0).abs() < 1e-4);
    assert!((parsed.segments[0].end - 2.0).abs() < 1e-4);
}

#[test]
fn parse_info_handles_audio_only_and_sanitizes_fields() {
    let json = r#"{
        "C:\\clip.wav": {
            "type": "media",
            "video": [],
            "audio": [{ "codec": "pcm_s16le\u001b[31m", "layout": "mono\u202E", "samplerate": 48000, "duration": 12.5 }],
            "container": { "duration": 12.5, "bitrate": 768000 }
        }
    }"#;
    let meta = parse_info(json).expect("parse info");
    assert!(!meta.has_video);
    assert!(meta.has_audio);
    assert_eq!(meta.sample_rate, 48000);
    assert!(!meta.audio_layout.contains('\u{202E}'));
}

#[test]
fn parse_info_enforces_document_and_field_bounds() {
    let oversized = " ".repeat(1024 * 1024 + 1);
    assert!(parse_info(&oversized).is_err());

    let long_codec = "c".repeat(300);
    let long_rate = format!("{}/{}", "1".repeat(40), "1".repeat(40));
    let json = format!(
        r#"{{"C:\\x.mp4":{{"type":"media","video":[{{"codec":"{long_codec}","fps":"{long_rate}","resolution":[5000000000,1080],"duration":3}}],"audio":[],"container":{{"duration":3,"bitrate":1000}}}}}}"#
    );
    let meta = parse_info(&json).expect("bounded info parse");
    assert_eq!(meta.video_codec.chars().count(), 96);
    assert_eq!(meta.fps, 0.0);
    assert_eq!(meta.width, 0);
    assert_eq!(meta.height, 1080);

    assert!((parse_rate(&serde_json::Value::String("30000/1001".to_owned())) - 29.970_029_970).abs() < 1e-4);
    assert_eq!(parse_rate(&serde_json::Value::String("NaN".to_owned())), 0.0);
    assert_eq!(parse_rate(&serde_json::Value::String("-30".to_owned())), 0.0);
    assert_eq!(parse_rate(&serde_json::Value::String("1".repeat(65))), 0.0);
    assert_eq!(parse_rate(&serde_json::Value::Number(24.into())), 24.0);
}

#[test]
fn parse_v3_enforces_size_track_and_clip_caps() {
    let oversized = "a".repeat(8 * 1024 * 1024 + 1);
    assert!(parse_v3(&oversized, 10.0).is_err());

    let tracks = vec!["[]"; 65].join(",");
    let too_many_tracks = format!(r#"{{"timebase":"30/1","v":[{tracks}]}}"#);
    let err = parse_v3(&too_many_tracks, 10.0).expect_err("too many tracks");
    assert!(err.contains("tracks"), "unexpected error: {err}");

    let clip = r#"{"start":0,"dur":1,"offset":0}"#;
    let clips = vec![clip; 50_001].join(",");
    let too_many_clips = format!(r#"{{"timebase":"30/1","v":[[{clips}]]}}"#);
    let err = parse_v3(&too_many_clips, 100_000.0).expect_err("too many clips");
    assert!(err.contains("clips"), "unexpected error: {err}");

    let segments = (0..20_001)
        .map(|i| format!(r#"{{"start":0,"dur":1,"offset":{}}}"#, i * 100))
        .collect::<Vec<_>>()
        .join(",");
    let too_many_segments = format!(r#"{{"timebase":"30/1","v":[[{segments}]]}}"#);
    let err = parse_v3(&too_many_segments, 100_000.0).expect_err("too many segments");
    assert!(err.contains("segments"), "unexpected error: {err}");
}

#[test]
fn parse_levels_text_caps_count_and_skips_bad_tokens() {
    let many = "0.5 ".repeat(5_000);
    let levels = parse_levels_text(&many);
    assert_eq!(levels.len(), 4096);

    let sample = "@meta\n0.25 bogus_token_longer_than_limit_12345678901234567890 NaN 32768\n";
    let parsed = parse_levels_text(sample);
    assert_eq!(parsed.len(), 2);
    assert!((parsed[0] - 0.25).abs() < 1e-6);
    assert!((parsed[1] - 1.0).abs() < 1e-6);
}

#[test]
fn job_parse_line_handles_machine_progress_and_plain_lines() {
    match parse_line("(wav) pcm_s16le~1640.0~6294.0~0.02") {
        JobEvent::Progress {
            title,
            done,
            total,
            eta,
        } => {
            assert_eq!(title, "(wav) pcm_s16le");
            assert_eq!(done, 1640.0);
            assert_eq!(total, 6294.0);
            assert_eq!(eta, 0.02);
        }
        other => panic!("unexpected event: {other:?}"),
    }

    assert!(matches!(
        parse_line("Finished. took 1.2s"),
        JobEvent::Line(_)
    ));

    // Oversized lines are truncated on a UTF-8 boundary and progress titles are capped.
    match parse_line(&"€".repeat(3_000)) {
        JobEvent::Line(text) => {
            assert!(text.len() <= 4096);
            assert!(text.is_char_boundary(text.len()));
            assert!(text.chars().all(|c| c == '€'));
        }
        other => panic!("unexpected event: {other:?}"),
    }
    let long_title = "t".repeat(500);
    match parse_line(&format!("{long_title}~1~2~3")) {
        JobEvent::Progress { title, .. } => assert_eq!(title.chars().count(), 256),
        other => panic!("unexpected event: {other:?}"),
    }
    assert!(matches!(parse_line("x~NaN~2~3"), JobEvent::Line(_)));
    assert!(matches!(parse_line("x~1~inf~3"), JobEvent::Line(_)));
    match parse_line("evil\u{202E}\u{1b}[31mtitle~1~2~3") {
        JobEvent::Progress { title, .. } => assert_eq!(title, "eviltitle"),
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn timeline_slices_and_cut_navigation_work() {
    let mut item = MediaItem::new(1, PathBuf::from("sample.mp4"));
    item.meta = Some(crate::model::MediaMeta {
        duration: 10.0,
        fps: 30.0,
        has_video: true,
        has_audio: true,
        ..Default::default()
    });
    item.segments = vec![
        Segment {
            start: 1.0,
            end: 3.0,
            kind: SegmentKind::Keep,
        },
        Segment {
            start: 5.0,
            end: 8.0,
            kind: SegmentKind::Keep,
        },
    ];
    let slices = item.timeline_slices();
    assert_eq!(slices.len(), 5);
    assert!(slices[0].removed);
    assert!(!slices[1].removed);
    assert_eq!(slices[1].index, 1);
    assert!(slices[2].removed);
    assert!(!slices[3].removed);
    assert_eq!(slices[3].index, 2);
    assert!(slices[4].removed);

    assert_eq!(item.next_boundary(0.5), Some(1.0));
    assert_eq!(item.next_boundary(1.0), Some(3.0));
    assert_eq!(item.prev_boundary(3.0), Some(1.0));
}

#[test]
fn video_engine_starts_and_drops_cleanly() {
    let mut engine = crate::engine::video::VideoEngine::start();
    engine.request_frame(1, PathBuf::from(r"C:\nonexistent_video_file.mp4"), 1.25);
    engine.request_filmstrip(1, PathBuf::from(r"C:\nonexistent_video_file.mp4"), 10.0, 4);
    engine.clear_last_request();
}

#[test]
fn user_cli_profiles_emit_expected_flags() {
    let mut edit = EditSettings::default();
    edit.apply_preset(Preset::Lecture6Pct);

    // 1. NVENC 13M High + EBU + 320k + 6% threshold + 0.2s,0.3s margin
    let mut nvenc = ExportSettings::default();
    nvenc.apply_preset(ExportPreset::NvencHigh13M);
    let args = nvenc.render_args(&edit, true, true).expect("nvenc args");
    assert!(args
        .windows(2)
        .any(|w| w == ["--edit", "audio:threshold=6%"]));
    assert!(args.windows(2).any(|w| w == ["--margin", "0.2s,0.3s"]));
    assert!(args
        .windows(2)
        .any(|w| w == ["--video-codec", "h264_nvenc"]));
    assert!(args.windows(2).any(|w| w == ["--video-bitrate", "13M"]));
    assert!(args.windows(2).any(|w| w == ["--preset", "slow"]));
    assert!(args.windows(2).any(|w| w == ["-vprofile", "high"]));
    assert!(args.windows(2).any(|w| w == ["--audio-normalize", "ebu"]));
    assert!(args.windows(2).any(|w| w == ["--audio-bitrate", "320k"]));

    // 2. libx264 CRF 18 High + EBU + 320k
    let mut x264 = ExportSettings::default();
    x264.apply_preset(ExportPreset::X264Crf18High);
    let args = x264.render_args(&edit, true, true).expect("x264 args");
    assert!(args.windows(2).any(|w| w == ["--video-codec", "libx264"]));
    assert!(args.windows(2).any(|w| w == ["-crf", "18"]));
    assert!(args.windows(2).any(|w| w == ["--preset", "slow"]));
    assert!(args.windows(2).any(|w| w == ["-vprofile", "high"]));
    assert!(args.windows(2).any(|w| w == ["--audio-normalize", "ebu"]));
    assert!(args.windows(2).any(|w| w == ["--audio-bitrate", "320k"]));

    // 3. Premiere timeline export
    let mut prem = ExportSettings::default();
    prem.apply_preset(ExportPreset::PremiereXml);
    let args = prem.render_args(&edit, true, true).expect("premiere args");
    assert!(args.windows(2).any(|w| w == ["--export", "premiere"]));
    assert!(!args.iter().any(|a| a == "--video-codec"));
}

#[test]
fn advanced_edit_and_export_flags_serialize_safely() {
    let mut edit = EditSettings {
        method: DetectionMethod::AudioOrMotion,
        audio_threshold: 6.5,
        motion_threshold: 0.03,
        keep_subtitles: false,
        keep_data: false,
        ..Default::default()
    };
    edit.transition.enabled = true;
    edit.transition.kind = TransitionKind::Dissolve;
    edit.transition.duration = 0.30;
    edit.transition.min_cut = 1.0;
    edit.cut_outs.push(TimeSpan {
        start: "0".to_owned(),
        end: "5s".to_owned(),
    });
    edit.add_ins.push(TimeSpan {
        start: "10s".to_owned(),
        end: "12s".to_owned(),
    });
    edit.speed_ranges.push(SpeedRange {
        speed: 2.0,
        start: "20s".to_owned(),
        end: "25s".to_owned(),
    });
    edit.markers.push(TimelineMarker {
        time: "30s".to_owned(),
        name: "Intro, Part 1".to_owned(),
        color: MarkerColor::Green,
    });

    let export = ExportSettings {
        format: OutputFormat::Video,
        container: Container::Mov,
        codec: VideoCodec::HevcNvenc,
        pixel_format: PixelFormat::Yuv420p10le,
        gop: 60,
        scale: 0.75,
        resolution: ResolutionPreset::Fhd1080,
        frame_rate: FrameRatePreset::Fps60,
        background: "#112233".to_owned(),
        audio_norm: AudioNorm::Peak,
        audio_bitrate: AudioBitrate::K256,
        audio_codec: AudioCodec::Aac,
        sample_rate: SampleRate::Hz48000,
        audio_layout: AudioLayout::Stereo,
        mix_audio_streams: true,
        faststart: false,
        fragmented: true,
        chapters: false,
        no_seek: true,
        no_partial_lossless: true,
        ..Default::default()
    };

    let args = export
        .render_args(&edit, true, true)
        .expect("advanced args");
    assert!(args.iter().any(|a| a == "-sn"));
    assert!(args.iter().any(|a| a == "-dn"));
    assert!(args
        .windows(2)
        .any(|w| w == ["--transition", "dissolve:0.30s:1.00s"]));
    assert!(args.windows(2).any(|w| w == ["--cut-out", "0,5s"]));
    assert!(args.windows(2).any(|w| w == ["--add-in", "10s,12s"]));
    assert!(args
        .windows(2)
        .any(|w| w == ["--set-speed", "2.00,20s,25s"]));
    assert!(args
        .windows(2)
        .any(|w| w == ["--marker", "30s,Intro  Part 1,green"]));
    assert!(args.windows(2).any(|w| w == ["--pix-fmt", "yuv420p10le"]));
    assert!(args.windows(2).any(|w| w == ["-g", "60"]));
    assert!(args.windows(2).any(|w| w == ["--scale", "0.75"]));
    assert!(args.windows(2).any(|w| w == ["-res", "1920,1080"]));
    assert!(args.windows(2).any(|w| w == ["-fps", "60"]));
    assert!(args.windows(2).any(|w| w == ["-bg", "#112233"]));
    assert!(args.windows(2).any(|w| w == ["-c:a", "aac"]));
    assert!(args.windows(2).any(|w| w == ["-ar", "48000"]));
    assert!(args.windows(2).any(|w| w == ["--audio-layout", "stereo"]));
    assert!(args.iter().any(|a| a == "--mix-audio-streams"));
    assert!(args.iter().any(|a| a == "--no-faststart"));
    assert!(args.iter().any(|a| a == "--fragmented"));
    assert!(args.iter().any(|a| a == "--no-chapters"));
    assert!(args.iter().any(|a| a == "--no-seek"));
    assert!(args.iter().any(|a| a == "--no-partial-lossless"));
    // HEVC must not emit H.264-only -vprofile.
    assert!(!args.iter().any(|a| a == "-vprofile"));
}

#[test]
fn prores_rejects_mp4_and_legacy_persisted_json_loads_cleanly() {
    let edit = EditSettings::default();
    let export = ExportSettings {
        codec: VideoCodec::ProRes,
        container: Container::Mp4,
        ..Default::default()
    };
    assert!(export.render_args(&edit, true, true).is_err());

    let legacy_json = r#"{
        "theme": "Dark",
        "edit": {
            "method": "Audio",
            "audio_threshold": 4.0,
            "motion_threshold": 0.02,
            "margin_before": 0.2,
            "margin_after": 0.3,
            "smooth_min_cut": 0.3,
            "smooth_min_clip": 0.15,
            "when_inactive": "Cut",
            "when_active": "Keep",
            "keep_audio": true,
            "keep_video": true,
            "use_cache": true,
            "preset": "Podcast"
        },
        "export": {
            "format": "Video",
            "container": "Mp4",
            "codec": "H264",
            "crf": 21.0,
            "speed": "Balanced",
            "audio_container": "M4a",
            "timeline_format": "Premiere"
        },
        "last_dir": null,
        "backend": null,
        "timeline_height": 268.0
    }"#;
    let mut loaded: PersistedState =
        serde_json::from_str(legacy_json).expect("legacy json deserializes");
    loaded.sanitize();
    assert!(loaded.edit.keep_subtitles);
    assert!(loaded.export.faststart);
    assert_eq!(loaded.media_bin_width, 264.0);
    assert_eq!(loaded.inspector_width, 346.0);
    assert_eq!(loaded.audio_volume, 1.0);
    assert!(!loaded.preview_cuts);
}

#[test]
fn persisted_state_sanitizes_dirs_and_custom_presets() {
    let dir = TempDirGuard::create("persist").expect("temp dir");
    let existing = dir.path().join("existing");
    std::fs::create_dir(&existing).expect("create existing dir");
    let file = dir.path().join("file.txt");
    std::fs::write(&file, b"x").expect("write file");

    let preset_export = ExportSettings {
        output: Some(PathBuf::from(r"C:\Windows\should_not_persist.mp4")),
        ..Default::default()
    };
    let preset_edit = EditSettings {
        audio_threshold: f32::NAN,
        ..Default::default()
    };
    let presets: Vec<CustomExportPreset> = (0..30)
        .map(|i| CustomExportPreset {
            name: format!("preset-{i}\u{1b}[31m-{}", "x".repeat(80)),
            edit: preset_edit.clone(),
            export: preset_export.clone(),
        })
        .collect();

    let mut state = PersistedState {
        last_dir: Some(existing.clone()),
        batch_output_dir: Some(file.clone()),
        custom_presets: presets,
        ..Default::default()
    };
    state.sanitize();
    assert_eq!(
        state.last_dir,
        Some(util::canonicalize_existing_dir(&existing).expect("canonical dir"))
    );
    assert!(state.batch_output_dir.is_none(), "file path must be rejected as a dir");
    assert_eq!(state.custom_presets.len(), 24);
    for preset in &state.custom_presets {
        assert!(!preset.name.is_empty());
        assert!(preset.name.chars().count() <= 36);
        assert!(!preset.name.contains('\u{1b}'));
        assert!(preset.export.output.is_none());
        assert!(preset.edit.audio_threshold.is_finite());
    }

    let mut bad = PersistedState {
        last_dir: Some(PathBuf::from("relative_dir")),
        batch_output_dir: Some(PathBuf::from(r"\\server\share\out")),
        ..Default::default()
    };
    bad.sanitize();
    assert!(bad.last_dir.is_none());
    assert!(bad.batch_output_dir.is_none());

    let mut missing = PersistedState {
        last_dir: Some(dir.path().join("does-not-exist")),
        ..Default::default()
    };
    missing.sanitize();
    assert!(missing.last_dir.is_none());

    let mut unnamed = PersistedState {
        custom_presets: vec![CustomExportPreset {
            name: "   \u{1b}  ".to_owned(),
            edit: EditSettings::default(),
            export: ExportSettings::default(),
        }],
        ..Default::default()
    };
    unnamed.sanitize();
    assert!(unnamed.custom_presets.is_empty());
}

#[test]
fn persisted_state_sanitizes_bounds_and_invalid_floats() {
    let mut state = PersistedState {
        media_bin_width: f32::NAN,
        inspector_width: 9999.0,
        audio_volume: -0.5,
        timeline_height: 12.0,
        ..Default::default()
    };
    state.sanitize();
    assert_eq!(state.media_bin_width, 264.0);
    assert_eq!(state.inspector_width, 520.0);
    assert_eq!(state.audio_volume, 0.0);
    assert_eq!(state.timeline_height, 280.0);
}

#[test]
fn preview_cuts_skips_removed_gaps_and_scales_speed() {
    let mut item = MediaItem::new(1, PathBuf::from("sample.mp4"));
    item.meta = Some(crate::model::MediaMeta {
        duration: 10.0,
        fps: 30.0,
        has_video: true,
        has_audio: true,
        ..Default::default()
    });
    item.analysis_key = Some("k".to_owned());
    item.segments = vec![
        Segment {
            start: 1.0,
            end: 3.0,
            kind: SegmentKind::Keep,
        },
        Segment {
            start: 5.0,
            end: 8.0,
            kind: SegmentKind::Speed(2.0),
        },
    ];

    // Inside initial silence [0..1), preview_cuts jumps directly to segment 1 start (1.0).
    let (pos, playing, rate) = compute_preview_step(&item, 0.2, 0.016, 1.0, true);
    assert!((pos - 1.0).abs() < 1e-6);
    assert!(playing);
    assert!((rate - 1.0).abs() < 1e-6);

    // Crossing end of segment 1 (3.0) jumps over gap [3..5) to 5.0.
    let (pos, playing, _) = compute_preview_step(&item, 2.98, 0.05, 1.0, true);
    assert!((pos - 5.0).abs() < 1e-6);
    assert!(playing);

    // Inside Speed(2.0) segment [5..8), 0.1s advances 0.2s and reports 2.0 audio rate.
    let (pos, playing, rate) = compute_preview_step(&item, 5.5, 0.1, 1.0, true);
    assert!((pos - 5.7).abs() < 1e-6);
    assert!(playing);
    assert!((rate - 2.0).abs() < 1e-6);

    // Reverse shuttle across gap jumps back from 5.0 to 3.0.
    let (pos, playing, _) = compute_preview_step(&item, 5.02, 0.05, -1.0, true);
    assert!((pos - 3.0).abs() < 1e-6);
    assert!(playing);

    // Reaching end of final kept segment stops at 8.0.
    let (pos, playing, _) = compute_preview_step(&item, 7.96, 0.1, 1.0, true);
    assert!((pos - 8.0).abs() < 1e-6);
    assert!(!playing);
}

#[test]
fn batch_output_and_time_token_helpers_work() {
    let item_a = MediaItem::new(1, PathBuf::from(r"C:\nonexistent_dir_a\talk.mp4"));
    let item_b = MediaItem::new(2, PathBuf::from(r"C:\nonexistent_dir_b\talk.mp4"));
    let export = ExportSettings::default();
    let shared_dir = PathBuf::from(r"C:\nonexistent_batch_out");

    let out_a = resolve_batch_output(&item_a, &export, Some(&shared_dir), &[])
        .expect("batch output a");
    assert_eq!(out_a, shared_dir.join("talk_edited.mp4"));

    let out_b = resolve_batch_output(
        &item_b,
        &export,
        Some(&shared_dir),
        std::slice::from_ref(&out_a),
    )
    .expect("batch output b");
    assert_ne!(out_b, out_a);
    assert!(out_b.to_string_lossy().contains("talk_edited (2).mp4"));

    assert_eq!(parse_time_token("12.5s"), Some(12.5));
    assert_eq!(parse_time_token("1:05.5"), Some(65.5));
    assert_eq!(parse_time_token("01:02:03"), Some(3723.0));
    assert_eq!(parse_time_token("   "), None);
}

#[test]
fn sha256_impl_matches_known_vectors() {
    assert_eq!(
        crate::engine::locate::sha256_bytes_for_test(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        crate::engine::locate::sha256_bytes_for_test(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn resolve_abs_path_rejects_empty_and_flag_like_paths() {
    assert!(util::resolve_abs_path(std::path::Path::new("")).is_err());
    assert!(util::resolve_abs_path(std::path::Path::new("-o")).is_err());
    assert!(util::resolve_abs_path(std::path::Path::new(":weird")).is_err());
    assert!(util::resolve_abs_path(std::path::Path::new("bad\0name")).is_err());
    assert!(util::resolve_abs_path(std::path::Path::new(r"\\?\C:\Windows\win.ini")).is_err());
    assert!(util::resolve_abs_path(std::path::Path::new(r"\\.\pipe\amar")).is_err());
    let ok = util::resolve_abs_path(std::path::Path::new("some_relative_media.mp4"))
        .expect("relative path resolves");
    assert!(ok.is_absolute());
    assert!(!ok.to_string_lossy().starts_with(r"\\?\"));
}

#[test]
fn resolve_abs_path_normalizes_dot_dot_lexically_and_follows_parent_junction() {
    let dir = TempDirGuard::create("resolve").expect("temp dir");
    let target = dir.path().join("target");
    std::fs::create_dir(&target).expect("create target");
    let canonical_target = util::canonicalize_existing_dir(&target).expect("canonical target");

    let via_dotdot = dir.path().join("missing").join("..").join("target");
    assert_eq!(
        util::resolve_abs_path(&via_dotdot).expect("lexical .. resolution"),
        canonical_target
    );
    let file_via_dotdot = dir.path().join("missing").join("..").join("out.mp4");
    let resolved_file = util::resolve_abs_path(&file_via_dotdot).expect("file path");
    assert_eq!(resolved_file.parent(), Some(canonical_target.parent().unwrap()));
    assert_eq!(resolved_file.file_name(), Some(std::ffi::OsStr::new("out.mp4")));

    let link = dir.path().join("link");
    if !create_junction(&link, &target) {
        return;
    }
    let joined = util::resolve_abs_path(&link.join("child.mp4")).expect("junction path");
    assert_eq!(joined.parent(), Some(canonical_target.as_path()));
    assert_eq!(
        util::resolve_abs_path(&link).expect("junction dir"),
        canonical_target
    );
    let _ = std::fs::remove_dir(&link);
}

#[cfg(windows)]
fn create_junction(link: &std::path::Path, target: &std::path::Path) -> bool {
    let mut cmd = std::process::Command::new(system_cmd_exe());
    cmd.args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    util::configure_silent_command(&mut cmd);
    matches!(cmd.status(), Ok(status) if status.success())
}

#[test]
fn swapped_workspace_junction_is_refused_by_cleanup_and_stage_commit() {
    let dir = TempDirGuard::create("swap").expect("temp dir");
    let target = dir.path().join("target");
    std::fs::create_dir(&target).expect("create target");
    let sentinel = target.join("sentinel.txt");
    std::fs::write(&sentinel, b"keep").expect("write sentinel");

    let mut guard = TempDirGuard::create("guard-swap").expect("guard dir");
    let guard_path = guard.path().to_path_buf();
    std::fs::remove_dir(&guard_path).expect("remove workspace");
    if !create_junction(&guard_path, &target) {
        return;
    }
    assert!(guard.cleanup_checked().is_err());
    assert_eq!(std::fs::read(&sentinel).expect("sentinel intact"), b"keep");
    let _ = std::fs::remove_dir(&guard_path);

    let stage = dir.path().join("stage");
    std::fs::create_dir(&stage).expect("stage dir");
    let nested_link = stage.join("nested");
    if !create_junction(&nested_link, &target) {
        return;
    }
    let final_dir = dir.path().join("final");
    std::fs::create_dir(&final_dir).expect("final dir");
    let err = crate::engine::job::commit_multi_file_output(
        &stage,
        &final_dir.join("clip.mp4"),
    )
    .expect_err("junction in stage must be rejected");
    assert!(err.contains("symbolic link") || err.contains("reparse"), "unexpected error: {err}");
    let _ = std::fs::remove_dir(&nested_link);
    assert!(!final_dir.join("nested").exists());
}

#[test]
fn temp_dir_guard_create_in_creates_and_removes_workspace() {
    let base = TempDirGuard::create("base").expect("base temp dir");
    let workspace_path = {
        let workspace = TempDirGuard::create_in(base.path(), "stage").expect("workspace");
        assert!(workspace.path().is_dir());
        assert_eq!(workspace.path().parent(), Some(base.path()));
        workspace.path().to_path_buf()
    };
    assert!(!workspace_path.exists());
    let file = base.path().join("plain-file");
    std::fs::write(&file, b"x").expect("write file");
    assert!(TempDirGuard::create_in(&file, "stage").is_err());
    assert!(TempDirGuard::create_in(&base.path().join("missing"), "stage").is_err());
}

#[test]
fn secure_engine_command_allowlists_env_and_uses_engine_folder() {
    let dir = TempDirGuard::create("cmdtest").expect("temp dir");
    let fake_exe = dir.path().join("engine.exe");
    std::fs::write(&fake_exe, b"").expect("write fake exe");
    let mut cmd = std::process::Command::new(&fake_exe);
    cmd.env("EVIL_INJECTED", "1");
    util::secure_engine_command(&mut cmd);
    assert_eq!(cmd.get_current_dir(), fake_exe.parent());
    let envs: Vec<(String, Option<String>)> = cmd
        .get_envs()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.map(|v| v.to_string_lossy().into_owned()),
            )
        })
        .collect();
    assert!(!envs.iter().any(|(k, _)| k == "EVIL_INJECTED"));
    for excluded in [
        "USERPROFILE",
        "HOME",
        "APPDATA",
        "LOCALAPPDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "PROGRAMDATA",
    ] {
        assert!(
            !envs.iter().any(|(k, _)| k.eq_ignore_ascii_case(excluded)),
            "{excluded} must not be passed to the engine"
        );
    }
    let path_var = envs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
        .and_then(|(_, v)| v.clone())
        .expect("PATH is set");
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
    let expected_system32 = format!(r"{}\system32", system_root.to_lowercase());
    assert!(path_var.to_lowercase().contains(&expected_system32));
    assert!(!path_var.to_lowercase().contains("users"));
}

#[test]
fn join_threads_bounded_uses_one_shared_deadline() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let release = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();
    for _ in 0..8 {
        let flag = Arc::clone(&release);
        handles.push(std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }));
    }
    let started = std::time::Instant::now();
    util::join_threads_bounded(handles, std::time::Duration::from_millis(60));
    assert!(
        started.elapsed() < std::time::Duration::from_millis(400),
        "join must share one deadline across all threads"
    );
    release.store(true, Ordering::Relaxed);
    std::thread::sleep(std::time::Duration::from_millis(30));
}

fn system_cmd_exe() -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    std::path::PathBuf::from(root).join("System32").join("cmd.exe")
}

#[test]
fn bounded_runner_times_out_and_kills_process() {
    let mut cmd = std::process::Command::new(system_cmd_exe());
    cmd.args(["/C", "ping -n 30 127.0.0.1 > nul"]);
    let started = std::time::Instant::now();
    let err = crate::engine::run_bounded(&mut cmd, std::time::Duration::from_millis(250), None)
        .expect_err("long-running child must time out");
    assert!(err.contains("timed out"), "unexpected error: {err}");
    assert!(started.elapsed() < std::time::Duration::from_secs(8));
}

#[test]
fn bounded_runner_honors_cancel_flag() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let mut cmd = std::process::Command::new(system_cmd_exe());
    cmd.args(["/C", "ping -n 20 127.0.0.1 > nul"]);
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_flag = Arc::clone(&cancel);
    let trigger = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));
        worker_flag.store(true, Ordering::Relaxed);
    });
    let started = std::time::Instant::now();
    let err = crate::engine::run_bounded(
        &mut cmd,
        std::time::Duration::from_secs(10),
        Some(&cancel),
    )
    .expect_err("cancelled child must fail");
    assert_eq!(err, "Cancelled");
    assert!(started.elapsed() < std::time::Duration::from_secs(8));
    trigger.join().expect("cancel trigger thread");
}

#[test]
fn bundled_engine_is_signed_hash_pinned_and_exact_version() {
    let engine = std::path::Path::new("bin").join("auto-editor.exe");
    if !engine.is_file() {
        return;
    }
    let version = crate::engine::locate::verify_engine(&engine, true)
        .expect("bundled engine must pass Authenticode, pinned SHA-256 and version checks");
    assert_eq!(version, "31.11.0");
}

#[test]
fn validate_exe_rejects_fake_or_missing_executable() {
    let dir = TempDirGuard::create("fakeexe").expect("temp dir");
    let fake = dir.path().join("auto-editor.exe");
    std::fs::write(&fake, b"not a real executable").expect("write fake");
    assert!(crate::engine::validate_exe(&fake).is_err());
    assert!(crate::engine::validate_exe(&dir.path().join("missing.exe")).is_err());
}

#[test]
fn locate_engine_fails_closed_without_adjacent_bundled_engine() {
    assert!(crate::engine::locate_engine().is_err());
}

#[test]
fn version_parser_rejects_spoofed_text_and_accepts_semver() {
    assert!(crate::engine::locate::looks_like_auto_editor_version("31.11.0"));
    assert!(!crate::engine::locate::looks_like_auto_editor_version("auto-editor 31.11.0"));
    assert!(!crate::engine::locate::looks_like_auto_editor_version("31.11"));
    assert!(!crate::engine::locate::looks_like_auto_editor_version("31.11.0-beta"));
    assert!(!crate::engine::locate::looks_like_auto_editor_version("31.11.0.1"));
    assert!(!crate::engine::locate::looks_like_auto_editor_version(""));
}

#[test]
fn replace_output_safely_replaces_existing_file_and_cleans_backup() {
    let dir = TempDirGuard::create("replace").expect("temp dir");
    let dest = dir.path().join("out.mp4");
    let temp = dir.path().join(".out.tmp");
    std::fs::write(&dest, b"old").expect("write old");
    std::fs::write(&temp, b"new").expect("write new");
    crate::engine::job::replace_output_safely(&temp, &dest).expect("replace existing");
    assert_eq!(std::fs::read(&dest).expect("read dest"), b"new");
    assert!(!temp.exists());
    let backups: Vec<_> = std::fs::read_dir(dir.path())
        .expect("read dir")
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains(".bak-"))
        .collect();
    assert!(backups.is_empty(), "backup files must be cleaned up");
}

#[test]
fn replace_output_safely_reports_errors_and_keeps_temp_for_cleanup() {
    let dir = TempDirGuard::create("replace-err").expect("temp dir");
    let dest_dir = dir.path().join("dest.mp4");
    std::fs::create_dir(&dest_dir).expect("create dest dir");
    let temp = dir.path().join("temp.mp4");
    std::fs::write(&temp, b"new").expect("write temp");
    assert!(crate::engine::job::replace_output_safely(&temp, &dest_dir).is_err());
    assert!(temp.exists(), "failed replacement must not delete rendered temp");
    assert!(dest_dir.is_dir());
    let missing = dir.path().join("missing.mp4");
    assert!(
        crate::engine::job::replace_output_safely(&missing, &dir.path().join("new.mp4")).is_err()
    );
}

#[test]
fn multi_file_commit_moves_staged_outputs_and_rejects_conflicts() {
    let dir = TempDirGuard::create("multi").expect("temp dir");
    let final_dir = dir.path().join("final");
    std::fs::create_dir(&final_dir).expect("final dir");
    let stage = dir.path().join("stage");
    std::fs::create_dir(&stage).expect("stage dir");
    std::fs::write(stage.join("clip-0.mp4"), b"zero").expect("write clip0");
    std::fs::write(stage.join("clip-1.mp4"), b"one").expect("write clip1");
    let final_output = final_dir.join("clip.mp4");
    crate::engine::job::commit_multi_file_output(&stage, &final_output).expect("commit multi");
    assert_eq!(
        std::fs::read(final_dir.join("clip-0.mp4")).expect("read clip0"),
        b"zero"
    );
    assert_eq!(
        std::fs::read(final_dir.join("clip-1.mp4")).expect("read clip1"),
        b"one"
    );

    let stage2 = dir.path().join("stage2");
    std::fs::create_dir(&stage2).expect("stage2 dir");
    std::fs::write(stage2.join("clip-0.mp4"), b"new0").expect("write new0");
    std::fs::write(stage2.join("clip-1.mp4"), b"new1").expect("write new1");
    std::fs::remove_file(final_dir.join("clip-1.mp4")).expect("remove old clip1");
    std::fs::create_dir(final_dir.join("clip-1.mp4")).expect("conflict dir");
    assert!(crate::engine::job::commit_multi_file_output(&stage2, &final_output).is_err());
    assert_eq!(
        std::fs::read(final_dir.join("clip-0.mp4")).expect("clip0 untouched"),
        b"zero"
    );
    assert!(stage2.join("clip-0.mp4").exists());
    assert!(stage2.join("clip-1.mp4").exists());
}

#[test]
fn persisted_state_serialization_has_no_auto_executed_backend() {
    let json = serde_json::to_string(&PersistedState::default()).expect("serialize state");
    assert!(!json.contains("backend"));
}
fn write_test_tone_wav(path: &std::path::Path, seconds: f32) {
    let sample_rate = 48_000u32;
    let samples = (sample_rate as f32 * seconds) as u32;
    let data_len = samples * 2;
    let mut buf = Vec::with_capacity(44 + data_len as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_len).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..samples {
        let t = i as f32 / sample_rate as f32;
        let s = ((t * 440.0 * std::f32::consts::TAU).sin() * 8000.0) as i16;
        buf.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, buf).expect("write test wav");
}

fn run_job_to_done(
    spec: crate::engine::JobSpec,
) -> (crate::engine::JobEvent, crate::engine::Job) {
    let mut job = crate::engine::Job::start(spec).expect("start job");
    let started = std::time::Instant::now();
    loop {
        if let Some(event) = job.poll() {
            return (event, job);
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "job did not finish in time"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn dir_entry_names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn job_renders_and_atomically_replaces_output() {
    let engine = PathBuf::from(r"bin\auto-editor.exe");
    if !engine.is_file() {
        return;
    }
    let dir = TempDirGuard::create("job-e2e").expect("temp dir");
    let input = dir.path().join("input.wav");
    write_test_tone_wav(&input, 2.0);
    let output = dir.path().join("out.mp4");
    std::fs::write(&output, b"old placeholder").expect("write old output");

    for pass in 1..=2 {
        let spec = crate::engine::JobSpec {
            exe: engine.clone(),
            input: input.clone(),
            output: output.clone(),
            args: vec![
                "--edit".to_owned(),
                "audio:threshold=-40dB".to_owned(),
                "--no-open".to_owned(),
                "--progress".to_owned(),
                "machine".to_owned(),
            ],
            multi_file_output: false,
        };
        let (event, job) = run_job_to_done(spec);
        match event {
            JobEvent::Done {
                ok,
                error,
                output: reported,
                ..
            } => {
                assert!(ok, "pass {pass} failed: {error:?}");
                assert!(error.is_none(), "unexpected error: {error:?}");
                assert!(util::same_path(&reported, &output));
            }
            other => panic!("unexpected event: {other:?}"),
        }
        drop(job);
        let meta = std::fs::metadata(&output).expect("output exists");
        assert!(
            meta.len() > 1_000,
            "pass {pass}: rendered output should replace the placeholder"
        );
        assert_eq!(
            dir_entry_names(dir.path()),
            vec!["input.wav".to_owned(), "out.mp4".to_owned()],
            "pass {pass} left temporary or backup files behind"
        );
    }
}

#[test]
fn job_commits_clip_sequence_from_private_stage() {
    let engine = PathBuf::from(r"bin\auto-editor.exe");
    if !engine.is_file() {
        return;
    }
    let dir = TempDirGuard::create("job-multi").expect("temp dir");
    let input = dir.path().join("input.wav");
    write_test_tone_wav(&input, 2.0);
    let output = dir.path().join("clips.mp4");
    let (event, job) = run_job_to_done(crate::engine::JobSpec {
        exe: engine,
        input: input.clone(),
        output: output.clone(),
        args: vec![
            "--edit".to_owned(),
            "audio:threshold=-40dB".to_owned(),
            "--export".to_owned(),
            "clip-sequence".to_owned(),
            "--no-open".to_owned(),
            "--progress".to_owned(),
            "machine".to_owned(),
        ],
        multi_file_output: true,
    });
    match event {
        JobEvent::Done { ok, error, .. } => {
            assert!(ok, "multi-file render failed: {error:?}");
            assert!(error.is_none());
        }
        other => panic!("unexpected event: {other:?}"),
    }
    drop(job);
    let clips: Vec<_> = std::fs::read_dir(dir.path())
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("clips-") && name.ends_with(".mp4"))
        .collect();
    assert!(!clips.is_empty(), "clip-sequence must commit rendered clips");
    for clip in &clips {
        let len = std::fs::metadata(dir.path().join(clip))
            .expect("clip metadata")
            .len();
        assert!(len > 1_000, "clip {clip} should contain rendered media");
    }
    assert_eq!(
        dir_entry_names(dir.path()),
        vec!["clips-0.mp4".to_owned(), "input.wav".to_owned()],
        "staging folder or temporary files were left behind"
    );
}

fn windows_script_exe() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(root).join("System32").join("cscript.exe")
}

#[test]
fn job_failure_removes_partial_and_preserves_existing_output() {
    let dir = TempDirGuard::create("job-fail").expect("temp dir");
    let script = dir.path().join("fail.vbs");
    std::fs::write(
        &script,
        r#"Set fso = CreateObject("Scripting.FileSystemObject")
Set f = fso.CreateTextFile(WScript.Arguments(1), True)
f.Write "partial"
f.Close
WScript.Quit 7
"#,
    )
    .expect("write failing script");
    let output = dir.path().join("out.mp4");
    std::fs::write(&output, b"original output").expect("write original output");
    let (event, job) = run_job_to_done(crate::engine::JobSpec {
        exe: windows_script_exe(),
        input: script,
        output: output.clone(),
        args: Vec::new(),
        multi_file_output: false,
    });
    drop(job);
    match event {
        JobEvent::Done {
            ok,
            code,
            error,
            output: reported,
            ..
        } => {
            assert!(!ok, "failing render must not report success");
            assert_eq!(code, Some(7));
            assert!(error.is_some(), "failure must carry an error message");
            assert!(util::same_path(&reported, &output));
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert_eq!(
        std::fs::read(&output).expect("read original output"),
        b"original output",
        "failed render must not overwrite an existing output"
    );
    assert_eq!(
        dir_entry_names(dir.path()),
        vec!["fail.vbs".to_owned(), "out.mp4".to_owned()],
        "failed render left a partial temporary file behind"
    );
}

#[test]
fn job_cancel_kills_process_tree_and_reports_removed_partial() {
    let dir = TempDirGuard::create("job-cancel").expect("temp dir");
    let script = dir.path().join("slow.vbs");
    std::fs::write(
        &script,
        r#"Set fso = CreateObject("Scripting.FileSystemObject")
Set f = fso.CreateTextFile(WScript.Arguments(1), True)
f.Write "partial"
f.Close
WScript.Sleep 30000
"#,
    )
    .expect("write slow script");
    let output = dir.path().join("out.mp4");
    let mut job = crate::engine::Job::start(crate::engine::JobSpec {
        exe: windows_script_exe(),
        input: script,
        output: output.clone(),
        args: Vec::new(),
        multi_file_output: false,
    })
    .expect("start slow job");
    let started = std::time::Instant::now();
    let mut partial_seen = false;
    while started.elapsed() < std::time::Duration::from_secs(5) {
        if dir_entry_names(dir.path())
            .iter()
            .any(|name| name.starts_with(".out.auto-edit-"))
        {
            partial_seen = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(partial_seen, "slow batch should create a partial temp file");
    let outcome = job.cancel();
    assert!(
        matches!(outcome, crate::engine::CancelOutcome::Removed),
        "cancel must report that the partial temp file was removed"
    );
    assert_eq!(
        dir_entry_names(dir.path()),
        vec!["slow.vbs".to_owned()],
        "cancel left partial output or temp files behind"
    );
    assert!(!output.exists(), "cancelled render must not create final output");
}

#[test]
fn job_cancel_without_partial_reports_clean() {
    let dir = TempDirGuard::create("job-cancel-clean").expect("temp dir");
    let script = dir.path().join("sleep.vbs");
    std::fs::write(&script, "WScript.Sleep 30000\r\n").expect("write sleep script");
    let output = dir.path().join("out.mp4");
    let mut job = crate::engine::Job::start(crate::engine::JobSpec {
        exe: windows_script_exe(),
        input: script,
        output: output.clone(),
        args: Vec::new(),
        multi_file_output: false,
    })
    .expect("start clean cancel job");
    std::thread::sleep(std::time::Duration::from_millis(300));
    let outcome = job.cancel();
    assert!(
        matches!(outcome, crate::engine::CancelOutcome::Clean),
        "cancel with no partial output must report Clean"
    );
    assert_eq!(dir_entry_names(dir.path()), vec!["sleep.vbs".to_owned()]);
    assert!(!output.exists());
}

#[test]
fn open_file_blocks_executable_and_script_extensions() {
    let dir = TempDirGuard::create("open-exec").expect("temp dir");
    for name in ["payload.exe", "run.bat", "script.ps1", "shortcut.lnk", "drop.vbs"] {
        let path = dir.path().join(name);
        std::fs::write(&path, b"stub").expect("write stub");
        let err = util::open_file(&path).expect_err("executable extension must be blocked");
        assert!(
            err.contains("executable") || err.contains("script"),
            "unexpected error for {name}: {err}"
        );
    }
}

#[test]
fn format_duration_precise_rolls_over_at_minute_boundary() {
    assert_eq!(util::format_duration_precise(59.999), "1:00.00");
    assert_eq!(util::format_duration_precise(119.999), "2:00.00");
    assert_eq!(util::format_duration_precise(12.34), "12.34s");
}

#[test]
fn parse_rate_rejects_negative_and_overflow_ratios() {
    assert_eq!(parse_rate(&serde_json::Value::String("-30/1".to_owned())), 0.0);
    assert_eq!(parse_rate(&serde_json::Value::String("0/1".to_owned())), 0.0);
    assert_eq!(
        parse_rate(&serde_json::Value::String("1e308/1e-10".to_owned())),
        0.0
    );
}

#[test]
fn parse_levels_text_downsamples_long_audio_instead_of_truncating() {
    let mut text = String::new();
    for _ in 0..8000 {
        text.push_str("0.1 ");
    }
    for _ in 0..192 {
        text.push_str("0.9 ");
    }
    let levels = parse_levels_text(&text);
    assert_eq!(levels.len(), 4096);
    assert!(
        *levels.last().unwrap() > 0.85,
        "end-of-file peak must be preserved after downsampling"
    );
}

#[test]
fn edit_expr_and_bitrate_sanitize_against_injection_and_malformed_tokens() {
    let sub = EditSettings {
        method: DetectionMethod::Subtitle,
        subtitle_pattern: "hello,stream=all (evil)".to_owned(),
        ..Default::default()
    };
    let expr = sub.edit_expr();
    assert!(!expr.contains(','));
    assert!(!expr.contains(' '));
    assert!(!expr.contains('('));

    let custom = EditSettings {
        method: DetectionMethod::Custom,
        custom_expr: "--output evil.mp4".to_owned(),
        ..Default::default()
    };
    assert_eq!(custom.edit_expr(), "audio:threshold=4%");

    assert_eq!(
        crate::model::settings::sanitize_bitrate_token("13M", "10M"),
        "13M"
    );
    assert_eq!(
        crate::model::settings::sanitize_bitrate_token("M13", "10M"),
        "10M"
    );
    assert_eq!(
        crate::model::settings::sanitize_bitrate_token("13MM", "10M"),
        "10M"
    );
    assert_eq!(
        crate::model::settings::sanitize_bitrate_token("0", "10M"),
        "10M"
    );
}

#[test]
fn parse_line_sanitizes_plain_lines_directly() {
    match parse_line("plain\u{1b}[31m\u{202E}line") {
        JobEvent::Line(text) => assert_eq!(text, "plainline"),
        other => panic!("unexpected event: {other:?}"),
    }
}
