use super::{note, select_row};
use crate::model::{
    ActiveAction, AudioStreamSel, DetectionMethod, InactiveAction, MarkerColor, MediaMeta, Preset,
    SpeedRange, TimeSpan, TimelineMarker, TransitionKind,
};
use crate::state::{Action, App};
use crate::ui::icons::Icon;
use crate::ui::theme::{self, alpha, Palette};
use crate::ui::widgets::{self, ButtonKind, SliderSpec};
use crate::util;
use egui::{pos2, vec2, Align, Align2, CornerRadius, Layout, Rect, RichText, Sense, Ui};

pub(super) fn edit_tab(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>) {
    let p = app.palette;
    if let Some(meta) = app.active_item().and_then(|media| media.meta.as_ref()) {
        source_summary(ui, &p, meta);
    }

    let preset_trailing = if app.edit.preset == Preset::Custom {
        "custom"
    } else {
        "one-click presets"
    };
    widgets::section_label(ui, &p, "Preset", Some(preset_trailing));
    for row in Preset::ALL.chunks(2) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for preset in row {
                if widgets::chip(ui, &p, preset.label(), app.edit.preset == *preset, true).clicked()
                {
                    app.edit.apply_preset(*preset);
                }
            }
        });
    }

    widgets::divider(ui, &p);

    widgets::section_label(ui, &p, "Detection", Some("--edit"));
    let method_options: Vec<(DetectionMethod, &str)> = DetectionMethod::ALL
        .iter()
        .map(|m| (*m, m.label()))
        .collect();
    if select_row(
        ui,
        &p,
        "Method",
        "detect-method",
        &mut app.edit.method,
        &method_options,
    ) {
        app.edit.preset = Preset::Custom;
    }

    match app.edit.method {
        DetectionMethod::Audio | DetectionMethod::AudioOrMotion => {
            if widgets::labeled_slider(
                ui,
                &p,
                SliderSpec {
                    label: "Audio threshold",
                    min: 0.5,
                    max: 30.0,
                    step: 0.5,
                    accent: p.cyan,
                },
                &mut app.edit.audio_threshold,
                |value| format!("{value:.1}%"),
            )
            .changed()
            {
                app.edit.preset = Preset::Custom;
            }
            let stream_opts: Vec<(AudioStreamSel, &str)> = AudioStreamSel::ALL
                .iter()
                .map(|s| (*s, s.label()))
                .collect();
            if select_row(
                ui,
                &p,
                "Audio stream",
                "audio-stream-sel",
                &mut app.edit.audio_stream,
                &stream_opts,
            ) {
                app.edit.preset = Preset::Custom;
            }
            if app.edit.method == DetectionMethod::AudioOrMotion
                && widgets::labeled_slider(
                    ui,
                    &p,
                    SliderSpec {
                        label: "Motion threshold",
                        min: 0.005,
                        max: 0.25,
                        step: 0.005,
                        accent: p.purple,
                    },
                    &mut app.edit.motion_threshold,
                    |value| format!("{value:.3}"),
                )
                .changed()
            {
                app.edit.preset = Preset::Custom;
            }
        }
        DetectionMethod::Motion => {
            if widgets::labeled_slider(
                ui,
                &p,
                SliderSpec {
                    label: "Motion threshold",
                    min: 0.005,
                    max: 0.25,
                    step: 0.005,
                    accent: p.purple,
                },
                &mut app.edit.motion_threshold,
                |value| format!("{value:.3}"),
            )
            .changed()
            {
                app.edit.preset = Preset::Custom;
            }
        }
        DetectionMethod::Subtitle => {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Pattern")
                        .font(p.font_body(10.4))
                        .color(p.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::text_input(
                        ui,
                        &p,
                        "subtitle-pattern",
                        &mut app.edit.subtitle_pattern,
                        "regex e.g. \\[Music\\]",
                        164.0,
                    )
                    .changed()
                    {
                        app.edit.preset = Preset::Custom;
                    }
                });
            });
        }
        DetectionMethod::Custom => {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Expr").font(p.font_body(10.4)).color(p.muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::text_input(
                        ui,
                        &p,
                        "custom-edit-expr",
                        &mut app.edit.custom_expr,
                        "audio:threshold=6%",
                        196.0,
                    )
                    .changed()
                    {
                        app.edit.preset = Preset::Custom;
                    }
                });
            });
        }
        DetectionMethod::All | DetectionMethod::None => {
            let msg = if app.edit.method == DetectionMethod::All {
                "Keeps entire timeline unless overridden by Cut-Out ranges."
            } else {
                "Cuts entire timeline unless overridden by Keep (Add-In) ranges."
            };
            ui.label(RichText::new(msg).font(p.font_body(9.2)).color(p.faint));
        }
    }

    widgets::divider(ui, &p);
    widgets::section_label(ui, &p, "Timing", Some("--margin & --smooth"));
    if widgets::labeled_slider(
        ui,
        &p,
        SliderSpec {
            label: "Margin before",
            min: 0.0,
            max: 2.0,
            step: 0.05,
            accent: p.accent,
        },
        &mut app.edit.margin_before,
        |value| format!("{value:.2}s"),
    )
    .changed()
    {
        app.edit.preset = Preset::Custom;
    }
    if widgets::labeled_slider(
        ui,
        &p,
        SliderSpec {
            label: "Margin after",
            min: 0.0,
            max: 2.0,
            step: 0.05,
            accent: p.accent,
        },
        &mut app.edit.margin_after,
        |value| format!("{value:.2}s"),
    )
    .changed()
    {
        app.edit.preset = Preset::Custom;
    }
    if widgets::labeled_slider(
        ui,
        &p,
        SliderSpec {
            label: "Minimum cut",
            min: 0.0,
            max: 1.5,
            step: 0.05,
            accent: p.purple,
        },
        &mut app.edit.smooth_min_cut,
        |value| format!("{value:.2}s"),
    )
    .changed()
    {
        app.edit.preset = Preset::Custom;
    }
    if widgets::labeled_slider(
        ui,
        &p,
        SliderSpec {
            label: "Minimum clip",
            min: 0.0,
            max: 1.5,
            step: 0.05,
            accent: p.purple,
        },
        &mut app.edit.smooth_min_clip,
        |value| format!("{value:.2}s"),
    )
    .changed()
    {
        app.edit.preset = Preset::Custom;
    }

    widgets::divider(ui, &p);
    widgets::section_label(ui, &p, "Actions", Some("segment behavior"));
    if select_row(
        ui,
        &p,
        "When inactive",
        "when-inactive",
        &mut app.edit.when_inactive,
        &[
            (InactiveAction::Cut, "Cut"),
            (InactiveAction::Mute, "Mute (volume 0)"),
            (InactiveAction::Speed2, "Speed 2×"),
            (InactiveAction::Speed4, "Speed 4×"),
            (InactiveAction::Keep, "Keep"),
        ],
    ) {
        app.edit.preset = Preset::Custom;
    }
    if select_row(
        ui,
        &p,
        "When active",
        "when-active",
        &mut app.edit.when_active,
        &[
            (ActiveAction::Keep, "Keep"),
            (ActiveAction::Speed15, "Speed 1.5×"),
            (ActiveAction::Speed2, "Speed 2×"),
        ],
    ) {
        app.edit.preset = Preset::Custom;
    }

    widgets::divider(ui, &p);
    transitions_section(app, ui);

    widgets::divider(ui, &p);
    ranges_and_markers_section(app, ui);

    widgets::divider(ui, &p);
    widgets::section_label(ui, &p, "Streams & Cache", None);
    widgets::toggle(ui, &p, "Include video", &mut app.edit.keep_video);
    widgets::toggle(ui, &p, "Include audio", &mut app.edit.keep_audio);
    widgets::toggle(ui, &p, "Include subtitles", &mut app.edit.keep_subtitles);
    widgets::toggle(ui, &p, "Include data streams", &mut app.edit.keep_data);
    widgets::toggle(ui, &p, "Use analysis cache", &mut app.edit.use_cache);

    widgets::divider(ui, &p);
    analysis_section(app, ui, actions);

    ui.add_space(2.0);
    ui.label(
        RichText::new(format!("CLI   {}", app.edit.analysis_args().join(" ")))
            .font(p.font_mono(7.8))
            .color(p.faint),
    );
}

