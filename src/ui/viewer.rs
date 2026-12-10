use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};

use crate::model::SegmentKind;
use crate::state::{Action, App};
use crate::ui::icons::{self, Icon};
use crate::ui::scoped;
use crate::ui::theme::{self, alpha, mix, Palette};
use crate::ui::widgets::{self, ButtonKind};
use crate::util;

struct ViewerSnapshot {
    id: u64,
    name: String,
    duration: f64,
    fps: f64,
    extension: String,
    resolution: Option<String>,
    audio_only: bool,
    analyzing: bool,
    clips: Option<usize>,
    playhead_state: PlayheadState,
}

enum PlayheadState {
    Unanalyzed,
    Kept(usize, SegmentKind),
    Removed,
}

struct RenderOverlay<'a> {
    label: &'a str,
    done: f64,
    total: f64,
    eta: f64,
}

pub fn show(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>, rect: Rect) {
    let p = app.palette;
    theme::paint_panel(ui.painter(), rect, &p, 8, None);
    let inner = rect.shrink2(vec2(12.0, 8.0));

    let preview_time = app.preview_target_time();
    let snapshot = app.active_item().map(|media| {
        let playhead_state = if !media.has_analysis() {
            PlayheadState::Unanalyzed
        } else if let Some((idx, kind)) = media.status_at(preview_time) {
            PlayheadState::Kept(idx, kind)
        } else {
            PlayheadState::Removed
        };
        ViewerSnapshot {
            id: media.id,
            name: media.name.clone(),
            duration: media.duration(),
            fps: media.fps(),
            extension: media.extension(),
            resolution: media.meta.as_ref().map(|meta| meta.resolution()),
            audio_only: media.is_audio_only(),
            analyzing: media.analyzing,
            clips: media.stats.as_ref().map(|stats| stats.clips),
            playhead_state,
        }
    });
    let has_media = snapshot.is_some();

    let header = Rect::from_min_max(inner.min, pos2(inner.right(), inner.top() + 26.0));
    let title_galley =
        ui.painter()
            .layout_no_wrap("Viewer".to_owned(), p.font_heading(13.5), p.text_bright);
    let title_pos = pos2(
        header.left(),
        header.center().y - title_galley.size().y / 2.0,
    );
    let title_right = header.left() + title_galley.size().x;
    ui.painter().galley(title_pos, title_galley, p.text_bright);

    let spec_label = match &snapshot {
        Some(s) => match &s.resolution {
            Some(res) if res != "—" => format!("{res} · {:.2} fps", s.fps),
            _ => format!("{} · {:.0} fps", s.extension, s.fps),
        },
        None => "Standby".to_owned(),
    };
    ui.painter().text(
        pos2(title_right + 10.0, header.center().y),
        Align2::LEFT_CENTER,
        spec_label,
        p.font_mono(8.8),
        p.muted,
    );

    scoped(
        ui,
        Rect::from_min_max(
            pos2(
                (header.right() - 320.0).max(header.left() + 140.0),
                header.top(),
            ),
            header.max,
        ),
        Layout::right_to_left(Align::Center),
        |ui| {
            let (badge_text, color) = if app.job.is_some() {
                ("RENDERING", p.warning)
            } else if snapshot.as_ref().map(|m| m.analyzing).unwrap_or(false) {
                ("ANALYSING", p.cyan)
            } else if has_media {
                ("READY", p.success)
            } else {
                ("IDLE", p.faint)
            };
            let galley =
                ui.painter()
                    .layout_no_wrap(badge_text.to_owned(), p.font_heading(8.0), color);
            let (badge, _) =
                ui.allocate_exact_size(vec2(galley.size().x + 16.0, 17.0), Sense::hover());
            ui.painter().rect_filled(
                badge,
                CornerRadius::same(4),
                alpha(color, if p.dark { 28 } else { 20 }),
            );
            ui.painter().rect_stroke(
                badge,
                CornerRadius::same(4),
                Stroke::new(1.0, alpha(color, 80)),
                StrokeKind::Inside,
            );
            theme::text_center(ui.painter(), badge, badge_text, p.font_heading(8.0), color);

            ui.add_space(6.0);
            if widgets::chip(ui, &p, "Preview Cuts", app.preview_cuts, true)
                .on_hover_text(
                    "Skip removed silence/cuts and apply speed segments during playback (P)",
                )
                .clicked()
            {
                actions.push(Action::TogglePreviewCuts);
            }
            if app.playing && (app.shuttle_rate - 1.0).abs() > 0.05 {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!("{:.1}×", app.shuttle_rate))
                        .font(p.font_mono(9.0))
                        .color(p.cyan),
                );
            }
        },
    );

    let content = Rect::from_min_max(pos2(inner.left(), header.bottom() + 4.0), inner.max);
    let transport_h = 56.0;
    let stage_area = Rect::from_min_max(
        content.min,
        pos2(
            content.right(),
            (content.bottom() - transport_h).max(content.top() + 72.0),
        ),
    );

    let stage = stage_area;

    paint_stage(app, ui, &p, stage, snapshot.as_ref());

    if has_media && app.job.is_none() {
        let stage_resp = ui.interact(
            stage,
            ui.make_persistent_id("viewer-stage-click"),
            Sense::click(),
        );
        if stage_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if stage_resp.clicked() {
            actions.push(Action::TogglePlay);
        }
    }

    if let Some((label, done, total, eta)) = current_progress(app) {
        let overlay = RenderOverlay {
            label: &label,
            done,
            total,
            eta,
        };
        paint_render_overlay(app, ui, actions, &p, stage, &overlay);
    } else if !has_media {
        let button_rect = Rect::from_center_size(
            pos2(stage.center().x, stage.center().y + 56.0),
            vec2((stage.width() * 0.44).clamp(144.0, 200.0), 32.0),
        );
        scoped(
            ui,
            button_rect,
            Layout::left_to_right(Align::Center),
            |ui| {
                if widgets::button(
                    ui,
                    &p,
                    "Import media",
                    Some(Icon::Import),
                    ButtonKind::Primary,
                    true,
                    true,
                )
                .clicked()
                {
                    actions.push(Action::Import);
                }
            },
        );
    }

    // Scrub bar just below the video stage.
    let scrub_y = (stage.bottom() + 8.0).min(content.bottom() - 42.0);
    let scrub = Rect::from_min_max(
        pos2(stage.left() + 2.0, scrub_y),
        pos2(stage.right() - 2.0, scrub_y + 4.0),
    );
    paint_scrub(app, ui, &p, scrub);

    // FCP-inspired Transport + Timecode LCD row.
    let transport_y = content.bottom() - 18.0;
    let duration = snapshot.as_ref().map(|m| m.duration).unwrap_or(0.0);
    let fps = snapshot.as_ref().map(|m| m.fps).unwrap_or(30.0);

    // Left: Transport buttons (PrevCut, Start, Play/Pause, End, NextCut).
    let btn_base_x = stage.left() + 14.0;
    let prev_cut = transport_button(
        ui,
        &p,
        pos2(btn_base_x, transport_y),
        13.0,
        Icon::PrevCut,
        "Previous cut (Shift+Left)",
        has_media,
    );
    if prev_cut.clicked() && has_media {
        actions.push(Action::PrevCut);
    }
    let start = transport_button(
        ui,
        &p,
        pos2(btn_base_x + 28.0, transport_y),
        13.0,
        Icon::Start,
        "Jump to start (Home)",
        has_media,
    );
    if start.clicked() && has_media {
        actions.push(Action::SeekStart);
    }
    let play = play_button(
        ui,
        &p,
        pos2(btn_base_x + 60.0, transport_y),
        app.playing,
        has_media,
    );
    if play.clicked() && has_media {
        actions.push(Action::TogglePlay);
    }
    let end = transport_button(
        ui,
        &p,
        pos2(btn_base_x + 92.0, transport_y),
        13.0,
        Icon::End,
        "Jump to end (End)",
        has_media,
    );
    if end.clicked() && has_media {
        actions.push(Action::SeekEnd);
    }
    let next_cut = transport_button(
        ui,
        &p,
        pos2(btn_base_x + 120.0, transport_y),
        13.0,
        Icon::NextCut,
        "Next cut (Shift+Right)",
        has_media,
    );
    if next_cut.clicked() && has_media {
        actions.push(Action::NextCut);
    }

    // Center: FCP Recessed Timecode LCD Pill (shows Skimmer time in silver when skimming).
    let tc_text = util::format_timecode(preview_time, fps);
    if stage.width() > 330.0 {
        widgets::timecode_lcd(
            ui.painter(),
            pos2(stage.center().x, transport_y),
            &tc_text,
            &p,
            has_media,
            app.is_skimming(),
            vec2(112.0, 24.0),
        );
    }

    // Right: Output duration + compact audio volume/mute controls.
    let right_text = if let Some(kept) = app
        .active_item()
        .and_then(|m| m.stats.as_ref().map(|s| s.kept))
    {
        format!(
            "OUT {} / {}",
            util::format_duration(kept),
            util::format_duration(duration)
        )
    } else {
        format!("DUR {}", util::format_timecode(duration, fps))
    };
    let right_cluster =
        Rect::from_center_size(pos2(stage.right() - 106.0, transport_y), vec2(212.0, 26.0));
    if stage.width() > 548.0 {
        scoped(
            ui,
            right_cluster,
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    egui::RichText::new(&right_text)
                        .font(p.font_mono(8.6))
                        .color(p.muted),
                );
                paint_volume_bar(ui, &p, &mut app.audio_volume, app.audio_muted);
                let mute_icon = if app.audio_muted || app.audio_volume <= 0.001 {
                    Icon::Muted
                } else {
                    Icon::Speaker
                };
                if widgets::icon_button(
                    ui,
                    &p,
                    mute_icon,
                    "Mute / Unmute preview audio",
                    app.audio_muted,
                    22.0,
                )
                .clicked()
                {
                    actions.push(Action::ToggleAudioMute);
                }
            },
        );
    } else if stage.width() > 380.0 {
        let compact_cluster =
            Rect::from_center_size(pos2(stage.right() - 74.0, transport_y), vec2(148.0, 26.0));
        scoped(
            ui,
            compact_cluster,
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(
                    egui::RichText::new(&right_text)
                        .font(p.font_mono(8.4))
                        .color(p.muted),
                );
                let mute_icon = if app.audio_muted || app.audio_volume <= 0.001 {
                    Icon::Muted
                } else {
                    Icon::Speaker
                };
                if widgets::icon_button(
                    ui,
                    &p,
                    mute_icon,
                    "Mute / Unmute preview audio",
                    app.audio_muted,
                    22.0,
                )
                .clicked()
                {
                    actions.push(Action::ToggleAudioMute);
                }
            },
        );
    } else {
        ui.painter().text(
            pos2(stage.right() - 4.0, transport_y),
            Align2::RIGHT_CENTER,
            right_text,
            p.font_mono(8.6),
            p.muted,
        );
    }
}

