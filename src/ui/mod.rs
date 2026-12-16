//! Root FCP-inspired NLE composition: top command toolbar, collapsible
//! Libraries / Viewer / Inspector panes, visible splitter handle, full-width
//! Magnetic Timeline, status rail, and drag-and-drop overlay.

pub mod icons;
pub mod inspector;
pub mod media_bin;
pub mod theme;
pub mod timeline;
pub mod top_bar;
pub mod viewer;
pub mod widgets;

use std::time::Duration;

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, UiBuilder,
};

use crate::state::{Action, App};
use crate::ui::icons::Icon;
use crate::ui::theme::alpha;
use crate::util;

pub fn show(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>) {
    let screen = ui.max_rect();
    let p = app.palette;
    theme::paint_background(ui.painter(), screen, &p);

    if app.job.is_none()
        && !app.playing
        && !app
            .active_item()
            .map(|media| media.analyzing)
            .unwrap_or(false)
    {
        ui.ctx().request_repaint_after(Duration::from_millis(900));
    }

    let gap = 6.0;
    let top_h = 46.0;
    let status_h = 26.0;

    let max_timeline = (screen.height() * 0.56).max(168.0);
    let timeline_h = app.timeline_height.clamp(168.0, max_timeline);

    let top = Rect::from_min_max(
        pos2(screen.left() + gap, screen.top() + gap),
        pos2(screen.right() - gap, screen.top() + gap + top_h),
    );
    top_bar::show(app, ui, actions, top);

    let status = Rect::from_min_max(
        pos2(screen.left() + gap, screen.bottom() - gap - status_h),
        pos2(screen.right() - gap, screen.bottom() - gap),
    );
    status_bar(app, ui, actions, status);

    let timeline_rect = Rect::from_min_max(
        pos2(screen.left() + gap, status.top() - gap - timeline_h),
        pos2(screen.right() - gap, status.top() - gap),
    );

    timeline::show(app, ui, actions, timeline_rect);

    let middle_top = top.bottom() + gap;
    let middle_bottom = timeline_rect.top() - gap;

    // Visible, interactive splitter handle sitting cleanly inside the gap
    // between the upper panes and the timeline dock.
    let splitter = Rect::from_center_size(
        pos2(timeline_rect.center().x, timeline_rect.top() - gap * 0.5),
        vec2(140.0, gap + 6.0),
    );
    let handle_response = ui.interact(
        splitter,
        ui.make_persistent_id("timeline-resize"),
        Sense::click_and_drag(),
    );
    if handle_response.hovered() || handle_response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if handle_response.double_clicked() {
        app.timeline_height = 280.0;
    } else if handle_response.dragged() {
        let delta = ui.input(|input| input.pointer.delta().y);
        app.timeline_height = (app.timeline_height - delta).clamp(168.0, max_timeline);
    }
    ui.painter().rect_filled(
        Rect::from_center_size(
            pos2(timeline_rect.center().x, timeline_rect.top() - gap * 0.5),
            vec2(54.0, 2.5),
        ),
        CornerRadius::same(2),
        if handle_response.hovered() || handle_response.dragged() {
            p.accent
        } else {
            alpha(p.text_bright, 48)
        },
    );

    // Upper panes: resizable Media Bin + flexible Viewer + resizable Inspector.
    let min_viewer = 240.0;
    let avail_upper = (screen.width() - gap * 4.0).max(min_viewer);
    let mut left_w = if app.show_media_bin {
        app.media_bin_width
            .clamp(210.0, (avail_upper * 0.36).clamp(210.0, 420.0))
    } else {
        0.0
    };
    let mut right_w = if app.show_inspector {
        app.inspector_width
            .clamp(290.0, (avail_upper * 0.44).clamp(290.0, 520.0))
    } else {
        0.0
    };
    if left_w + right_w > avail_upper - min_viewer {
        let excess = left_w + right_w - (avail_upper - min_viewer);
        if app.show_inspector && right_w > 290.0 {
            let take = excess.min(right_w - 290.0);
            right_w -= take;
        }
        if left_w + right_w > avail_upper - min_viewer && app.show_media_bin {
            left_w = (avail_upper - min_viewer - right_w).max(180.0);
        }
    }

    let mut center_left = screen.left() + gap;
    if app.show_media_bin {
        let left = Rect::from_min_max(
            pos2(screen.left() + gap, middle_top),
            pos2(screen.left() + gap + left_w, middle_bottom),
        );
        media_bin::show(app, ui, actions, left);
        center_left = left.right() + gap;

        let l_split = Rect::from_center_size(
            pos2(left.right() + gap * 0.5, left.center().y),
            vec2(gap + 6.0, (left.height() * 0.5).min(180.0)),
        );
        let l_resp = ui.interact(
            l_split,
            ui.make_persistent_id("left-resize"),
            Sense::click_and_drag(),
        );
        if l_resp.hovered() || l_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if l_resp.double_clicked() {
            app.media_bin_width = 264.0;
        } else if l_resp.dragged() {
            let dx = ui.input(|i| i.pointer.delta().x);
            app.media_bin_width = (app.media_bin_width + dx).clamp(210.0, 420.0);
        }
        ui.painter().rect_filled(
            Rect::from_center_size(
                pos2(left.right() + gap * 0.5, left.center().y),
                vec2(2.5, 42.0),
            ),
            CornerRadius::same(2),
            if l_resp.hovered() || l_resp.dragged() {
                p.accent
            } else {
                alpha(p.text_bright, 40)
            },
        );
    }

    let mut center_right = screen.right() - gap;
    if app.show_inspector {
        let right = Rect::from_min_max(
            pos2(screen.right() - gap - right_w, middle_top),
            pos2(screen.right() - gap, middle_bottom),
        );
        inspector::show(app, ui, actions, right);
        center_right = right.left() - gap;

        let r_split = Rect::from_center_size(
            pos2(right.left() - gap * 0.5, right.center().y),
            vec2(gap + 6.0, (right.height() * 0.5).min(180.0)),
        );
        let r_resp = ui.interact(
            r_split,
            ui.make_persistent_id("right-resize"),
            Sense::click_and_drag(),
        );
        if r_resp.hovered() || r_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if r_resp.double_clicked() {
            app.inspector_width = 346.0;
        } else if r_resp.dragged() {
            let dx = ui.input(|i| i.pointer.delta().x);
            app.inspector_width = (app.inspector_width - dx).clamp(290.0, 520.0);
        }
        ui.painter().rect_filled(
            Rect::from_center_size(
                pos2(right.left() - gap * 0.5, right.center().y),
                vec2(2.5, 42.0),
            ),
            CornerRadius::same(2),
            if r_resp.hovered() || r_resp.dragged() {
                p.accent
            } else {
                alpha(p.text_bright, 40)
            },
        );
    }

    let center = Rect::from_min_max(
        pos2(center_left, middle_top),
        pos2(center_right.max(center_left + 120.0), middle_bottom),
    );
    viewer::show(app, ui, actions, center);

    if app.drop_active {
        drop_overlay(app, ui, screen);
    }
    if app.show_shortcuts {
        shortcuts_modal(app, ui, actions, screen);
    }
    if let Some(toast) = &app.toast {
        widgets::toast(ui, &p, toast);
    }
}

