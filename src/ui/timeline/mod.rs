//! Final Cut Pro–inspired Magnetic Timeline + collapsible Timeline Index.

mod console;
mod index;
mod tracks;

use egui::{pos2, vec2, Align, Align2, CornerRadius, Layout, Rect, Sense, Stroke, StrokeKind, Ui};

use crate::state::{Action, App, BottomTab};
use crate::ui::icons::{self, Icon};
use crate::ui::scoped;
use crate::ui::theme::{self, mix, Palette};
use crate::ui::widgets;
use crate::util;

const INDEX_PANEL_W: f32 = 248.0;

pub fn show(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>, rect: Rect) {
    let p = app.palette;
    theme::paint_panel(ui.painter(), rect, &p, 8, None);

    let toolbar_rect = Rect::from_min_max(
        pos2(rect.left() + 10.0, rect.top() + 5.0),
        pos2(rect.right() - 10.0, rect.top() + 39.0),
    );
    toolbar(app, ui, actions, toolbar_rect);

    ui.painter().line_segment(
        [
            pos2(rect.left() + 1.0, toolbar_rect.bottom() + 2.0),
            pos2(rect.right() - 1.0, toolbar_rect.bottom() + 2.0),
        ],
        Stroke::new(1.0, p.stroke),
    );

    let body = Rect::from_min_max(
        pos2(rect.left() + 8.0, toolbar_rect.bottom() + 6.0),
        pos2(rect.right() - 8.0, rect.bottom() - 8.0),
    );

    match app.bottom_tab {
        BottomTab::Timeline => {
            if app.show_timeline_index && body.width() > 540.0 {
                let index_rect =
                    Rect::from_min_max(body.min, pos2(body.left() + INDEX_PANEL_W, body.bottom()));
                let timeline_rect =
                    Rect::from_min_max(pos2(index_rect.right() + 8.0, body.top()), body.max);
                index::draw_timeline_index(app, ui, actions, index_rect);
                tracks::draw_timeline(app, ui, actions, timeline_rect);
            } else {
                tracks::draw_timeline(app, ui, actions, body);
            }
        }
        BottomTab::Console => {
            app.timeline_skim = None;
            console::console(app, ui, actions, body);
        }
    }
}