fn transitions_section(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    egui::CollapsingHeader::new(
        RichText::new("Transitions (--transition)")
            .font(p.font_heading(10.0))
            .color(if app.edit.transition.enabled {
                p.accent
            } else {
                p.text
            }),
    )
    .id_salt("inspector-transitions")
    .default_open(app.edit.transition.enabled)
    .show(ui, |ui| {
        widgets::toggle(
            ui,
            &p,
            "Enable cut transitions",
            &mut app.edit.transition.enabled,
        );
        if app.edit.transition.enabled {
            let opts: Vec<(TransitionKind, &str)> = TransitionKind::ALL
                .iter()
                .map(|k| (*k, k.label()))
                .collect();
            select_row(
                ui,
                &p,
                "Kind",
                "transition-kind",
                &mut app.edit.transition.kind,
                &opts,
            );
            widgets::labeled_slider(
                ui,
                &p,
                SliderSpec {
                    label: "Duration",
                    min: 0.05,
                    max: 2.0,
                    step: 0.05,
                    accent: p.accent,
                },
                &mut app.edit.transition.duration,
                |v| format!("{v:.2}s"),
            );
            widgets::labeled_slider(
                ui,
                &p,
                SliderSpec {
                    label: "Min cut gap",
                    min: 0.0,
                    max: 5.0,
                    step: 0.25,
                    accent: p.muted,
                },
                &mut app.edit.transition.min_cut,
                |v| format!("{v:.2}s"),
            );
        }
    });
}

