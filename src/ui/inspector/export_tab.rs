use super::{note, queue::queue_section, render_card, select_row};
use crate::model::{
    AudioBitrate, AudioCodec, AudioContainer, AudioLayout, AudioNorm, Container, EncoderSpeed,
    ExportPreset, FrameRatePreset, OutputFormat, PixelFormat, RateControlMode, ResolutionPreset,
    SampleRate, TimelineFormat, VideoCodec, VideoProfile,
};
use crate::state::{Action, App};
use crate::ui::icons::Icon;
use crate::ui::theme;
use crate::ui::widgets::{self, ButtonKind, SliderSpec, ToastKind};
use crate::util;
use egui::{pos2, vec2, Align, Align2, Layout, RichText, Sense, Ui};

pub(super) fn export_tab(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>) {
    let p = app.palette;

    let preset_tag = if app.export.preset == ExportPreset::Custom {
        "custom"
    } else {
        app.export.preset.label()
    };
    widgets::section_label(ui, &p, "Quick export profiles", Some(preset_tag));
    for row in ExportPreset::QUICK.chunks(2) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for preset in row {
                if widgets::chip(ui, &p, preset.label(), app.export.preset == *preset, true)
                    .clicked()
                {
                    app.export.apply_preset(*preset);
                    app.refresh_output_for_format();
                }
            }
        });
    }

    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let input_w = (ui.available_width() - 62.0).max(90.0);
        let resp = widgets::text_input(
            ui,
            &p,
            "custom-preset-input",
            &mut app.custom_preset_name,
            "Save custom preset…",
            input_w,
        );
        let enter_save = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let click_save =
            widgets::button(ui, &p, "Save", None, ButtonKind::Secondary, true, false).clicked();
        if enter_save || click_save {
            actions.push(Action::SaveCustomPreset(app.custom_preset_name.clone()));
        }
    });
    if !app.custom_presets.is_empty() {
        let presets: Vec<String> = app.custom_presets.iter().map(|c| c.name.clone()).collect();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (idx, name) in presets.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if widgets::chip(ui, &p, name, false, true)
                        .on_hover_text("Apply saved preset")
                        .clicked()
                    {
                        actions.push(Action::ApplyCustomPreset(idx));
                    }
                    if widgets::icon_button(ui, &p, Icon::Close, "Delete preset", false, 20.0)
                        .clicked()
                    {
                        actions.push(Action::DeleteCustomPreset(idx));
                    }
                });
            }
        });
    }

    widgets::divider(ui, &p);
    widgets::section_label(ui, &p, "Format", Some("single-source export"));
    let format_index = match app.export.format {
        OutputFormat::Video => 0,
        OutputFormat::Audio => 1,
        OutputFormat::Timeline => 2,
    };
    if let Some(index) =
        widgets::segmented(ui, &p, &["Video", "Audio", "Timeline"], format_index, 29.0)
    {
        let next = match index {
            0 => OutputFormat::Video,
            1 => OutputFormat::Audio,
            _ => OutputFormat::Timeline,
        };
        app.export.preset = ExportPreset::Custom;
        actions.push(Action::SetExportFormat(next));
    }

    match app.export.format {
        OutputFormat::Video => video_options(app, ui),
        OutputFormat::Audio => audio_options(app, ui),
        OutputFormat::Timeline => timeline_options(app, ui),
    }

    if app.export.format != OutputFormat::Timeline {
        widgets::divider(ui, &p);
        audio_render_options(app, ui);
    }

    widgets::divider(ui, &p);
    transform_and_timeline_options(app, ui);

    if app.export.format != OutputFormat::Timeline {
        container_and_engine_options(app, ui);
    }

    widgets::divider(ui, &p);
    let duration = app
        .active_item()
        .map(|media| media.duration())
        .unwrap_or(0.0);
    let kept = app
        .active_item()
        .and_then(|media| media.stats.as_ref().map(|stats| stats.kept))
        .unwrap_or(duration);
    let kept_label = if kept > 0.0 {
        util::format_duration(kept)
    } else {
        "source length".to_owned()
    };
    let summary = app.export.summary(kept);
    let (card, _) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
    theme::paint_card(ui.painter(), card, &p, 7);
    ui.painter().text(
        pos2(card.left() + 11.0, card.top() + 8.0),
        Align2::LEFT_TOP,
        "EXPORT PLAN",
        p.font_heading(8.0),
        p.faint,
    );
    ui.painter().text(
        pos2(card.left() + 11.0, card.top() + 21.0),
        Align2::LEFT_TOP,
        app.export.format_name(),
        p.font_heading(11.0),
        p.text_bright,
    );
    ui.painter().text(
        pos2(card.left() + 11.0, card.bottom() - 8.0),
        Align2::LEFT_BOTTOM,
        widgets::ellipsize(
            &summary,
            p.font_body(8.8),
            ui.painter(),
            card.width() - 22.0,
        ),
        p.font_body(8.8),
        p.muted,
    );
    ui.painter().text(
        pos2(card.right() - 11.0, card.top() + 21.0),
        Align2::RIGHT_TOP,
        kept_label,
        p.font_mono(10.0),
        p.success,
    );

    if let Some((has_v, has_a)) = app
        .active_item()
        .and_then(|m| m.meta.as_ref())
        .map(|m| (m.has_video, m.has_audio))
    {
        if let Ok(args) = app.export.render_args(&app.edit, has_v, has_a) {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("CLI command")
                        .font(p.font_mono(8.2))
                        .color(p.faint),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::chip(ui, &p, "Copy CLI", false, true)
                        .on_hover_text("Copy complete runnable auto-editor command to clipboard")
                        .clicked()
                    {
                        if let Some(cmd) = app.cli_command_preview() {
                            ui.ctx().copy_text(cmd);
                            app.notify("Copied full auto-editor CLI command.", ToastKind::Info);
                        }
                    }
                });
            });
            egui::CollapsingHeader::new(
                RichText::new("Generated CLI flags")
                    .font(p.font_mono(8.2))
                    .color(p.faint),
            )
            .id_salt("export-cli-preview")
            .default_open(false)
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(args.join(" "))
                            .font(p.font_mono(8.0))
                            .color(p.muted),
                    )
                    .wrap()
                    .selectable(true),
                );
            });
        }
    }

    if app.job.is_some() {
        render_card(app, ui, actions);
    }

    widgets::divider(ui, &p);
    queue_section(app, ui, actions);
}

