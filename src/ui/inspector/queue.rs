use super::note;
use crate::model::QueueStatus;
use crate::state::{Action, App};
use crate::ui::icons::Icon;
use crate::ui::theme;
use crate::ui::widgets::{self, ButtonKind};
use crate::util;
use egui::{pos2, vec2, Align2, Rect, Sense, Ui};

pub(super) fn queue_section(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>) {
    let p = app.palette;
    let pending = app.queue_pending();
    let finished = app.queue_finished_count();
    let ready_clips = app.media.iter().filter(|m| m.meta.is_some()).count();
    widgets::section_label(ui, &p, "Batch & Queue", Some(&format!("{pending} pending")));

    if widgets::button(
        ui,
        &p,
        &format!("Queue all clips ({ready_clips})"),
        Some(Icon::Queue),
        ButtonKind::Secondary,
        ready_clips > 0 && app.exe.is_some(),
        true,
    )
    .on_hover_text("Enqueue all loaded clips using current Edit & Export settings")
    .clicked()
    {
        actions.push(Action::EnqueueAll);
    }

    let dir_label = app
        .batch_output_dir
        .as_ref()
        .map(|d| util::truncate_middle(&util::sanitize_path_text(d), 26))
        .unwrap_or_else(|| "Folder: Next to each clip".to_owned());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if widgets::chip(ui, &p, &dir_label, app.batch_output_dir.is_some(), true)
            .on_hover_text("Pick shared batch output folder (optional)")
            .clicked()
        {
            actions.push(Action::PickBatchDir);
        }
        if app.batch_output_dir.is_some()
            && widgets::chip(ui, &p, "Reset", false, true)
                .on_hover_text("Save next to each source clip instead")
                .clicked()
        {
            actions.push(Action::ClearBatchDir);
        }
    });

    if app.queue.is_empty() {
        note(
            ui,
            &p,
            "Add export variants to render them sequentially in the background.",
            p.faint,
        );
        return;
    }

    let items: Vec<(u64, String, std::path::PathBuf, QueueStatus, Option<String>)> = app
        .queue
        .iter()
        .map(|item| {
            (
                item.id,
                util::sanitize_display_text(&item.label),
                item.output.clone(),
                item.status,
                item.error
                    .as_deref()
                    .map(util::sanitize_display_text),
            )
        })
        .collect();

    for (id, label, output, status, error) in &items {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
        theme::paint_card(ui.painter(), rect, &p, 6);
        let (color, status_label) = match status {
            QueueStatus::Pending => (p.faint, "Pending"),
            QueueStatus::Current => (p.cyan, "Rendering"),
            QueueStatus::Done => (p.success, "Done"),
            QueueStatus::Failed => (p.danger, "Failed"),
        };
        widgets::dot(
            ui.painter(),
            pos2(rect.left() + 12.0, rect.center().y),
            2.8,
            color,
        );
        ui.painter().text(
            pos2(rect.left() + 22.0, rect.top() + 7.0),
            Align2::LEFT_TOP,
            widgets::ellipsize(label, p.font_body(9.2), ui.painter(), rect.width() - 102.0),
            p.font_body(9.2),
            p.text,
        );
        let sub = error.clone().unwrap_or_else(|| {
            output
                .file_name()
                .map(|name| util::sanitize_display_text(&name.to_string_lossy()))
                .unwrap_or_default()
        });
        ui.painter().text(
            pos2(rect.left() + 22.0, rect.bottom() - 7.0),
            Align2::LEFT_BOTTOM,
            widgets::ellipsize(&sub, p.font_mono(7.4), ui.painter(), rect.width() - 102.0),
            p.font_mono(7.4),
            if matches!(status, QueueStatus::Failed) {
                p.danger
            } else {
                p.faint
            },
        );
        ui.painter().text(
            pos2(rect.right() - 24.0, rect.center().y),
            Align2::RIGHT_CENTER,
            status_label,
            p.font_mono(7.4),
            color,
        );
        if !app.is_queue_current(*id) {
            let remove =
                Rect::from_center_size(pos2(rect.right() - 9.0, rect.center().y), vec2(18.0, 18.0));
            let response = ui.interact(
                remove,
                ui.make_persistent_id(("remove-queue", *id)),
                Sense::click(),
            );
            if response.hovered() {
                crate::ui::icons::paint(
                    ui.painter(),
                    Icon::Close,
                    remove.shrink(5.0),
                    p.danger,
                    1.3,
                );
            }
            if response.clicked() {
                actions.push(Action::RemoveQueue(*id));
            }
        }
    }

    ui.add_space(2.0);
    let start_enabled = pending > 0 && app.job.is_none() && !app.queue_running;
    if widgets::button(
        ui,
        &p,
        &if app.queue_running {
            "Queue running…".to_owned()
        } else {
            format!("Start queue · {pending}")
        },
        Some(Icon::Play),
        ButtonKind::Secondary,
        start_enabled,
        true,
    )
    .clicked()
    {
        actions.push(Action::StartQueue);
    }
    if finished > 0
        && widgets::button(
            ui,
            &p,
            &format!("Clear finished ({finished})"),
            Some(Icon::Trash),
            ButtonKind::Ghost,
            true,
            true,
        )
        .clicked()
    {
        actions.push(Action::ClearFinishedQueue);
    }
}
