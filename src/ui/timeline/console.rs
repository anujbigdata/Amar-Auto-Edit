use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Layout, Rect, Stroke, StrokeKind, Ui, UiBuilder,
};

use crate::state::{Action, App};
use crate::ui::icons::Icon;
use crate::ui::scoped;
use crate::ui::widgets::{self, ButtonKind, ToastKind};

pub(super) fn console(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>, body: Rect) {
    let p = app.palette;
    ui.painter()
        .rect_filled(body, CornerRadius::same(6), p.stage);
    ui.painter().rect_stroke(
        body,
        CornerRadius::same(6),
        Stroke::new(1.0, p.stroke),
        StrokeKind::Inside,
    );

    let header = Rect::from_min_max(
        pos2(body.left() + 10.0, body.top() + 6.0),
        pos2(body.right() - 10.0, body.top() + 30.0),
    );
    scoped(ui, header, Layout::left_to_right(Align::Center), |ui| {
        ui.label(
            egui::RichText::new(format!("CONSOLE OUTPUT · {} lines", app.logs.len()))
                .font(p.font_mono(8.4))
                .color(p.faint),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let has_logs = !app.logs.is_empty();
            if widgets::button(
                ui,
                &p,
                "Clear",
                Some(Icon::Trash),
                ButtonKind::Ghost,
                has_logs,
                false,
            )
            .clicked()
            {
                actions.push(Action::ClearLogs);
            }
            if widgets::chip(ui, &p, "Copy logs", false, has_logs)
                .on_hover_text("Copy all console output to clipboard")
                .clicked()
            {
                ui.ctx().copy_text(app.logs.join("\n"));
                app.notify("Copied console logs to clipboard.", ToastKind::Info);
            }
        });
    });

    ui.painter().line_segment(
        [
            pos2(body.left() + 1.0, header.bottom() + 2.0),
            pos2(body.right() - 1.0, header.bottom() + 2.0),
        ],
        Stroke::new(1.0, p.stroke),
    );

    let scroll_rect = Rect::from_min_max(
        pos2(body.left() + 10.0, header.bottom() + 6.0),
        pos2(body.right() - 10.0, body.bottom() - 8.0),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(scroll_rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.set_clip_rect(scroll_rect);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    if app.logs.is_empty() {
                        ui.label(
                            egui::RichText::new("The Auto-Editor console will appear here.")
                                .font(p.font_body(10.8))
                                .color(p.faint),
                        );
                    }
                    for line in &app.logs {
                        let color = if line.starts_with("Error!") || line.contains("failed") {
                            p.danger
                        } else if line.starts_with("Finished.") || line.contains("complete") {
                            p.success
                        } else if line.starts_with('>') {
                            p.cyan
                        } else if line.starts_with('·') || line.starts_with("  ") {
                            p.muted
                        } else {
                            Color32::from_rgb(206, 212, 226)
                        };
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(line)
                                    .font(p.font_mono(10.2))
                                    .color(color),
                            )
                            .truncate()
                            .selectable(true),
                        );
                    }
                    ui.add_space(4.0);
                });
        },
    );
    let _ = vec2(0.0, 0.0);
}