fn video_options(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    widgets::section_label(ui, &p, "Container", None);
    let index = match app.export.container {
        Container::Mp4 => 0,
        Container::Mov => 1,
        Container::Mkv => 2,
    };
    if let Some(index) = widgets::segmented(ui, &p, &["MP4", "MOV", "MKV"], index, 27.0) {
        app.export.container = match index {
            0 => Container::Mp4,
            1 => Container::Mov,
            _ => Container::Mkv,
        };
        app.export.preset = ExportPreset::Custom;
        app.refresh_output_for_format();
    }

    widgets::section_label(ui, &p, "Video encoder", Some("--video-codec"));
    let codec_opts: Vec<(VideoCodec, &str)> =
        VideoCodec::ALL.iter().map(|c| (*c, c.label())).collect();
    if select_row(
        ui,
        &p,
        "Codec",
        "video-codec",
        &mut app.export.codec,
        &codec_opts,
    ) {
        app.export.preset = ExportPreset::Custom;
        // Hardware encoders (NVENC / AMF) default cleanly to Bitrate control.
        if app.export.codec.is_hardware() {
            app.export.rate_control = RateControlMode::Bitrate;
        }
    }

    widgets::section_label(ui, &p, "Rate control", Some("CRF vs bitrate"));
    let rc_idx = match app.export.rate_control {
        RateControlMode::Crf => 0,
        RateControlMode::Bitrate => 1,
    };
    if let Some(idx) =
        widgets::segmented(ui, &p, &["CRF (Quality)", "Bitrate (-b:v)"], rc_idx, 27.0)
    {
        app.export.rate_control = if idx == 0 {
            RateControlMode::Crf
        } else {
            RateControlMode::Bitrate
        };
        app.export.preset = ExportPreset::Custom;
    }

    match app.export.rate_control {
        RateControlMode::Crf => {
            if widgets::labeled_slider(
                ui,
                &p,
                SliderSpec {
                    label: "CRF (lower = sharper)",
                    min: 0.0,
                    max: 51.0,
                    step: 1.0,
                    accent: p.accent,
                },
                &mut app.export.crf,
                |value| format!("{value:.0}"),
            )
            .changed()
            {
                app.export.preset = ExportPreset::Custom;
            }
        }
        RateControlMode::Bitrate => {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Target bitrate")
                        .font(p.font_body(10.2))
                        .color(p.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::text_input(
                        ui,
                        &p,
                        "video-bitrate",
                        &mut app.export.video_bitrate,
                        "13M",
                        86.0,
                    )
                    .changed()
                    {
                        app.export.preset = ExportPreset::Custom;
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                for br in ["6M", "10M", "13M", "20M", "35M"] {
                    if widgets::chip(
                        ui,
                        &p,
                        br,
                        app.export.video_bitrate.eq_ignore_ascii_case(br),
                        true,
                    )
                    .clicked()
                    {
                        app.export.video_bitrate = br.to_owned();
                        app.export.preset = ExportPreset::Custom;
                    }
                }
            });
        }
    }

    let speed_opts: Vec<(EncoderSpeed, &str)> =
        EncoderSpeed::ALL.iter().map(|s| (*s, s.label())).collect();
    if select_row(
        ui,
        &p,
        "Preset (--preset)",
        "encoder-speed",
        &mut app.export.speed,
        &speed_opts,
    ) {
        app.export.preset = ExportPreset::Custom;
    }

    if app.export.codec.supports_h264_profile() {
        let prof_opts: Vec<(VideoProfile, &str)> = VideoProfile::ALL
            .iter()
            .map(|pr| (*pr, pr.label()))
            .collect();
        if select_row(
            ui,
            &p,
            "Profile (-vprofile)",
            "video-profile",
            &mut app.export.video_profile,
            &prof_opts,
        ) {
            app.export.preset = ExportPreset::Custom;
        }
    }

    let pix_opts: Vec<(PixelFormat, &str)> = PixelFormat::ALL
        .iter()
        .map(|pf| (*pf, pf.label()))
        .collect();
    if select_row(
        ui,
        &p,
        "Pixel format",
        "pixel-format",
        &mut app.export.pixel_format,
        &pix_opts,
    ) {
        app.export.preset = ExportPreset::Custom;
    }
}

