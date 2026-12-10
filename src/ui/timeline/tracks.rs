use crate::model::settings::parse_time_token;
use crate::model::{DetectionMethod, MarkerColor, MediaItem, Segment, SegmentKind};
use crate::state::{Action, App};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, alpha, mix, Palette};
use crate::ui::widgets;
use crate::util;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui};

const TRACK_HEADER_W: f32 = 96.0;
const RULER_H: f32 = 26.0;
const TRACK_GAP: f32 = 6.0;

struct ClipDrawCtx<'a> {
    app: &'a App,
    media: &'a MediaItem,
    video_row: Rect,
    audio_row: Rect,
    scroll: f64,
    visible: f64,
    duration: f64,
}

pub(super) fn draw_timeline(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>, body: Rect) {
    let p = app.palette;
    let duration = app
        .active_item()
        .map(|media| media.duration())
        .unwrap_or(0.0);
    if duration <= 0.0 {
        app.timeline_skim = None;
        empty_timeline(ui, &p, body);
        return;
    }

    let zoom = app.timeline_zoom.clamp(1.0, 24.0);
    let visible = (duration / zoom as f64).max(0.05);
    let max_scroll = (duration - visible).max(0.0);

    if app.playing {
        let lead = visible * 0.86;
        if app.playhead > app.timeline_scroll + lead {
            app.timeline_scroll = (app.playhead - visible * 0.35).clamp(0.0, max_scroll);
        } else if app.playhead < app.timeline_scroll {
            app.timeline_scroll = (app.playhead - visible * 0.15).clamp(0.0, max_scroll);
        }
    }
    app.timeline_scroll = app.timeline_scroll.clamp(0.0, max_scroll);

    let area = Rect::from_min_max(
        pos2(body.left() + TRACK_HEADER_W + 8.0, body.top()),
        pos2(body.right(), body.bottom()),
    );
    if area.width() < 80.0 || area.height() < 50.0 {
        return;
    }

    // Background well for the magnetic timeline tracks.
    ui.painter()
        .rect_filled(area, CornerRadius::same(6), p.track_well);
    ui.painter().rect_stroke(
        area,
        CornerRadius::same(6),
        Stroke::new(1.0, p.stroke),
        StrokeKind::Inside,
    );

    let scroll = app.timeline_scroll;
    // Unclipped exact coordinate mapping (critical for accurate zoomed rendering).
    let x_for = |t: f64| -> f32 { area.left() + ((t - scroll) / visible) as f32 * area.width() };
    let t_for = |x: f32| -> f64 {
        scroll + ((x - area.left()) / area.width().max(1.0)).clamp(0.0, 1.0) as f64 * visible
    };

    let tracks_top = area.top() + RULER_H + 6.0;
    let available_h = (body.bottom() - tracks_top - 6.0).max(34.0);
    let track_h = ((available_h - TRACK_GAP) / 2.0).clamp(24.0, 82.0);
    let used_h = track_h * 2.0 + TRACK_GAP;
    let top = tracks_top + ((available_h - used_h) / 2.0).max(0.0);
    let video_row = Rect::from_min_max(
        pos2(area.left() + 1.0, top),
        pos2(area.right() - 1.0, top + track_h),
    );
    let audio_row = Rect::from_min_max(
        pos2(area.left() + 1.0, video_row.bottom() + TRACK_GAP),
        pos2(area.right() - 1.0, video_row.bottom() + TRACK_GAP + track_h),
    );
    let tracks_bottom = audio_row.bottom().min(body.bottom());

    // Ruler bar.
    let ruler = Rect::from_min_max(area.left_top(), pos2(area.right(), area.top() + RULER_H));
    ui.painter()
        .rect_filled(ruler, CornerRadius::same(6), p.toolbar);
    ui.painter().line_segment(
        [
            pos2(ruler.left(), ruler.bottom()),
            pos2(ruler.right(), ruler.bottom()),
        ],
        Stroke::new(1.0, p.stroke),
    );

    // Track lane troughs.
    for row in [video_row, audio_row] {
        ui.painter()
            .rect_filled(row, CornerRadius::same(5), p.track);
        ui.painter().rect_stroke(
            row,
            CornerRadius::same(5),
            Stroke::new(1.0, alpha(p.stroke, 160)),
            StrokeKind::Inside,
        );
    }

    // Ruler ticks (clipped cleanly to ruler width).
    let ruler_painter = ui.painter().with_clip_rect(ruler);
    let target_step = visible / 7.5;
    let step = nice_step(target_step);
    let first = (scroll / step).floor() * step;
    let tick_color = alpha(p.text_bright, if p.dark { 84 } else { 90 });
    let minor_color = alpha(p.text_bright, if p.dark { 36 } else { 42 });
    let mut t = first;
    let mut guard = 0;
    while t <= scroll + visible + step && guard < 240 {
        guard += 1;
        let x = x_for(t);
        if x >= area.left() - 40.0 && x <= area.right() + 40.0 {
            ruler_painter.line_segment(
                [pos2(x, ruler.bottom() - 8.0), pos2(x, ruler.bottom() - 1.0)],
                Stroke::new(1.0, tick_color),
            );
            for k in 1..4 {
                let mx = x_for(t + step * k as f64 / 4.0);
                ruler_painter.line_segment(
                    [
                        pos2(mx, ruler.bottom() - 4.0),
                        pos2(mx, ruler.bottom() - 1.0),
                    ],
                    Stroke::new(1.0, minor_color),
                );
            }
            let label = if step < 1.0 {
                format!("{:.2}s", t.max(0.0))
            } else {
                util::format_duration(t.max(0.0))
            };
            ruler_painter.text(
                pos2(x + 4.0, ruler.top() + 3.0),
                Align2::LEFT_TOP,
                label,
                p.font_mono(8.8),
                p.muted,
            );
        }
        t += step;
    }

    if let Some(media) = app.active_item() {
        draw_track_headers(app, ui, body, video_row, audio_row);
        let ctx = ClipDrawCtx {
            app,
            media,
            video_row,
            audio_row,
            scroll,
            visible,
            duration,
        };
        draw_removed(&ctx, ui, &x_for);
        draw_clips(&ctx, ui, &x_for);
        draw_threshold_guide(&ctx, ui);
    }

    let lanes_rect = Rect::from_min_max(
        video_row.left_top(),
        pos2(audio_row.right(), audio_row.bottom()),
    );
    draw_overlays_and_markers(app, ui, ruler, lanes_rect, &x_for);

    // Scrub & hover skimmer interaction over ruler + lanes.
    let interaction = Rect::from_min_max(
        pos2(area.left(), area.top()),
        pos2(area.right(), tracks_bottom),
    );
    let response = ui.interact(
        interaction,
        ui.make_persistent_id("timeline-scrub"),
        Sense::click_and_drag(),
    );
    let ctx_time_id = ui.make_persistent_id("timeline-ctx-time");
    if response.secondary_clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let ct = t_for(pos.x).clamp(0.0, duration);
            ui.data_mut(|d| d.insert_temp(ctx_time_id, ct));
        }
    }
    let menu_time = ui
        .data(|d| d.get_temp::<f64>(ctx_time_id))
        .unwrap_or(app.playhead)
        .clamp(0.0, duration);

    let in_out = app.range_bounds();
    let fps_for_menu = app.active_item().map(|m| m.fps()).unwrap_or(30.0);
    response.context_menu(|ui| {
        ui.label(
            egui::RichText::new(format!(
                "Cursor {}",
                util::format_timecode(menu_time, fps_for_menu)
            ))
            .font(p.font_mono(9.4))
            .color(p.muted),
        );
        ui.separator();
        if ui.button("Set In point  [").clicked() {
            actions.push(Action::SetInPoint(Some(menu_time)));
            ui.close();
        }
        if ui.button("Set Out point  ]").clicked() {
            actions.push(Action::SetOutPoint(Some(menu_time)));
            ui.close();
        }
        if let Some((a, b)) = in_out {
            ui.separator();
            if ui
                .button(format!("Cut out In–Out ({a:.2}s–{b:.2}s)"))
                .clicked()
            {
                actions.push(Action::AddCutOutSpan(a, b));
                ui.close();
            }
            if ui.button("Force keep In–Out").clicked() {
                actions.push(Action::AddKeepSpan(a, b));
                ui.close();
            }
            if ui.button("Speed up In–Out 1.5×").clicked() {
                actions.push(Action::AddSpeedSpan(a, b, 1.5));
                ui.close();
            }
            if ui.button("Speed up In–Out 2.0×").clicked() {
                actions.push(Action::AddSpeedSpan(a, b, 2.0));
                ui.close();
            }
            if ui.button("Clear In / Out  \\").clicked() {
                actions.push(Action::SetInPoint(None));
                actions.push(Action::SetOutPoint(None));
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Drop marker here  M").clicked() {
            actions.push(Action::AddMarkerAt(menu_time));
            ui.close();
        }
        if ui.button("Jump playhead here").clicked() {
            actions.push(Action::SeekTime(menu_time));
            ui.close();
        }
        if app.active_has_stale_cuts() && ui.button("Re-analyze cuts now").clicked() {
            actions.push(Action::Analyze);
            ui.close();
        }
    });

    if response.clicked_by(egui::PointerButton::Primary)
        || response.dragged_by(egui::PointerButton::Primary)
    {
        app.timeline_skim = None;
        if let Some(pointer) = response.interact_pointer_pos() {
            let mut time = t_for(pointer.x);
            if let Some(media) = app.active_item() {
                let dur = media.duration();
                if app.snapping {
                    for segment in &media.segments {
                        for edge in [segment.start, segment.end] {
                            if (time - edge).abs() < visible * 0.012 {
                                time = edge;
                            }
                        }
                    }
                }
                time = time.clamp(0.0, dur);
            }
            app.playhead = time;
            app.playing = false;
            app.shuttle_rate = 1.0;
        }
    } else if response.hovered() {
        if let Some(hover_pos) = response.hover_pos() {
            let sx = hover_pos.x.clamp(area.left(), area.right());
            let mut hover_t = t_for(sx);
            if let Some(media) = app.active_item() {
                hover_t = hover_t.clamp(0.0, media.duration());
            }
            app.timeline_skim = Some(hover_t);
            let painter = ui.painter().with_clip_rect(interaction);
            painter.line_segment(
                [pos2(sx, area.top() + 2.0), pos2(sx, tracks_bottom - 1.0)],
                Stroke::new(1.0, alpha(p.skimmer, 200)),
            );
            let fps = app.active_item().map(|m| m.fps()).unwrap_or(30.0);
            let tc = util::format_timecode(hover_t, fps);
            let tip_rect = Rect::from_min_size(
                pos2((sx + 6.0).min(area.right() - 78.0), ruler.top() + 3.0),
                vec2(72.0, 16.0),
            );
            painter.rect_filled(
                tip_rect,
                CornerRadius::same(3),
                Color32::from_rgba_unmultiplied(18, 18, 22, 225),
            );
            painter.text(
                tip_rect.center(),
                Align2::CENTER_CENTER,
                tc,
                p.font_mono(8.0),
                p.skimmer,
            );
        }
    } else {
        app.timeline_skim = None;
    }

    // FCP Gold Playhead.
    let ph = x_for(app.playhead);
    if ph >= area.left() - 4.0 && ph <= area.right() + 4.0 {
        let painter = ui.painter().with_clip_rect(interaction);
        painter.line_segment(
            [pos2(ph, area.top() + 3.0), pos2(ph, tracks_bottom - 1.0)],
            Stroke::new(1.8, p.playhead),
        );
        let head = vec![
            pos2(ph - 5.5, area.top() + 1.0),
            pos2(ph + 5.5, area.top() + 1.0),
            pos2(ph + 5.5, area.top() + 6.0),
            pos2(ph, area.top() + 11.0),
            pos2(ph - 5.5, area.top() + 6.0),
        ];
        painter.add(egui::Shape::convex_polygon(head, p.playhead, Stroke::NONE));
    }

    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        let scroll_delta = ui.input(|i| i.smooth_scroll_delta);
        let modifiers = ui.input(|i| i.modifiers);
        if scroll_delta.y.abs() > 0.5 {
            if modifiers.ctrl {
                let anchor = t_for(
                    response
                        .hover_pos()
                        .map(|pos| pos.x)
                        .unwrap_or(area.center().x),
                );
                let factor = if scroll_delta.y > 0.0 {
                    1.12
                } else {
                    1.0 / 1.12
                };
                app.set_zoom_around((zoom * factor).clamp(1.0, 24.0), anchor);
            } else {
                let seconds = -scroll_delta.y as f64 / 120.0 * visible * 0.18;
                app.scroll_timeline(seconds);
            }
        }
        if scroll_delta.x.abs() > 0.5 {
            app.scroll_timeline(scroll_delta.x as f64 / 120.0 * visible * 0.18);
        }
    }
}