fn ranges_and_markers_section(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    let total_overrides = app.edit.cut_outs.len()
        + app.edit.add_ins.len()
        + app.edit.speed_ranges.len()
        + app.edit.markers.len();
    let title = if total_overrides > 0 {
        format!("Ranges & Markers ({total_overrides})")
    } else {
        "Ranges & Markers".to_owned()
    };

    egui::CollapsingHeader::new(
        RichText::new(title)
            .font(p.font_heading(10.0))
            .color(if total_overrides > 0 { p.cyan } else { p.text }),
    )
    .id_salt("inspector-ranges-markers")
    .default_open(total_overrides > 0)
    .show(ui, |ui| {
        let ph = app.playhead;
        let dur = app.active_item().map(|m| m.duration()).unwrap_or(0.0);
        let default_end = if dur > 0.0 {
            (ph + 5.0).min(dur)
        } else {
            ph + 5.0
        };
        let ph_str = format!("{ph:.1}s");
        let end_str = format!("{default_end:.1}s");

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
            if widgets::chip(ui, &p, "+ Cut-Out", false, app.edit.cut_outs.len() < 64).clicked() {
                app.edit.cut_outs.push(TimeSpan {
                    start: ph_str.clone(),
                    end: end_str.clone(),
                });
            }
            if widgets::chip(ui, &p, "+ Keep (Add-In)", false, app.edit.add_ins.len() < 64).clicked() {
                app.edit.add_ins.push(TimeSpan {
                    start: ph_str.clone(),
                    end: end_str.clone(),
                });
            }
            if widgets::chip(ui, &p, "+ Speed", false, app.edit.speed_ranges.len() < 64).clicked() {
                app.edit.speed_ranges.push(SpeedRange {
                    speed: 2.0,
                    start: ph_str.clone(),
                    end: end_str.clone(),
                });
            }
            if widgets::chip(ui, &p, "+ Marker", false, app.edit.markers.len() < 128).clicked() {
                let n = app.edit.markers.len() + 1;
                app.edit.markers.push(TimelineMarker {
                    time: ph_str.clone(),
                    name: format!("Chapter {n}"),
                    color: MarkerColor::Blue,
                });
            }
        });

        edit_span_list(ui, &p, "Cut-Out", "cut-out", &mut app.edit.cut_outs);
        edit_span_list(ui, &p, "Keep", "add-in", &mut app.edit.add_ins);

        let mut remove_speed = None;
        for (i, sr) in app.edit.speed_ranges.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Speed").font(p.font_mono(8.6)).color(p.cyan));
                ui.add(
                    egui::DragValue::new(&mut sr.speed)
                        .speed(0.1)
                        .range(0.25..=16.0)
                        .suffix("×"),
                );
                widgets::text_input(ui, &p, &format!("sr-s-{i}"), &mut sr.start, "start", 56.0);
                widgets::text_input(ui, &p, &format!("sr-e-{i}"), &mut sr.end, "end", 56.0);
                if widgets::icon_button(ui, &p, Icon::Close, "Remove speed range", false, 20.0)
                    .clicked()
                {
                    remove_speed = Some(i);
                }
            });
        }
        if let Some(idx) = remove_speed {
            app.edit.speed_ranges.remove(idx);
        }

        let mut remove_marker = None;
        let color_opts: Vec<(MarkerColor, &str)> =
            MarkerColor::ALL.iter().map(|c| (*c, c.label())).collect();
        for (i, m) in app.edit.markers.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                widgets::text_input(ui, &p, &format!("mk-t-{i}"), &mut m.time, "time", 52.0);
                widgets::text_input(ui, &p, &format!("mk-n-{i}"), &mut m.name, "label", 82.0);
                widgets::select(ui, &p, ("mk-c", i), &mut m.color, &color_opts, 68.0);
                if widgets::icon_button(ui, &p, Icon::Close, "Remove marker", false, 20.0).clicked()
                {
                    remove_marker = Some(i);
                }
            });
        }
        if let Some(idx) = remove_marker {
            app.edit.markers.remove(idx);
        }
    });
}

