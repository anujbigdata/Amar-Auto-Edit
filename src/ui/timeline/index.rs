use crate::model::{SegmentKind, TimelineSlice};
use crate::state::{Action, App, IndexFilter};
use crate::ui::scoped;
use crate::ui::theme::alpha;
use crate::ui::widgets;
use crate::util;
use egui::{pos2, vec2, Align, Align2, CornerRadius, Layout, Rect, Sense, Stroke, StrokeKind, Ui};

pub(super) fn draw_timeline_index(
    app: &mut App,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
    rect: Rect,
) {
    let p = app.palette;
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), p.track_well);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, p.stroke),
        StrokeKind::Inside,
    );

    let inner = rect.shrink(8.0);
    let search_rect = Rect::from_min_max(inner.min, pos2(inner.right(), inner.top() + 28.0));
    scoped(ui, search_rect, Layout::top_down(Align::Min), |ui| {
        widgets::search_box(
            ui,
            &p,
            "index_search",
            &mut app.index_search,
            "Filter clips & cuts",
        );
    });

    let filter_rect = Rect::from_min_max(
        pos2(inner.left(), search_rect.bottom() + 6.0),
        pos2(inner.right(), search_rect.bottom() + 30.0),
    );
    scoped(
        ui,
        filter_rect,
        Layout::left_to_right(Align::Center),
        |ui| {
            for (f, label) in [
                (IndexFilter::All, "All"),
                (IndexFilter::Kept, "Kept"),
                (IndexFilter::Removed, "Removed"),
            ] {
                if widgets::chip(ui, &p, label, app.index_filter == f, true).clicked() {
                    app.index_filter = f;
                }
            }
        },
    );

    let list_rect = Rect::from_min_max(pos2(inner.left(), filter_rect.bottom() + 6.0), inner.max);
    let Some(media) = app.active_item() else {
        ui.painter().text(
            list_rect.center(),
            Align2::CENTER_CENTER,
            "No active clip",
            p.font_body(10.0),
            p.faint,
        );
        return;
    };

    let fps = media.fps();
    let playhead = app.playhead;
    let query = app.index_search.trim().to_lowercase();
    let filter = app.index_filter;
    let slices: Vec<TimelineSlice> = media
        .timeline_slices()
        .into_iter()
        .filter(|s| match filter {
            IndexFilter::All => true,
            IndexFilter::Kept => !s.removed,
            IndexFilter::Removed => s.removed,
        })
        .filter(|s| {
            if query.is_empty() {
                return true;
            }
            let title = slice_label(s);
            title.to_lowercase().contains(&query)
                || util::format_timecode(s.start, fps).contains(&query)
        })
        .collect();

    if slices.is_empty() {
        ui.painter().text(
            list_rect.center(),
            Align2::CENTER_CENTER,
            "No matching segments",
            p.font_body(9.6),
            p.faint,
        );
        return;
    }

    scoped(ui, list_rect, Layout::top_down(Align::Min), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("timeline-index-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                for slice in &slices {
                    let active = playhead >= slice.start - 0.002 && playhead <= slice.end + 0.002;
                    let (row_rect, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                    let hover = resp.hovered();
                    if active || hover {
                        ui.painter().rect_filled(
                            row_rect,
                            CornerRadius::same(4),
                            if active { p.card_active } else { p.card_hover },
                        );
                    }
                    if active {
                        ui.painter().rect_stroke(
                            row_rect,
                            CornerRadius::same(4),
                            Stroke::new(1.0, alpha(p.accent, 150)),
                            StrokeKind::Inside,
                        );
                    }
                    let role_col = if slice.removed {
                        p.danger
                    } else {
                        match slice.kind {
                            SegmentKind::Keep => p.video_clip_cap,
                            SegmentKind::Muted => p.warning,
                            SegmentKind::Speed(_) => p.cyan,
                        }
                    };
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            pos2(row_rect.left() + 5.0, row_rect.top() + 5.0),
                            vec2(3.0, row_rect.height() - 10.0),
                        ),
                        CornerRadius::same(1),
                        role_col,
                    );
                    ui.painter().text(
                        pos2(row_rect.left() + 13.0, row_rect.center().y),
                        Align2::LEFT_CENTER,
                        slice_label(slice),
                        p.font_body(9.8),
                        if slice.removed {
                            p.muted
                        } else if active {
                            p.text_bright
                        } else {
                            p.text
                        },
                    );
                    ui.painter().text(
                        pos2(row_rect.right() - 56.0, row_rect.center().y),
                        Align2::RIGHT_CENTER,
                        util::format_timecode(slice.start, fps),
                        p.font_mono(8.2),
                        p.faint,
                    );
                    ui.painter().text(
                        pos2(row_rect.right() - 6.0, row_rect.center().y),
                        Align2::RIGHT_CENTER,
                        util::format_duration_precise(slice.duration()),
                        p.font_mono(8.2),
                        role_col,
                    );
                    if resp.clicked() {
                        actions.push(Action::SeekTime(slice.start));
                    }
                }
            });
    });
}

fn slice_label(slice: &TimelineSlice) -> String {
    if slice.removed {
        "Removed gap".to_owned()
    } else if let Some(badge) = slice.kind.badge() {
        format!("Clip {:02} · {badge}", slice.index)
    } else {
        format!("Clip {:02}", slice.index)
    }
}