fn draw_track_headers(app: &App, ui: &mut Ui, body: Rect, video_row: Rect, audio_row: Rect) {
    let p = app.palette;
    for (row, letter, name, icon) in [
        (video_row, "V1", "Video", Icon::Film),
        (audio_row, "A1", "Audio", Icon::Wave),
    ] {
        let header = Rect::from_min_max(
            pos2(body.left(), row.top()),
            pos2(body.left() + TRACK_HEADER_W, row.bottom()),
        );
        theme::paint_card(ui.painter(), header, &p, 6);
        let accent = if letter == "V1" {
            p.video_clip_cap
        } else {
            p.cyan
        };
        ui.painter().rect_filled(
            Rect::from_min_max(
                pos2(header.left() + 1.0, header.top() + 7.0),
                pos2(header.left() + 3.0, header.bottom() - 7.0),
            ),
            CornerRadius::same(1),
            accent,
        );
        icons::paint(
            ui.painter(),
            icon,
            Rect::from_center_size(
                pos2(header.left() + 17.0, header.center().y),
                vec2(14.0, 14.0),
            ),
            accent,
            1.4,
        );
        ui.painter().text(
            pos2(header.left() + 28.0, header.center().y - 6.0),
            Align2::LEFT_CENTER,
            letter,
            p.font_heading(10.5),
            p.text_bright,
        );
        ui.painter().text(
            pos2(header.left() + 28.0, header.center().y + 7.0),
            Align2::LEFT_CENTER,
            name,
            p.font_body(8.8),
            p.faint,
        );
        let pip_icon = if letter == "V1" {
            Icon::Eye
        } else {
            Icon::Speaker
        };
        icons::paint(
            ui.painter(),
            pip_icon,
            Rect::from_center_size(
                pos2(header.right() - 12.0, header.center().y),
                vec2(12.0, 12.0),
            ),
            alpha(p.muted, 165),
            1.3,
        );
    }
}

