use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, Ui,
};

use crate::model::{MediaItem, ThemeMode};
use crate::state::{Action, App, InspectorTab};
use crate::ui::icons::{self, Icon};
use crate::ui::scoped;
use crate::ui::theme::{self, alpha, mix, Palette};
use crate::ui::widgets::{self, ButtonKind};
use crate::util;

pub fn show(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>, rect: Rect) {
    let p = app.palette;
    theme::paint_panel(ui.painter(), rect, &p, 8, Some(p.toolbar));

    let has_media = app.active_item().is_some();
    let engine = match (&app.exe, &app.exe_version) {
        (Some(_), Some(version)) => format!("Engine {version}"),
        _ => "Locate engine".to_owned(),
    };
    let engine_ok = app.exe.is_some();

    scoped(
        ui,
        rect.shrink2(vec2(12.0, 6.0)),
        Layout::left_to_right(Align::Center),
        |ui| {
            let (logo_rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
            paint_logo(ui, &p, logo_rect);
            ui.add_space(6.0);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = -1.0;
                ui.label(
                    RichText::new("Amar Studio")
                        .font(p.font_heading(14.5))
                        .color(p.text_bright),
                );
                ui.label(
                    RichText::new("AUTO-EDITOR NLE")
                        .font(p.font_mono(7.6))
                        .color(p.faint),
                );
            });

            ui.add_space(8.0);
            if widgets::icon_button(ui, &p, Icon::Import, "Import media (Ctrl+O)", false, 28.0)
                .clicked()
            {
                actions.push(Action::Import);
            }
            ui.add_space(4.0);
            paint_vsep(ui, &p);
            ui.add_space(4.0);

            let engine_extra = (engine.len() as f32 * 5.8).clamp(40.0, 110.0);
            let reserved_right = 376.0 + engine_extra;
            let project_w = (ui.available_width() - reserved_right).clamp(110.0, 380.0);
            let (project_rect, project_response) =
                ui.allocate_exact_size(vec2(project_w, 32.0), Sense::hover());
            if let Some(media) = app.active_item() {
                paint_project(ui, &p, project_rect, media);
                project_response.on_hover_text(util::sanitize_path_text(&media.path));
            } else {
                paint_project_empty(ui, &p, project_rect);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::button(
                    ui,
                    &p,
                    "Export",
                    Some(Icon::Export),
                    ButtonKind::Primary,
                    has_media,
                    false,
                )
                .clicked()
                {
                    actions.push(Action::SetInspector(InspectorTab::Export));
                }

                ui.add_space(2.0);
                if widgets::icon_button(
                    ui,
                    &p,
                    Icon::Help,
                    "Keyboard shortcuts (? / F1)",
                    app.show_shortcuts,
                    28.0,
                )
                .clicked()
                {
                    actions.push(Action::ToggleShortcuts);
                }
                if theme_pill(ui, &p, app.theme_mode).clicked() {
                    actions.push(Action::ToggleTheme);
                }

                // FCP-inspired top-right workspace pane toggle cluster.
                if widgets::icon_button(
                    ui,
                    &p,
                    Icon::SidebarRight,
                    "Toggle Inspector",
                    app.show_inspector,
                    28.0,
                )
                .clicked()
                {
                    actions.push(Action::ToggleInspector);
                }
                if widgets::icon_button(
                    ui,
                    &p,
                    Icon::IndexList,
                    "Toggle Timeline Index (I)",
                    app.show_timeline_index,
                    28.0,
                )
                .clicked()
                {
                    actions.push(Action::ToggleTimelineIndex);
                }
                if widgets::icon_button(
                    ui,
                    &p,
                    Icon::SidebarLeft,
                    "Toggle Media Libraries",
                    app.show_media_bin,
                    28.0,
                )
                .clicked()
                {
                    actions.push(Action::ToggleMediaBin);
                }

                ui.add_space(2.0);
                paint_vsep(ui, &p);
                ui.add_space(2.0);

                if engine_pill(ui, &p, &engine, engine_ok).clicked() {
                    actions.push(Action::LocateEngine);
                }
            });
        },
    );
}

fn paint_vsep(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, p.stroke);
}