fn edit_span_list(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    id_prefix: &str,
    list: &mut Vec<TimeSpan>,
) {
    let mut remove_idx = None;
    for (i, span) in list.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).font(p.font_mono(8.6)).color(p.muted));
            widgets::text_input(
                ui,
                p,
                &format!("{id_prefix}-s-{i}"),
                &mut span.start,
                "start",
                70.0,
            );
            ui.label(RichText::new("→").font(p.font_body(9.5)).color(p.faint));
            widgets::text_input(
                ui,
                p,
                &format!("{id_prefix}-e-{i}"),
                &mut span.end,
                "end",
                70.0,
            );
            if widgets::icon_button(ui, p, Icon::Close, "Remove range", false, 20.0).clicked() {
                remove_idx = Some(i);
            }
        });
    }
    if let Some(idx) = remove_idx {
        list.remove(idx);
    }
}

fn source_summary(ui: &mut Ui, p: &Palette, meta: &MediaMeta) {
    let mut video: Vec<String> = Vec::new();
    if meta.has_video {
        if !meta.video_codec.is_empty() {
            video.push(meta.video_codec.to_uppercase());
        }
        video.push(meta.resolution());
        video.push(meta.fps_label());
        if !meta.pixel_format.is_empty() {
            video.push(meta.pixel_format.clone());
        }
        ui.label(
            RichText::new(video.join("  ·  "))
                .font(p.font_mono(8.2))
                .color(p.muted),
        );
    }

    let mut audio: Vec<String> = Vec::new();
    if meta.has_audio {
        let mut track = if meta.audio_codec.is_empty() {
            "AUDIO".to_owned()
        } else {
            meta.audio_codec.to_uppercase()
        };
        if !meta.audio_layout.is_empty() {
            track.push(' ');
            track.push_str(&meta.audio_layout);
        }
        if meta.sample_rate > 0 {
            track.push_str(&format!(" · {} kHz", meta.sample_rate / 1000));
        }
        audio.push(track);
    }
    if meta.bitrate > 0 {
        audio.push(format!("{:.0} kb/s", meta.bitrate as f64 / 1000.0));
    }
    audio.push(meta.size_label());
    ui.label(
        RichText::new(audio.join("  ·  "))
            .font(p.font_mono(8.2))
            .color(p.faint),
    );
}