fn draw_removed(ctx: &ClipDrawCtx<'_>, ui: &mut Ui, x_for: &impl Fn(f64) -> f32) {
    let p = ctx.app.palette;
    if ctx.media.segments.is_empty() || ctx.media.analyzing {
        return;
    }
    for (start, end) in ctx.media.removed_ranges() {
        let x0 = x_for(start);
        let x1 = x_for(end);
        if x1 < ctx.video_row.left() || x0 > ctx.video_row.right() || x1 - x0 < 1.0 {
            continue;
        }
        for row in [ctx.video_row, ctx.audio_row] {
            let rect = Rect::from_min_max(
                pos2(x0.max(row.left()), row.top() + 1.0),
                pos2(x1.min(row.right()), row.bottom() - 1.0),
            );
            if rect.width() <= 0.5 {
                continue;
            }
            ui.painter()
                .rect_filled(rect, CornerRadius::same(3), p.color_for_removed());
            let painter = ui.painter().with_clip_rect(rect);
            let mut x = rect.left() - rect.height();
            while x < rect.right() {
                painter.line_segment(
                    [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())],
                    Stroke::new(1.0, alpha(p.text_bright, if p.dark { 14 } else { 26 })),
                );
                x += 8.0;
            }
            if rect.width() > 54.0 && row.top() > ctx.video_row.top() + 2.0 {
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "CUT",
                    p.font_heading(8.0),
                    alpha(p.danger, 150),
                );
            }
        }
    }
}