fn paint_logo(ui: &Ui, p: &Palette, rect: Rect) {
    let r = 7;
    theme::paint_vertical_gradient(
        ui.painter(),
        rect,
        r,
        mix(p.accent, Color32::WHITE, 0.16),
        p.accent_deep,
    );
    icons::paint(
        ui.painter(),
        Icon::Sparkle,
        rect.shrink(7.0),
        Color32::WHITE,
        1.0,
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(r),
        Stroke::new(1.0, alpha(Color32::WHITE, 46)),
        StrokeKind::Inside,
    );
}

fn paint_project(ui: &Ui, p: &Palette, rect: Rect, media: &MediaItem) {
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), p.lcd_well);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, p.stroke),
        StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        if media.is_audio_only() {
            Icon::Wave
        } else {
            Icon::Film
        },
        Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(14.0, 14.0)),
        p.accent,
        1.4,
    );

    let pill_w = if media.stats.is_some() { 64.0 } else { 8.0 };
    let name_rect = Rect::from_min_max(
        pos2(rect.left() + 28.0, rect.top() + 3.0),
        pos2(rect.right() - pill_w - 6.0, rect.bottom() - 3.0),
    );
    let label = widgets::ellipsize(
        &media.name,
        p.font_heading(10.8),
        ui.painter(),
        name_rect.width().max(24.0),
    );
    ui.painter().text(
        pos2(name_rect.left(), name_rect.top() + 1.0),
        Align2::LEFT_TOP,
        label,
        p.font_heading(10.8),
        p.text_bright,
    );
    let sub = if let Some(meta) = &media.meta {
        format!(
            "{} · {} · {}",
            util::format_duration(media.duration()),
            meta.resolution(),
            meta.fps_label()
        )
    } else {
        format!(
            "{} · {}",
            util::format_duration(media.duration()),
            media.extension()
        )
    };
    ui.painter().text(
        pos2(name_rect.left(), name_rect.bottom() - 1.0),
        Align2::LEFT_BOTTOM,
        widgets::ellipsize(
            &sub,
            p.font_mono(8.2),
            ui.painter(),
            name_rect.width().max(24.0),
        ),
        p.font_mono(8.2),
        p.faint,
    );

    if let Some(stats) = &media.stats {
        let label = format!(
            "{:.0}% kept",
            (100.0 - stats.percent_removed).clamp(0.0, 100.0)
        );
        let pill = Rect::from_min_size(
            pos2(rect.right() - 62.0, rect.center().y - 9.0),
            vec2(56.0, 18.0),
        );
        ui.painter().rect_filled(
            pill,
            CornerRadius::same(4),
            alpha(p.success, if p.dark { 28 } else { 22 }),
        );
        ui.painter().text(
            pill.center(),
            Align2::CENTER_CENTER,
            label,
            p.font_heading(8.4),
            p.success,
        );
    }
}

fn paint_project_empty(ui: &Ui, p: &Palette, rect: Rect) {
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), p.lcd_well);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, p.stroke),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "No sequence open · Drop media or Ctrl+O",
        p.font_body(10.0),
        p.faint,
    );
}

fn engine_pill(ui: &mut Ui, p: &Palette, label: &str, ok: bool) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), p.font_body(10.2), p.text);
    let width = galley.size().x + 30.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered());
    let color = if ok { p.success } else { p.warning };
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(6),
        mix(p.input, p.card_hover, hover),
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(
            1.0,
            if ok {
                alpha(color, 72)
            } else {
                alpha(color, 150)
            },
        ),
        StrokeKind::Inside,
    );
    widgets::dot(
        ui.painter(),
        pos2(rect.left() + 11.0, rect.center().y),
        2.6,
        color,
    );
    ui.painter().galley(
        pos2(rect.left() + 19.0, rect.center().y - galley.size().y / 2.0),
        galley,
        p.text,
    );
    response.on_hover_text("Auto-Editor engine · click to locate")
}

fn theme_pill(ui: &mut Ui, p: &Palette, mode: ThemeMode) -> Response {
    let icon = match mode {
        ThemeMode::Dark => Icon::Moon,
        ThemeMode::Light => Icon::Sun,
    };
    let tip = format!("Switch to {} mode", mode.toggled().label().to_lowercase());
    widgets::icon_button(ui, p, icon, &tip, false, 28.0)
}