fn toolbar(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>, rect: Rect) {
    let p = app.palette;
    let tab = app.bottom_tab;
    let has_media = app.active_item().is_some();
    let is_analyzing = app.active_item().map(|m| m.analyzing).unwrap_or(false);
    let stale_cuts = app.active_has_stale_cuts();
    let source_view = app
        .active_item()
        .map(|m| m.segments.is_empty() && !m.analyzing)
        .unwrap_or(false);

    scoped(ui, rect, Layout::left_to_right(Align::Center), |ui| {
        let idx_btn = index_pill(ui, &p, app.show_timeline_index);
        if idx_btn.clicked() {
            actions.push(Action::ToggleTimelineIndex);
        }

        ui.add_space(6.0);
        if widgets::chip(ui, &p, "Timeline", tab == BottomTab::Timeline, true).clicked() {
            actions.push(Action::SetBottom(BottomTab::Timeline));
        }
        let console_resp = widgets::chip(ui, &p, "Console", tab == BottomTab::Console, true);
        if app.unread_console_errors && tab != BottomTab::Console {
            widgets::dot(
                ui.painter(),
                pos2(
                    console_resp.rect.right() - 5.0,
                    console_resp.rect.top() + 5.0,
                ),
                3.0,
                p.danger,
            );
        }
        if console_resp.clicked() {
            actions.push(Action::SetBottom(BottomTab::Console));
        }

        ui.add_space(8.0);
        if stale_cuts && !is_analyzing {
            if widgets::chip(ui, &p, "Refresh Cuts", false, app.job.is_none())
                .on_hover_text("Edit settings changed — click to re-analyze cut map")
                .clicked()
            {
                actions.push(Action::Analyze);
            }
        } else {
            let (state, color) = if is_analyzing {
                ("Analyzing cuts…".to_owned(), p.cyan)
            } else if source_view {
                ("Full source".to_owned(), p.muted)
            } else if let Some(media) = app.active_item() {
                if let Some(stats) = &media.stats {
                    (
                        format!(
                            "{} clips · {:.0}% kept",
                            stats.clips,
                            (100.0 - stats.percent_removed).clamp(0.0, 100.0)
                        ),
                        p.success,
                    )
                } else {
                    ("Reading media".to_owned(), p.muted)
                }
            } else {
                ("No sequence".to_owned(), p.faint)
            };
            widgets::dot(
                ui.painter(),
                pos2(ui.cursor().left() + 4.0, rect.center().y),
                2.5,
                color,
            );
            ui.add_space(11.0);
            ui.label(
                egui::RichText::new(state)
                    .font(p.font_body(10.4))
                    .color(color),
            );
        }

        ui.add_space(6.0);
        if widgets::chip(ui, &p, "Auto", app.auto_reanalyze, true)
            .on_hover_text("Auto re-analyze cuts shortly after slider/edit changes")
            .clicked()
        {
            actions.push(Action::ToggleAutoReanalyze);
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let zoom = app.timeline_zoom;
            if widgets::icon_button(ui, &p, Icon::Fit, "Fit sequence (F)", false, 26.0).clicked() {
                app.fit_timeline();
            }
            if widgets::icon_button(ui, &p, Icon::ZoomIn, "Zoom in (+)", false, 26.0).clicked() {
                let anchor = centered_anchor(app);
                app.set_zoom_around(zoom * 1.4, anchor);
            }
            ui.label(
                egui::RichText::new(format!("{zoom:.1}×"))
                    .font(p.font_mono(9.6))
                    .color(p.muted),
            );
            if widgets::icon_button(ui, &p, Icon::ZoomOut, "Zoom out (-)", false, 26.0).clicked() {
                let anchor = centered_anchor(app);
                app.set_zoom_around(zoom / 1.4, anchor);
            }

            ui.add_space(4.0);
            if widgets::icon_button(
                ui,
                &p,
                Icon::Wave,
                "Toggle audio waveforms",
                app.show_waveforms,
                26.0,
            )
            .clicked()
            {
                actions.push(Action::ToggleWaveforms);
            }
            if widgets::icon_button(
                ui,
                &p,
                Icon::Magnet,
                "Toggle cut snapping",
                app.snapping,
                26.0,
            )
            .clicked()
            {
                actions.push(Action::ToggleSnapping);
            }

            ui.add_space(8.0);
            let fps = app.active_item().map(|m| m.fps()).unwrap_or(30.0);
            let tc_display = app.preview_target_time();
            ui.label(
                egui::RichText::new(util::format_timecode(tc_display, fps))
                    .font(p.font_mono(11.2))
                    .color(if !has_media {
                        p.faint
                    } else if app.is_skimming() {
                        p.skimmer
                    } else {
                        p.playhead
                    }),
            );
        });
    });
}

fn centered_anchor(app: &App) -> f64 {
    let dur = app.active_item().map(|m| m.duration()).unwrap_or(0.0);
    app.timeline_scroll + dur / app.timeline_zoom.max(1.0) as f64 * 0.5
}

fn index_pill(ui: &mut Ui, p: &Palette, active: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(66.0, 24.0), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered());
    let r = CornerRadius::same(6);
    ui.painter().rect_filled(
        rect,
        r,
        if active {
            p.accent_soft
        } else {
            mix(p.card, p.card_hover, hover)
        },
    );
    ui.painter().rect_stroke(
        rect,
        r,
        Stroke::new(
            1.0,
            if active {
                p.accent
            } else if hover > 0.1 {
                p.stroke_strong
            } else {
                p.stroke
            },
        ),
        StrokeKind::Inside,
    );
    let ink = if active { p.accent } else { p.text };
    icons::paint(
        ui.painter(),
        Icon::IndexList,
        Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(12.0, 12.0)),
        ink,
        1.4,
    );
    ui.painter().text(
        pos2(rect.left() + 24.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Index",
        p.font_heading(10.6),
        if active { p.text_bright } else { p.text },
    );
    response.on_hover_text("Timeline Index (I)")
}