fn draw_clips(ctx: &ClipDrawCtx<'_>, ui: &mut Ui, x_for: &impl Fn(f64) -> f32) {
    let p = ctx.app.palette;
    let media = ctx.media;
    let duration = ctx.duration;
    let segments: Vec<Segment> = if media.segments.is_empty() {
        vec![Segment {
            start: 0.0,
            end: duration,
            kind: SegmentKind::Keep,
        }]
    } else {
        media.segments.clone()
    };

    let video_painter = ui.painter().with_clip_rect(ctx.video_row);
    let audio_painter = ui.painter().with_clip_rect(ctx.audio_row);

    for (index, segment) in segments.iter().enumerate() {
        let raw_x0 = x_for(segment.start.max(0.0));
        let raw_x1 = x_for(segment.end.min(duration));
        if raw_x1 < ctx.video_row.left() || raw_x0 > ctx.video_row.right() || raw_x1 - raw_x0 < 1.0
        {
            continue;
        }
        // Unclipped world rect for accurate borders/headers; visible rect for text placement.
        let world_v = Rect::from_min_max(
            pos2(raw_x0, ctx.video_row.top() + 1.0),
            pos2(raw_x1, ctx.video_row.bottom() - 1.0),
        );
        let world_a = Rect::from_min_max(
            pos2(raw_x0, ctx.audio_row.top() + 1.0),
            pos2(raw_x1, ctx.audio_row.bottom() - 1.0),
        );
        let vis_v = world_v.intersect(ctx.video_row);
        let vis_a = world_a.intersect(ctx.audio_row);
        let radius = if world_v.width() < 10.0 { 2 } else { 5 };

        let (v_body, v_cap) = match segment.kind {
            SegmentKind::Keep => (p.video_clip, p.video_clip_cap),
            SegmentKind::Muted => (
                mix(p.video_clip, p.warning, 0.25),
                mix(p.video_clip_cap, p.warning, 0.38),
            ),
            SegmentKind::Speed(_) => (
                mix(p.video_clip, p.cyan, 0.28),
                mix(p.video_clip_cap, p.cyan, 0.42),
            ),
        };

        // Video clip body + FCP filmstrip thumbnails + signature header strip.
        video_painter.rect_filled(vis_v, CornerRadius::same(radius), v_body);
        let cap_h = (vis_v.height() * 0.32).clamp(6.0, 16.0);
        let body_strip = Rect::from_min_max(
            pos2(vis_v.left(), vis_v.top() + cap_h),
            vis_v.right_bottom(),
        );
        if body_strip.height() > 14.0 && vis_v.width() > 20.0 {
            if let Some(strip) = ctx.app.filmstrips.get(&media.id) {
                if !strip.is_empty() {
                    let strip_painter = video_painter.with_clip_rect(body_strip);
                    let tile_w = (body_strip.height() * (16.0 / 9.0)).clamp(24.0, 72.0);
                    let area_left = ctx.video_row.left();
                    let area_w = ctx.video_row.width().max(1.0);
                    let mut tx = vis_v.left();
                    while tx < vis_v.right() {
                        let tw = tile_w.min(vis_v.right() - tx);
                        let tile_rect = Rect::from_min_size(
                            pos2(tx, body_strip.top()),
                            vec2(tw, body_strip.height()),
                        );
                        let mid_x = tx + tw * 0.5;
                        let tile_t = (ctx.scroll
                            + ((mid_x - area_left) / area_w) as f64 * ctx.visible)
                            .clamp(segment.start, segment.end);
                        if let Some(thumb) = ctx.app.nearest_filmstrip_thumb(media.id, tile_t) {
                            let uv_w = (tw / tile_w).clamp(0.05, 1.0);
                            strip_painter.image(
                                thumb.texture.id(),
                                tile_rect,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(uv_w, 1.0)),
                                Color32::from_rgba_unmultiplied(235, 235, 240, 225),
                            );
                        }
                        tx += tile_w;
                    }
                    // Subtle bottom scrim so timecode text remains crisp over bright frames.
                    strip_painter.rect_filled(
                        Rect::from_min_max(
                            pos2(body_strip.left(), body_strip.bottom() - 16.0),
                            body_strip.right_bottom(),
                        ),
                        CornerRadius::ZERO,
                        Color32::from_rgba_unmultiplied(10, 12, 18, 120),
                    );
                }
            }
        }
        let cap_rect =
            Rect::from_min_max(vis_v.left_top(), pos2(vis_v.right(), vis_v.top() + cap_h));
        video_painter.rect_filled(cap_rect, CornerRadius::same(radius.min(3)), v_cap);
        video_painter.rect_stroke(
            world_v,
            CornerRadius::same(radius),
            Stroke::new(1.0, alpha(Color32::WHITE, if p.dark { 36 } else { 80 })),
            StrokeKind::Inside,
        );

        // Audio clip body (FCP teal/role lane) + exact-time waveform.
        let a_body = match segment.kind {
            SegmentKind::Keep => p.audio_clip,
            SegmentKind::Muted => mix(p.audio_clip, p.track, 0.65),
            SegmentKind::Speed(_) => p.music_clip,
        };
        audio_painter.rect_filled(vis_a, CornerRadius::same(radius), a_body);
        audio_painter.rect_stroke(
            world_a,
            CornerRadius::same(radius),
            Stroke::new(
                1.0,
                if matches!(segment.kind, SegmentKind::Muted) {
                    alpha(p.warning, 120)
                } else {
                    alpha(Color32::WHITE, if p.dark { 28 } else { 64 })
                },
            ),
            StrokeKind::Inside,
        );

        if ctx.app.show_waveforms {
            draw_waveform(ctx, &audio_painter, vis_a, segment);
        }

        if vis_v.width() > 38.0 {
            let ink = Color32::WHITE;
            let badge = segment.kind.badge();
            let base_name = if media.segments.is_empty() {
                media.name.clone()
            } else if let Some(b) = badge {
                format!("{} · {b}", media.name)
            } else {
                format!("{} · {:.1}s", media.name, segment.source_duration())
            };
            let label = widgets::ellipsize(
                &base_name,
                p.font_heading(9.2),
                &video_painter,
                (vis_v.width() - 24.0).max(4.0),
            );
            video_painter.text(
                pos2(vis_v.left() + 6.0, vis_v.top() + 2.0),
                Align2::LEFT_TOP,
                label,
                p.font_heading(9.2),
                ink,
            );
            if vis_v.height() > 34.0 {
                let range = format!("{:.2} – {:.2}s", segment.start, segment.end);
                video_painter.text(
                    pos2(vis_v.left() + 6.0, vis_v.bottom() - 9.0),
                    Align2::LEFT_CENTER,
                    range,
                    p.font_mono(7.6),
                    alpha(ink, 190),
                );
            }
            if vis_v.width() > 64.0 {
                video_painter.text(
                    pos2(vis_v.right() - 5.0, vis_v.top() + 2.0),
                    Align2::RIGHT_TOP,
                    format!("{:02}", index + 1),
                    p.font_mono(7.4),
                    alpha(ink, 195),
                );
            }
        }
    }

    if media.analyzing {
        let scan = (ctx.app.frame_time * 0.24).fract() as f32;
        let x = ctx.video_row.left() + ctx.video_row.width() * scan;
        let scan_rect = Rect::from_min_max(
            pos2(x.max(ctx.video_row.left()), ctx.video_row.top()),
            pos2(
                (x + 56.0).min(ctx.video_row.right()),
                ctx.audio_row.bottom(),
            ),
        );
        ui.painter()
            .rect_filled(scan_rect, CornerRadius::same(2), alpha(p.cyan, 28));
        ui.painter().line_segment(
            [
                pos2(x.max(ctx.video_row.left()), ctx.video_row.top()),
                pos2(x.max(ctx.video_row.left()), ctx.audio_row.bottom()),
            ],
            Stroke::new(1.0, alpha(p.cyan, 150)),
        );
        ui.painter().text(
            ctx.video_row.center(),
            Align2::CENTER_CENTER,
            "ANALYSING CUTS…",
            p.font_heading(10.0),
            Color32::WHITE,
        );
    }
}