pub fn scoped(ui: &mut Ui, rect: Rect, layout: Layout, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(layout), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        add(ui);
    });
}

fn status_bar(app: &App, ui: &mut Ui, actions: &mut Vec<Action>, rect: Rect) {
    let p = app.palette;
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), p.toolbar);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, p.stroke),
        StrokeKind::Inside,
    );
    let inner = rect.shrink2(vec2(10.0, 0.0));
    let busy = app.job.is_some();
    let clean_status = util::sanitize_display_text(&app.status);
    let lower = clean_status.to_lowercase();
    let failed = lower.contains("fail") || lower.contains("error") || lower.contains("cancel");
    let color = if busy {
        p.cyan
    } else if failed {
        p.danger
    } else if app.active_item().is_some() {
        p.success
    } else {
        p.faint
    };
    let y = inner.center().y;
    widgets::dot(ui.painter(), pos2(inner.left() + 4.0, y), 2.5, color);

    let status = widgets::ellipsize(
        &clean_status,
        p.font_body(9.6),
        ui.painter(),
        (inner.width() - 380.0).max(80.0),
    );
    ui.painter().text(
        pos2(inner.left() + 14.0, y),
        Align2::LEFT_CENTER,
        status,
        p.font_body(9.6),
        p.muted,
    );

    if let Some((done, total, eta)) = app
        .job
        .as_ref()
        .and_then(|job| job.progress.as_ref())
        .map(|progress| (progress.done, progress.total, progress.eta))
    {
        let frac = if total > 0.0 {
            (done / total).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let bar = Rect::from_center_size(pos2(inner.right() - 255.0, y), vec2(114.0, 4.0));
        theme::paint_progress(ui.painter(), bar, &p, frac, app.frame_time as f32 * 0.7);
        let eta_text = if eta > 0.0 {
            format!("{:.0}% · {}", frac * 100.0, util::format_duration(eta))
        } else {
            format!("{:.0}%", frac * 100.0)
        };
        ui.painter().text(
            pos2(inner.right() - 190.0, y),
            Align2::LEFT_CENTER,
            eta_text,
            p.font_mono(8.6),
            p.cyan,
        );
    }

    if app.job.is_none() {
        if let Some(done_out) = app.last_output.clone().filter(|path| path.exists()) {
            let right_cluster = Rect::from_min_max(
                pos2(
                    (inner.right() - 410.0).max(inner.left() + 180.0),
                    inner.top(),
                ),
                inner.max,
            );
            scoped(
                ui,
                right_cluster,
                Layout::right_to_left(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if widgets::chip(ui, &p, "Reveal", false, true)
                        .on_hover_text(util::sanitize_path_text(&done_out))
                        .clicked()
                    {
                        actions.push(Action::RevealOutput);
                    }
                    if widgets::chip(ui, &p, "Open", true, true)
                        .on_hover_text("Open finished export in default application")
                        .clicked()
                    {
                        actions.push(Action::OpenLastOutput);
                    }
                    let name = util::file_name_or_default(&done_out);
                    ui.label(
                        RichText::new(util::truncate_middle(&name, 26))
                            .font(p.font_mono(8.4))
                            .color(p.success),
                    );
                },
            );
            return;
        }
    }

    if let Some(output) = app.export.output.clone() {
        let reveal = Rect::from_center_size(pos2(inner.right() - 8.0, y), vec2(20.0, 20.0));
        let response = ui.interact(
            reveal,
            ui.make_persistent_id("status-reveal"),
            Sense::click(),
        );
        let hover = ui
            .ctx()
            .animate_bool_responsive(response.id, response.hovered());
        icons::paint(
            ui.painter(),
            Icon::Reveal,
            reveal.shrink(4.0),
            theme::mix(p.faint, p.text_bright, hover),
            1.3,
        );
        if response.clicked() {
            actions.push(Action::RevealOutput);
        }
        let tip = util::sanitize_path_text(&output);
        response.on_hover_text(tip);
        let name = output
            .file_name()
            .map(|name| util::sanitize_display_text(&name.to_string_lossy()))
            .unwrap_or_default();
        ui.painter().text(
            pos2(reveal.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            util::truncate_middle(&name, 34),
            p.font_mono(8.4),
            p.faint,
        );
    } else {
        ui.painter().text(
            pos2(inner.right() - 2.0, y),
            Align2::RIGHT_CENTER,
            "Space Play · I Index · F Fit · Ctrl+O Open",
            p.font_body(8.8),
            p.faint,
        );
    }
}

fn drop_overlay(app: &App, ui: &mut Ui, screen: Rect) {
    let p = app.palette;
    ui.painter().rect_filled(
        screen,
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(10, 10, 12, 188),
    );
    let card = screen.shrink2(vec2(28.0, 42.0));
    ui.painter().rect_filled(
        card,
        CornerRadius::same(12),
        Color32::from_rgba_unmultiplied(28, 28, 32, 220),
    );
    ui.painter().rect_stroke(
        card,
        CornerRadius::same(12),
        Stroke::new(2.0, alpha(p.accent, 180)),
        StrokeKind::Inside,
    );
    let center = card.center();
    widgets::icon_in_circle(
        ui.painter(),
        pos2(center.x, center.y - 36.0),
        32.0,
        Icon::Import,
        p.accent,
    );
    ui.painter().text(
        pos2(center.x, center.y + 24.0),
        Align2::CENTER_CENTER,
        "Drop media to import",
        p.font_heading(24.0),
        Color32::WHITE,
    );
    ui.painter().text(
        pos2(center.x, center.y + 50.0),
        Align2::CENTER_CENTER,
        "MP4 · MOV · MKV · WebM · WAV · MP3 · FLAC",
        p.font_mono(9.6),
        Color32::from_rgb(176, 182, 196),
    );
}

fn shortcuts_modal(app: &App, ui: &mut Ui, actions: &mut Vec<Action>, screen: Rect) {
    let p = app.palette;
    let backdrop = ui.interact(
        screen,
        ui.make_persistent_id("shortcuts-backdrop"),
        Sense::click(),
    );
    ui.painter().rect_filled(
        screen,
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(8, 8, 12, 170),
    );

    let card_size = vec2(screen.width().min(540.0), screen.height().min(410.0));
    let card = Rect::from_center_size(screen.center(), card_size);
    if backdrop.clicked() && !ui.rect_contains_pointer(card) {
        actions.push(Action::ToggleShortcuts);
    }

    theme::paint_panel(ui.painter(), card, &p, 10, Some(p.stroke_strong));
    let inner = card.shrink2(vec2(18.0, 14.0));
    scoped(ui, inner, Layout::top_down(Align::Min), |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Keyboard Shortcuts")
                    .font(p.font_heading(15.0))
                    .color(p.text_bright),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, &p, Icon::Close, "Close (Esc)", false, 26.0).clicked() {
                    actions.push(Action::ToggleShortcuts);
                }
            });
        });
        widgets::divider(ui, &p);

        let rows: [(&str, &str); 14] = [
            ("Space", "Play / Pause"),
            ("J / K / L", "Shuttle reverse / pause / forward (up to 4×)"),
            ("P", "Toggle Preview Cuts playback (skips removed gaps)"),
            ("[ / ]", "Set In / Out range marker at playhead"),
            ("\\", "Clear In / Out range selection"),
            ("M", "Drop timeline marker at playhead"),
            ("Left / Right", "Step back / forward 1 frame"),
            (
                "Shift + Left / Right",
                "Jump to previous / next cut boundary",
            ),
            ("Home / End", "Jump to start / end of clip"),
            ("I", "Toggle Timeline Index"),
            ("F", "Fit whole sequence in timeline"),
            ("+ / - or Ctrl+Wheel", "Zoom timeline around anchor"),
            ("Ctrl + O", "Import media files"),
            ("? or F1 / Esc", "Toggle / close this shortcuts sheet"),
        ];

        egui::ScrollArea::vertical()
            .id_salt("shortcuts-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                for (key, desc) in rows {
                    ui.horizontal(|ui| {
                        let (k_rect, _) = ui.allocate_exact_size(vec2(138.0, 22.0), Sense::hover());
                        ui.painter()
                            .rect_filled(k_rect, CornerRadius::same(4), p.card);
                        ui.painter().rect_stroke(
                            k_rect,
                            CornerRadius::same(4),
                            Stroke::new(1.0, p.stroke),
                            StrokeKind::Inside,
                        );
                        theme::text_center(ui.painter(), k_rect, key, p.font_mono(9.2), p.accent);
                        ui.add_space(6.0);
                        ui.label(RichText::new(desc).font(p.font_body(11.0)).color(p.text));
                    });
                }
            });
    });
}
