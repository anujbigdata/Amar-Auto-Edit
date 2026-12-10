use std::path::PathBuf;

use crate::engine::analysis::parse_v3;
use crate::engine::job::{parse_line, JobEvent};
use crate::engine::probe::parse_info;
use crate::model::settings::parse_time_token;
use crate::model::{
    AudioBitrate, AudioCodec, AudioLayout, AudioNorm, Container, DetectionMethod, EditSettings,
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
fn unique_output_path_respects_reserved_queue_paths() {
    let base = PathBuf::from(r"C:\nonexistent_amar_test_dir\clip_edited.mp4");
    let first = util::unique_output_path(&base, &[]);
    assert_eq!(first, base);

    let reserved = vec![first.clone()];
    let second = util::unique_output_path(&base, &reserved);
    assert_ne!(second, first);
    assert!(second.to_string_lossy().contains("clip_edited (2).mp4"));

    // Windows case-insensitivity check.
    let upper_reserved = vec![PathBuf::from(
        r"C:\NONEXISTENT_AMAR_TEST_DIR\CLIP_EDITED.MP4",
    )];
    let third = util::unique_output_path(&base, &upper_reserved);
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

    let out_a = resolve_batch_output(&item_a, &export, Some(&shared_dir), &[]);
    assert_eq!(out_a, shared_dir.join("talk_edited.mp4"));

    let out_b = resolve_batch_output(
        &item_b,
        &export,
        Some(&shared_dir),
        std::slice::from_ref(&out_a),
    );
    assert_ne!(out_b, out_a);
    assert!(out_b.to_string_lossy().contains("talk_edited (2).mp4"));

    assert_eq!(parse_time_token("12.5s"), Some(12.5));
    assert_eq!(parse_time_token("1:05.5"), Some(65.5));
    assert_eq!(parse_time_token("01:02:03"), Some(3723.0));
    assert_eq!(parse_time_token("   "), None);
}