fn draw_waveform(
    ctx: &ClipDrawCtx<'_>,
    painter: &egui::Painter,
    vis_rect: Rect,
    segment: &Segment,
) {
    let p = ctx.app.palette;
    if vis_rect.width() < 2.0 || ctx.duration <= 0.0 {
        return;
    }
    let clipped = painter.with_clip_rect(vis_rect);
    let baseline = vis_rect.bottom() - 3.0;
    let max_h = (vis_rect.height() - 6.0).max(2.0);
    let levels = &ctx.media.levels;

    let muted = matches!(segment.kind, SegmentKind::Muted);
    let wave_col = if muted {
        alpha(p.warning, 75)
    } else {
        alpha(p.wave, 195)
    };
    let stroke = Stroke::new(1.3, wave_col);

    // Derive exact time `t` directly from pixel X so zooming never distorts alignment.
    let area_left = ctx.audio_row.left();
    let area_w = ctx.audio_row.width().max(1.0);
    let start_x = vis_rect.left() + 1.0;
    let end_x = vis_rect.right() - 1.0;
    let mut x = start_x;
    while x < end_x {
        let t = (ctx.scroll + ((x - area_left) / area_w) as f64 * ctx.visible)
            .clamp(segment.start, segment.end);
        let level = if muted {
            0.05
        } else if levels.len() > 1 {
            let idx = ((t / ctx.duration) * (levels.len() - 1) as f64)
                .clamp(0.0, (levels.len() - 1) as f64);
            let i0 = idx.floor() as usize;
            let i1 = (i0 + 1).min(levels.len() - 1);
            let frac = (idx - i0 as f64) as f32;
            levels[i0] * (1.0 - frac) + levels[i1] * frac
        } else {
            let phase =
                (t * 17.0).sin().abs() as f32 * 0.24 + (t * 6.3 + 1.2).sin().abs() as f32 * 0.20;
            (0.10 + phase).clamp(0.0, 0.65)
        };
        let h = (level.clamp(0.03, 1.0) * max_h).max(1.5);
        // FCP-style bottom-up rectified audio waveform!
        clipped.line_segment([pos2(x, baseline), pos2(x, baseline - h)], stroke);
        x += 2.0;
    }
}