fn analysis_section(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>) {
    let p = app.palette;
    let snapshot = app.active_item().map(|media| {
        (
            media.analyzing,
            media.meta.is_some(),
            media.analysis_error.clone(),
            media.stats.clone(),
            media.has_analysis(),
            app.active_has_stale_cuts(),
        )
    });

    widgets::section_label(ui, &p, "Cut analysis", Some("v3 cut map"));

    let Some((analyzing, has_meta, error, stats, has_analysis, stale)) = snapshot else {
        note(
            ui,
            &p,
            "Select a clip to build a cut map. Analysis runs in the background.",
            p.faint,
        );
        return;
    };

    if analyzing {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        theme::paint_card(ui.painter(), rect, &p, 7);
        widgets::dot(
            ui.painter(),
            pos2(rect.left() + 14.0, rect.top() + 18.0),
            2.8,
            p.cyan,
        );
        ui.painter().text(
            pos2(rect.left() + 24.0, rect.top() + 12.0),
            Align2::LEFT_TOP,
            "Analysing cuts & audio levels…",
            p.font_heading(9.8),
            p.text,
        );
        ui.painter().text(
            pos2(rect.left() + 24.0, rect.top() + 28.0),
            Align2::LEFT_TOP,
            "Timeline updates when complete.",
            p.font_body(8.6),
            p.faint,
        );
        let bar = Rect::from_min_size(
            pos2(rect.left() + 14.0, rect.bottom() - 12.0),
            vec2(rect.width() - 28.0, 3.0),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), alpha(p.text_bright, 18));
        let sweep = (app.frame_time * 0.45).fract() as f32;
        let x = bar.left() + bar.width() * sweep;
        ui.painter().rect_filled(
            Rect::from_min_max(
                pos2((x - 42.0).max(bar.left()), bar.top()),
                pos2(x.min(bar.right()), bar.bottom()),
            ),
            CornerRadius::same(2),
            p.cyan,
        );
    } else if let Some(stats) = stats {
        ui.columns(3, |columns| {
            widgets::stat_tile(
                &mut columns[0],
                &p,
                "Output",
                &util::format_duration(stats.kept),
                p.success,
            );
            widgets::stat_tile(
                &mut columns[1],
                &p,
                "Removed",
                &format!("{:.0}%", stats.percent_removed),
                p.warning,
            );
            widgets::stat_tile(
                &mut columns[2],
                &p,
                "Clips",
                &format!("{}", stats.clips),
                p.accent,
            );
        });
        ui.label(
            RichText::new(format!(
                "Out {:.2}s of {:.2}s · {} clips · {:.2} fps",
                stats.kept,
                stats.kept + stats.removed,
                stats.clips,
                stats.fps
            ))
            .font(p.font_mono(7.8))
            .color(p.faint),
        );
    } else if !has_analysis && has_meta {
        note(
            ui,
            &p,
            "No cut map yet. Run analysis to preview cuts on the timeline.",
            p.faint,
        );
    }

    if let Some(error) = error {
        note(ui, &p, &error, p.danger);
    }
    if stale && !analyzing {
        note(
            ui,
            &p,
            "Settings changed. Re-analyse to refresh the cut map.",
            p.warning,
        );
    }

    widgets::toggle(
        ui,
        &p,
        "Auto re-analyse after edits",
        &mut app.auto_reanalyze,
    );

    let label = if analyzing {
        "Analysing…"
    } else if has_analysis {
        "Re-analyse cuts"
    } else {
        "Analyse timeline"
    };
    let enabled = has_meta && !analyzing && app.job.is_none();
    if widgets::button(
        ui,
        &p,
        label,
        Some(Icon::Scissors),
        if stale {
            ButtonKind::Primary
        } else {
            ButtonKind::Secondary
        },
        enabled,
        true,
    )
    .clicked()
    {
        actions.push(Action::Analyze);
    }
}