fn paint_volume_bar(ui: &mut Ui, p: &Palette, volume: &mut f32, muted: bool) {
    let (rect, resp) = ui.allocate_exact_size(vec2(46.0, 16.0), Sense::click_and_drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            *volume = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        }
    }
    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
    ui.painter()
        .rect_filled(track, CornerRadius::same(2), p.input);
    let level = if muted { 0.0 } else { volume.clamp(0.0, 1.0) };
    if level > 0.01 {
        let fill = Rect::from_min_max(
            track.left_top(),
            pos2(track.left() + track.width() * level, track.bottom()),
        );
        ui.painter().rect_filled(
            fill,
            CornerRadius::same(2),
            if muted { p.faint } else { p.accent },
        );
    }
    let kx = track.left() + track.width() * level;
    ui.painter()
        .circle_filled(pos2(kx, track.center().y), 4.5, p.text_bright);
}

fn paint_stage(app: &App, ui: &mut Ui, p: &Palette, stage: Rect, media: Option<&ViewerSnapshot>) {
    let painter = ui.painter();
    painter.rect_filled(stage, CornerRadius::same(6), p.stage);

    let clipped = painter.with_clip_rect(stage.shrink(1.0));

    let preview_tex = app
        .active_preview_texture()
        .map(|(tex, is_thumb)| (tex.id(), tex.resolution_vec2(), is_thumb));
    let stage_hover = ui.rect_contains_pointer(stage);

    if let Some(snap) = media {
        let has_frame = if let Some((tex_id, tex_size, _is_thumb)) = preview_tex {
            let video_rect = fit_aspect_rect(stage.shrink(1.0), tex_size);
            clipped.image(
                tex_id,
                video_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            true
        } else {
            false
        };

        if !has_frame {
            // Subtle broadcast safe-area corners + standby reticle only when no decoded video frame is present.
            let guide = stage.shrink(16.0);
            let guide_color = alpha(Color32::WHITE, 20);
            for (a, b) in [
                (guide.left_top(), pos2(guide.left() + 16.0, guide.top())),
                (guide.left_top(), pos2(guide.left(), guide.top() + 16.0)),
                (pos2(guide.right() - 16.0, guide.top()), guide.right_top()),
                (guide.right_top(), pos2(guide.right(), guide.top() + 16.0)),
                (
                    pos2(guide.left(), guide.bottom() - 16.0),
                    guide.left_bottom(),
                ),
                (
                    guide.left_bottom(),
                    pos2(guide.left() + 16.0, guide.bottom()),
                ),
                (
                    pos2(guide.right(), guide.bottom() - 16.0),
                    guide.right_bottom(),
                ),
                (
                    pos2(guide.right() - 16.0, guide.bottom()),
                    guide.right_bottom(),
                ),
            ] {
                clipped.line_segment([a, b], Stroke::new(1.0, guide_color));
            }

            let center = stage.center();
            let radius = (stage.height() * 0.16).clamp(30.0, 68.0);
            for i in 0..4 {
                let f = i as f32 / 4.0;
                clipped.circle_stroke(
                    center,
                    radius * (0.42 + f * 0.58),
                    Stroke::new(1.0, alpha(Color32::WHITE, 14)),
                );
            }
            clipped.circle_filled(center, 2.0, alpha(p.playhead, 120));

            if snap.audio_only {
                theme::text_center(
                    &clipped,
                    Rect::from_center_size(
                        pos2(center.x, center.y + radius + 22.0),
                        vec2(stage.width(), 20.0),
                    ),
                    "Audio-only clip",
                    p.font_body(10.0),
                    Color32::from_rgb(166, 172, 186),
                );
            } else if let Some(err) = app.preview_errors.get(&snap.id) {
                theme::text_center(
                    &clipped,
                    Rect::from_center_size(
                        pos2(center.x, center.y + radius + 22.0),
                        vec2(stage.width() - 32.0, 20.0),
                    ),
                    &widgets::ellipsize(
                        err,
                        p.font_body(9.5),
                        &clipped,
                        (stage.width() - 40.0).max(80.0),
                    ),
                    p.font_body(9.5),
                    p.warning,
                );
            } else {
                theme::text_center(
                    &clipped,
                    Rect::from_center_size(
                        pos2(center.x, center.y + radius + 22.0),
                        vec2(stage.width(), 20.0),
                    ),
                    "Decoding video frame…",
                    p.font_body(9.6),
                    Color32::from_rgb(154, 160, 174),
                );
            }
        }

        // Top-left live Viewer mode pill (`SKIMMING`, `PLAYING`, `ANALYSING`, or `PREVIEW`).
        let (mode_label, mode_color) = if app.is_skimming() {
            ("SKIMMING", p.skimmer)
        } else if app.playing {
            ("PLAYING", p.success)
        } else if snap.analyzing {
            ("ANALYSING", p.cyan)
        } else if has_frame {
            ("PREVIEW", Color32::from_rgb(220, 224, 234))
        } else {
            ("STANDBY", Color32::from_rgb(200, 204, 214))
        };
        let tag_galley =
            clipped.layout_no_wrap(mode_label.to_owned(), p.font_heading(7.6), mode_color);
        let tag = Rect::from_min_size(
            pos2(stage.left() + 10.0, stage.top() + 10.0),
            vec2(tag_galley.size().x + 16.0, 18.0),
        );
        clipped.rect_filled(
            tag,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(16, 16, 20, 195),
        );
        clipped.rect_stroke(
            tag,
            CornerRadius::same(4),
            Stroke::new(
                1.0,
                if app.is_skimming() {
                    alpha(p.skimmer, 120)
                } else {
                    alpha(Color32::WHITE, 36)
                },
            ),
            StrokeKind::Inside,
        );
        theme::text_center(&clipped, tag, mode_label, p.font_heading(7.6), mode_color);

        // Top-right live Cut State HUD pill based on active preview time (skimmer or playhead)!
        let (state_text, state_color) = match snap.playhead_state {
            PlayheadState::Unanalyzed => ("FULL SOURCE".to_owned(), p.muted),
            PlayheadState::Kept(idx, SegmentKind::Keep) => {
                (format!("KEPT · CLIP {idx:02}"), p.success)
            }
            PlayheadState::Kept(idx, SegmentKind::Muted) => {
                (format!("MUTED · CLIP {idx:02}"), p.warning)
            }
            PlayheadState::Kept(idx, SegmentKind::Speed(rate)) => {
                (format!("SPEED {rate:.1}× · CLIP {idx:02}"), p.cyan)
            }
            PlayheadState::Removed => ("CUT / REMOVED GAP".to_owned(), p.danger),
        };
        let state_galley =
            clipped.layout_no_wrap(state_text.clone(), p.font_heading(7.8), state_color);
        let state_rect = Rect::from_min_size(
            pos2(
                stage.right() - state_galley.size().x - 28.0,
                stage.top() + 10.0,
            ),
            vec2(state_galley.size().x + 18.0, 18.0),
        );
        clipped.rect_filled(
            state_rect,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(16, 16, 20, 205),
        );
        clipped.rect_stroke(
            state_rect,
            CornerRadius::same(4),
            Stroke::new(1.0, alpha(state_color, 130)),
            StrokeKind::Inside,
        );
        theme::text_center(
            &clipped,
            state_rect,
            &state_text,
            p.font_heading(7.8),
            state_color,
        );

        // When a real video frame is shown, keep the picture clean and show
        // bottom clip metadata only on hover (or when no frame is loaded).
        if !has_frame || stage_hover {
            let shade = Rect::from_min_max(
                pos2(stage.left(), stage.bottom() - 58.0),
                stage.right_bottom(),
            );
            clipped.rect_filled(
                shade,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(10, 10, 14, if has_frame { 170 } else { 0 }),
            );
            let max_w = (stage.width() - 32.0).max(40.0);
            let display_name =
                widgets::ellipsize(&snap.name, p.font_heading(13.0), &clipped, max_w * 0.7);
            clipped.text(
                pos2(stage.left() + 12.0, stage.bottom() - 28.0),
                Align2::LEFT_BOTTOM,
                display_name,
                p.font_heading(13.0),
                Color32::from_rgb(242, 242, 247),
            );
            let sub = format!(
                "{}  ·  {}  ·  {:.2} fps{}",
                snap.resolution
                    .clone()
                    .unwrap_or_else(|| snap.extension.clone()),
                util::format_duration(snap.duration),
                snap.fps,
                snap.clips
                    .map(|n| format!("  ·  {n} kept clips"))
                    .unwrap_or_default()
            );
            clipped.text(
                pos2(stage.left() + 12.0, stage.bottom() - 12.0),
                Align2::LEFT_BOTTOM,
                widgets::ellipsize(&sub, p.font_mono(8.4), &clipped, max_w),
                p.font_mono(8.4),
                Color32::from_rgb(186, 190, 202),
            );
        }

        if app.playing {
            clipped.circle_filled(
                pos2(stage.right() - 14.0, stage.top() + 36.0),
                3.2,
                p.success,
            );
        }
    } else {
        widgets::icon_in_circle(
            &clipped,
            pos2(stage.center().x, stage.center().y - 28.0),
            24.0,
            Icon::Film,
            p.accent,
        );
        theme::text_center(
            &clipped,
            Rect::from_center_size(
                pos2(stage.center().x, stage.center().y + 6.0),
                vec2(stage.width(), 22.0),
            ),
            "Viewer Standby",
            p.font_heading(13.0),
            Color32::from_rgb(228, 230, 238),
        );
        theme::text_center(
            &clipped,
            Rect::from_center_size(
                pos2(stage.center().x, stage.center().y + 24.0),
                vec2(stage.width(), 18.0),
            ),
            "Drop footage anywhere or import from Libraries.",
            p.font_body(9.5),
            Color32::from_rgb(142, 146, 158),
        );
    }

    painter.rect_stroke(
        stage,
        CornerRadius::same(6),
        Stroke::new(1.0, p.stroke_strong),
        StrokeKind::Inside,
    );
}

fn paint_scrub(app: &mut App, ui: &mut Ui, p: &Palette, track: Rect) {
    let Some(media_duration) = app.active_item().map(|media| media.duration()) else {
        ui.painter()
            .rect_filled(track, CornerRadius::same(2), alpha(p.text_bright, 14));
        return;
    };
    ui.painter()
        .rect_filled(track, CornerRadius::same(2), alpha(p.text_bright, 20));
    if let Some(media) = app.active_item() {
        for segment in &media.segments {
            if media_duration <= 0.0 {
                continue;
            }
            let x0 = track.left() + (segment.start / media_duration) as f32 * track.width();
            let x1 = track.left() + (segment.end / media_duration) as f32 * track.width();
            if x1 > x0 {
                let col = match segment.kind {
                    SegmentKind::Keep => p.video_clip_cap,
                    SegmentKind::Muted => p.warning,
                    SegmentKind::Speed(_) => p.cyan,
                };
                ui.painter().rect_filled(
                    Rect::from_min_max(pos2(x0, track.top()), pos2(x1, track.bottom())),
                    CornerRadius::same(1),
                    alpha(col, 155),
                );
            }
        }
    }
    let t = if media_duration > 0.0 {
        (app.playhead / media_duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let x = track.left() + track.width() * t;
    let response = ui.interact(
        Rect::from_min_max(
            pos2(track.left() - 4.0, track.top() - 8.0),
            pos2(track.right() + 4.0, track.bottom() + 8.0),
        ),
        ui.make_persistent_id("program-scrub"),
        Sense::click_and_drag(),
    );
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if response.clicked() || response.dragged() {
        if let Some(pointer) = response.interact_pointer_pos() {
            let frac = ((pointer.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0) as f64;
            app.playhead = frac * media_duration;
            app.playing = false;
            app.scrub_skim = None;
        }
    } else if response.hovered() {
        if let Some(pointer) = response.hover_pos() {
            let frac = ((pointer.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0) as f64;
            let skim_t = frac * media_duration;
            app.scrub_skim = Some(skim_t);
            let sx = track.left() + track.width() * frac as f32;
            ui.painter()
                .circle_filled(pos2(sx, track.center().y), 3.0, alpha(p.skimmer, 200));
        }
    } else {
        app.scrub_skim = None;
    }
    ui.painter()
        .circle_filled(pos2(x, track.center().y), 6.0, alpha(p.playhead, 52));
    ui.painter()
        .circle_filled(pos2(x, track.center().y), 3.6, p.playhead);
}

fn fit_aspect_rect(bounds: Rect, tex_size: Vec2) -> Rect {
    if tex_size.x <= 0.0 || tex_size.y <= 0.0 {
        return bounds;
    }
    let aspect = tex_size.x / tex_size.y;
    let mut w = bounds.width();
    let mut h = w / aspect;
    if h > bounds.height() {
        h = bounds.height();
        w = h * aspect;
    }
    Rect::from_center_size(bounds.center(), vec2(w, h))
}

fn transport_button(
    ui: &mut Ui,
    p: &Palette,
    center: egui::Pos2,
    radius: f32,
    icon: Icon,
    tip: &str,
    enabled: bool,
) -> Response {
    let rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
    let response = ui.interact(
        rect,
        ui.make_persistent_id(tip),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered() && enabled);
    if hover > 0.02 {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(5),
            alpha(p.text_bright, (hover * 26.0) as u8),
        );
    }
    let ink = if enabled {
        mix(p.muted, p.text_bright, hover)
    } else {
        alpha(p.muted, 70)
    };
    icons::paint(ui.painter(), icon, rect.shrink(radius * 0.52), ink, 1.45);
    response.on_hover_text(tip)
}

fn play_button(
    ui: &mut Ui,
    p: &Palette,
    center: egui::Pos2,
    playing: bool,
    enabled: bool,
) -> Response {
    let radius = 15.0;
    let rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
    let response = ui.interact(
        rect,
        ui.make_persistent_id("program-play"),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered() && enabled);
    if enabled {
        theme::paint_vertical_gradient(
            ui.painter(),
            rect,
            radius as u8,
            mix(p.accent, Color32::WHITE, 0.14 + hover * 0.1),
            p.accent_deep,
        );
        ui.painter()
            .circle_stroke(center, radius, Stroke::new(1.0, alpha(Color32::WHITE, 46)));
        icons::paint(
            ui.painter(),
            if playing { Icon::Pause } else { Icon::Play },
            rect.shrink(radius * 0.56),
            Color32::WHITE,
            1.2,
        );
    } else {
        ui.painter().circle_filled(
            center,
            radius,
            alpha(p.text_bright, if p.dark { 14 } else { 20 }),
        );
        icons::paint(
            ui.painter(),
            Icon::Play,
            rect.shrink(radius * 0.56),
            alpha(p.muted, 80),
            1.2,
        );
    }
    response.on_hover_text(if playing {
        "Pause (Space)"
    } else {
        "Play / pause (Space)"
    })
}

fn paint_render_overlay(
    app: &App,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
    p: &Palette,
    stage: Rect,
    overlay: &RenderOverlay<'_>,
) {
    let fraction = if overlay.total > 0.0 {
        (overlay.done / overlay.total).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let painter = ui.painter().with_clip_rect(stage);
    painter.rect_filled(
        stage,
        CornerRadius::same(6),
        Color32::from_rgba_unmultiplied(10, 10, 12, 215),
    );

    let area = stage.shrink(18.0);
    scoped(ui, area, Layout::top_down(Align::Center), |ui| {
        let top_gap = (area.height() * 0.18).max(2.0);
        ui.add_space(top_gap);
        ui.label(
            RichText::new(format!("{:.0}%", fraction * 100.0))
                .font(p.font_heading(28.0))
                .color(Color32::WHITE),
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new(if overlay.eta > 0.0 {
                format!(
                    "Rendering · {} remaining",
                    util::format_duration(overlay.eta)
                )
            } else {
                "Rendering · finishing".to_owned()
            })
            .font(p.font_body(9.8))
            .color(alpha(Color32::WHITE, 195)),
        );
        ui.add_space(10.0);
        let bar_width = (area.width() * 0.62).clamp(120.0, 320.0);
        let (bar, _) = ui.allocate_exact_size(vec2(bar_width, 6.0), Sense::hover());
        theme::paint_progress(ui.painter(), bar, p, fraction, app.frame_time as f32 * 0.6);
        ui.add_space(10.0);
        let label = widgets::ellipsize(
            overlay.label,
            p.font_mono(8.6),
            ui.painter(),
            area.width() * 0.9,
        );
        ui.label(
            RichText::new(label)
                .font(p.font_mono(8.6))
                .color(alpha(Color32::WHITE, 170)),
        );
        ui.add_space(10.0);
        if widgets::button(
            ui,
            p,
            "Cancel render",
            Some(Icon::Close),
            ButtonKind::Danger,
            true,
            false,
        )
        .clicked()
        {
            actions.push(Action::CancelJob);
        }
    });
}

fn current_progress(app: &App) -> Option<(String, f64, f64, f64)> {
    let active = app.job.as_ref()?;
    let progress = active.progress.as_ref()?;
    Some((
        active.label.clone(),
        progress.done,
        progress.total,
        progress.eta,
    ))
}