fn empty_timeline(ui: &mut Ui, p: &Palette, body: Rect) {
    let center = body.center();
    let card = Rect::from_center_size(center, vec2(body.width().min(500.0), 108.0));
    theme::paint_card(ui.painter(), card, p, 8);
    widgets::icon_in_circle(
        ui.painter(),
        pos2(card.center().x, card.top() + 34.0),
        18.0,
        Icon::Layers,
        p.accent,
    );
    ui.painter().text(
        pos2(card.center().x, card.top() + 68.0),
        Align2::CENTER_CENTER,
        "Magnetic Timeline",
        p.font_heading(12.5),
        p.text,
    );
    ui.painter().text(
        pos2(card.center().x, card.top() + 86.0),
        Align2::CENTER_CENTER,
        "Import a clip to inspect its cut map and audio waveform.",
        p.font_body(10.0),
        p.faint,
    );
}

fn marker_color(color: MarkerColor) -> Color32 {
    match color {
        MarkerColor::Blue => Color32::from_rgb(76, 152, 255),
        MarkerColor::Red => Color32::from_rgb(240, 82, 82),
        MarkerColor::Orange => Color32::from_rgb(245, 158, 66),
        MarkerColor::Yellow => Color32::from_rgb(248, 200, 62),
        MarkerColor::Green => Color32::from_rgb(66, 208, 134),
        MarkerColor::Cyan => Color32::from_rgb(72, 206, 232),
        MarkerColor::Purple => Color32::from_rgb(174, 124, 248),
        MarkerColor::Pink => Color32::from_rgb(242, 118, 178),
        MarkerColor::White => Color32::from_rgb(232, 236, 244),
    }
}