fn audio_options(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    widgets::section_label(ui, &p, "Audio container", None);
    let index = match app.export.audio_container {
        AudioContainer::M4a => 0,
        AudioContainer::Mp3 => 1,
        AudioContainer::Wav => 2,
    };
    if let Some(index) = widgets::segmented(ui, &p, &["M4A", "MP3", "WAV"], index, 27.0) {
        app.export.audio_container = match index {
            0 => AudioContainer::M4a,
            1 => AudioContainer::Mp3,
            _ => AudioContainer::Wav,
        };
        app.export.preset = ExportPreset::Custom;
        app.refresh_output_for_format();
    }
    note(
        ui,
        &p,
        "Audio-only export drops the video stream (-vn) and renders the kept timeline.",
        p.faint,
    );
}

fn audio_render_options(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    widgets::section_label(ui, &p, "Audio rendering", Some("-anorm & -b:a"));
    let norm_idx = match app.export.audio_norm {
        AudioNorm::None => 0,
        AudioNorm::Ebu => 1,
        AudioNorm::Peak => 2,
    };
    if let Some(idx) = widgets::segmented(ui, &p, &["Norm Off", "EBU", "Peak"], norm_idx, 27.0) {
        app.export.audio_norm = match idx {
            0 => AudioNorm::None,
            1 => AudioNorm::Ebu,
            _ => AudioNorm::Peak,
        };
        app.export.preset = ExportPreset::Custom;
    }

    let br_opts: Vec<(AudioBitrate, &str)> =
        AudioBitrate::ALL.iter().map(|b| (*b, b.label())).collect();
    if select_row(
        ui,
        &p,
        "Audio bitrate (-b:a)",
        "audio-bitrate",
        &mut app.export.audio_bitrate,
        &br_opts,
    ) {
        app.export.preset = ExportPreset::Custom;
    }

    egui::CollapsingHeader::new(
        RichText::new("Audio codec, rate & layout")
            .font(p.font_heading(9.6))
            .color(p.muted),
    )
    .id_salt("export-audio-advanced")
    .default_open(false)
    .show(ui, |ui| {
        let codec_opts: Vec<(AudioCodec, &str)> =
            AudioCodec::ALL.iter().map(|c| (*c, c.label())).collect();
        select_row(
            ui,
            &p,
            "Audio codec (-c:a)",
            "audio-codec",
            &mut app.export.audio_codec,
            &codec_opts,
        );
        let sr_opts: Vec<(SampleRate, &str)> =
            SampleRate::ALL.iter().map(|s| (*s, s.label())).collect();
        select_row(
            ui,
            &p,
            "Sample rate (-ar)",
            "sample-rate",
            &mut app.export.sample_rate,
            &sr_opts,
        );
        let layout_opts: Vec<(AudioLayout, &str)> =
            AudioLayout::ALL.iter().map(|l| (*l, l.label())).collect();
        select_row(
            ui,
            &p,
            "Channel layout",
            "audio-layout",
            &mut app.export.audio_layout,
            &layout_opts,
        );
        widgets::toggle(
            ui,
            &p,
            "Mix audio streams (--mix-audio-streams)",
            &mut app.export.mix_audio_streams,
        );
    });
}