fn draw_threshold_guide(ctx: &ClipDrawCtx<'_>, ui: &Ui) {
    let p = ctx.app.palette;
    if !ctx.app.show_waveforms
        || !matches!(
            ctx.app.edit.method,
            DetectionMethod::Audio | DetectionMethod::AudioOrMotion
        )
    {
        return;
    }
    let row = ctx.audio_row;
    if row.height() < 12.0 || row.width() < 20.0 {
        return;
    }
    let baseline = row.bottom() - 3.0;
    let max_h = (row.height() - 6.0).max(2.0);
    let frac = (ctx.app.edit.audio_threshold / 100.0).clamp(0.005, 0.95);
    let y = (baseline - frac * max_h).clamp(row.top() + 3.0, baseline - 1.0);
    let painter = ui.painter().with_clip_rect(row);
    let guide_col = alpha(p.warning, 165);
    let mut x = row.left() + 4.0;
    while x < row.right() - 4.0 {
        let seg_end = (x + 6.0).min(row.right() - 4.0);
        painter.line_segment([pos2(x, y), pos2(seg_end, y)], Stroke::new(1.0, guide_col));
        x += 10.0;
    }
    let label = format!("{:.0}%", ctx.app.edit.audio_threshold);
    painter.text(
        pos2(row.right() - 6.0, (y - 2.0).max(row.top() + 9.0)),
        Align2::RIGHT_BOTTOM,
        label,
        p.font_mono(7.2),
        guide_col,
    );
}

fn draw_overlays_and_markers(
    app: &App,
    ui: &Ui,
    ruler: Rect,
    lanes: Rect,
    x_for: &impl Fn(f64) -> f32,
) {
    let p = app.palette;
    let clip_all = Rect::from_min_max(ruler.left_top(), lanes.right_bottom());
    let painter = ui.painter().with_clip_rect(clip_all);
    let lane_painter = ui.painter().with_clip_rect(lanes);

    for span in &app.edit.cut_outs {
        if let (Some(a), Some(b)) = (parse_time_token(&span.start), parse_time_token(&span.end)) {
            let (s, e) = (a.min(b), a.max(b));
            if e > s {
                let x0 = x_for(s).max(lanes.left());
                let x1 = x_for(e).min(lanes.right());
                if x1 > x0 + 1.0 {
                    let r = Rect::from_min_max(pos2(x0, lanes.top()), pos2(x1, lanes.bottom()));
                    lane_painter.rect_filled(r, CornerRadius::same(2), alpha(p.danger, 42));
                    lane_painter.rect_stroke(
                        r,
                        CornerRadius::same(2),
                        Stroke::new(1.0, alpha(p.danger, 150)),
                        StrokeKind::Inside,
                    );
                    if r.width() > 36.0 {
                        lane_painter.text(
                            pos2(r.left() + 4.0, r.top() + 3.0),
                            Align2::LEFT_TOP,
                            "CUT OUT",
                            p.font_mono(7.0),
                            p.danger,
                        );
                    }
                }
            }
        }
    }

    for span in &app.edit.add_ins {
        if let (Some(a), Some(b)) = (parse_time_token(&span.start), parse_time_token(&span.end)) {
            let (s, e) = (a.min(b), a.max(b));
            if e > s {
                let x0 = x_for(s).max(lanes.left());
                let x1 = x_for(e).min(lanes.right());
                if x1 > x0 + 1.0 {
                    let r = Rect::from_min_max(pos2(x0, lanes.top()), pos2(x1, lanes.bottom()));
                    lane_painter.rect_filled(r, CornerRadius::same(2), alpha(p.success, 32));
                    lane_painter.rect_stroke(
                        r,
                        CornerRadius::same(2),
                        Stroke::new(1.0, alpha(p.success, 145)),
                        StrokeKind::Inside,
                    );
                    if r.width() > 36.0 {
                        lane_painter.text(
                            pos2(r.left() + 4.0, r.bottom() - 3.0),
                            Align2::LEFT_BOTTOM,
                            "KEEP",
                            p.font_mono(7.0),
                            p.success,
                        );
                    }
                }
            }
        }
    }

    for sr in &app.edit.speed_ranges {
        if let (Some(a), Some(b)) = (parse_time_token(&sr.start), parse_time_token(&sr.end)) {
            let (s, e) = (a.min(b), a.max(b));
            if e > s {
                let x0 = x_for(s).max(lanes.left());
                let x1 = x_for(e).min(lanes.right());
                if x1 > x0 + 1.0 {
                    let r = Rect::from_min_max(pos2(x0, lanes.top()), pos2(x1, lanes.bottom()));
                    lane_painter.rect_filled(r, CornerRadius::same(2), alpha(p.cyan, 26));
                    if r.width() > 28.0 {
                        lane_painter.text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            format!("{:.1}×", sr.speed),
                            p.font_mono(7.6),
                            p.cyan,
                        );
                    }
                }
            }
        }
    }

    if let Some((a, b)) = app.range_bounds() {
        let x0 = x_for(a).clamp(lanes.left(), lanes.right());
        let x1 = x_for(b).clamp(lanes.left(), lanes.right());
        if x1 > x0 {
            let sel = Rect::from_min_max(pos2(x0, lanes.top()), pos2(x1, lanes.bottom()));
            lane_painter.rect_filled(sel, CornerRadius::ZERO, alpha(p.accent, 28));
            let top_bar =
                Rect::from_min_max(pos2(x0, ruler.bottom() - 3.0), pos2(x1, ruler.bottom()));
            painter.rect_filled(top_bar, CornerRadius::ZERO, p.accent);
        }
    }
    for (pt, is_in) in [(app.in_point, true), (app.out_point, false)] {
        if let Some(t) = pt {
            let x = x_for(t);
            if x >= ruler.left() - 2.0 && x <= ruler.right() + 2.0 {
                painter.line_segment(
                    [pos2(x, ruler.top()), pos2(x, lanes.bottom())],
                    Stroke::new(1.5, p.accent),
                );
                let tag = if is_in { "[" } else { "]" };
                painter.text(
                    pos2(if is_in { x + 2.0 } else { x - 2.0 }, ruler.bottom() - 2.0),
                    if is_in {
                        Align2::LEFT_BOTTOM
                    } else {
                        Align2::RIGHT_BOTTOM
                    },
                    tag,
                    p.font_mono(9.5),
                    p.accent,
                );
            }
        }
    }

    for marker in &app.edit.markers {
        if let Some(t) = parse_time_token(&marker.time) {
            let mx = x_for(t);
            if mx >= ruler.left() - 6.0 && mx <= ruler.right() + 6.0 {
                let col = marker_color(marker.color);
                painter.line_segment(
                    [pos2(mx, ruler.bottom()), pos2(mx, lanes.bottom())],
                    Stroke::new(1.0, alpha(col, 110)),
                );
                let flag = vec![
                    pos2(mx, ruler.bottom() - 1.0),
                    pos2(mx - 4.5, ruler.bottom() - 7.0),
                    pos2(mx, ruler.bottom() - 12.0),
                    pos2(mx + 4.5, ruler.bottom() - 7.0),
                ];
                painter.add(egui::Shape::convex_polygon(flag, col, Stroke::NONE));
            }
        }
    }
}

fn nice_step(target: f64) -> f64 {
    const STEPS: [f64; 12] = [
        0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0,
    ];
    for step in STEPS {
        if step >= target {
            return step;
        }
    }
    600.0
}