fn transform_and_timeline_options(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    let customized = app.export.resolution != ResolutionPreset::Source
        || app.export.frame_rate != FrameRatePreset::Source
        || (app.export.scale - 1.0).abs() > 0.01
        || app.export.gop > 0
        || !app.export.background.is_empty();

    egui::CollapsingHeader::new(
        RichText::new("Resolution, FPS, Scale & GOP")
            .font(p.font_heading(9.6))
            .color(if customized { p.accent } else { p.muted }),
    )
    .id_salt("export-transform")
    .default_open(customized)
    .show(ui, |ui| {
        let res_opts: Vec<(ResolutionPreset, &str)> = ResolutionPreset::ALL
            .iter()
            .map(|r| (*r, r.label()))
            .collect();
        select_row(
            ui,
            &p,
            "Resolution (-res)",
            "export-res",
            &mut app.export.resolution,
            &res_opts,
        );

        let fps_opts: Vec<(FrameRatePreset, &str)> = FrameRatePreset::ALL
            .iter()
            .map(|f| (*f, f.label()))
            .collect();
        select_row(
            ui,
            &p,
            "Frame rate (-fps)",
            "export-fps",
            &mut app.export.frame_rate,
            &fps_opts,
        );

        if app.export.format == OutputFormat::Video {
            widgets::labeled_slider(
                ui,
                &p,
                SliderSpec {
                    label: "Scale (--scale)",
                    min: 0.25,
                    max: 2.0,
                    step: 0.05,
                    accent: p.accent,
                },
                &mut app.export.scale,
                |v| format!("{v:.2}×"),
            );
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Keyframe GOP (-g, 0=Auto)")
                        .font(p.font_body(10.0))
                        .color(p.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(egui::DragValue::new(&mut app.export.gop).range(0..=600));
                });
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Background (-bg)")
                        .font(p.font_body(10.0))
                        .color(p.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    widgets::text_input(
                        ui,
                        &p,
                        "export-bg",
                        &mut app.export.background,
                        "#000000",
                        88.0,
                    );
                });
            });
        }
    });
}

fn container_and_engine_options(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    egui::CollapsingHeader::new(
        RichText::new("Container & engine flags")
            .font(p.font_heading(9.6))
            .color(p.muted),
    )
    .id_salt("export-container-flags")
    .default_open(false)
    .show(ui, |ui| {
        if app.export.format == OutputFormat::Video {
            widgets::toggle(
                ui,
                &p,
                "Faststart (+faststart web)",
                &mut app.export.faststart,
            );
            widgets::toggle(ui, &p, "Fragmented MP4/MOV", &mut app.export.fragmented);
            widgets::toggle(
                ui,
                &p,
                "Disable fast seeking (--no-seek)",
                &mut app.export.no_seek,
            );
            widgets::toggle(
                ui,
                &p,
                "Force full re-encode (--no-partial-lossless)",
                &mut app.export.no_partial_lossless,
            );
        }
        widgets::toggle(ui, &p, "Write marker chapters", &mut app.export.chapters);
    });
}

fn timeline_options(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    widgets::section_label(ui, &p, "Timeline format", Some("--export"));
    let options: Vec<(TimelineFormat, &str)> = TimelineFormat::ALL
        .iter()
        .map(|format| (*format, format.label()))
        .collect();
    if widgets::select(
        ui,
        &p,
        "timeline-format",
        &mut app.export.timeline_format,
        &options,
        ui.available_width(),
    ) {
        app.export.preset = ExportPreset::Custom;
        app.refresh_output_for_format();
    }
    if app.export.timeline_format == TimelineFormat::ClipSequence {
        let index = match app.export.container {
            Container::Mp4 => 0,
            Container::Mov => 1,
            Container::Mkv => 2,
        };
        if let Some(index) = widgets::segmented(ui, &p, &["MP4", "MOV", "MKV"], index, 27.0) {
            app.export.container = match index {
                0 => Container::Mp4,
                1 => Container::Mov,
                _ => Container::Mkv,
            };
            app.refresh_output_for_format();
        }
        note(
            ui,
            &p,
            "Exports each kept segment as its own numbered clip file (name-0, name-1, ...).",
            p.faint,
        );
    } else {
        note(
            ui,
            &p,
            "Writes an edit decision list referencing the source media. Zero re-encoding; open in Premiere Pro, Resolve, Final Cut Pro, Shotcut, or Kdenlive.",
            p.faint,
        );
    }
}
