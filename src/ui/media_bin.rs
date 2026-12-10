use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Rect, Response, Sense, Stroke,
    StrokeKind, Ui,
};

use crate::model::MediaItem;
use crate::state::{Action, App, MediaFilter};
use crate::ui::icons::{self, Icon};
use crate::ui::scoped;
use crate::ui::theme::{self, alpha, mix, Palette};
use crate::ui::widgets;
use crate::util;

pub fn show(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>, rect: Rect) {
    let p = app.palette;
    theme::paint_panel(ui.painter(), rect, &p, 8, None);
    let inner = rect.shrink2(vec2(12.0, 9.0));

    let header = Rect::from_min_max(inner.min, pos2(inner.right(), inner.top() + 28.0));
    let title_galley =
        ui.painter()
            .layout_no_wrap("Libraries".to_owned(), p.font_heading(13.5), p.text_bright);
    let title_pos = pos2(
        header.left(),
        header.center().y - title_galley.size().y / 2.0,
    );
    let title_right = header.left() + title_galley.size().x;
    ui.painter().galley(title_pos, title_galley, p.text_bright);

    let count = app.media.len();
    let count_text = format!("{count} CLIP{}", if count == 1 { "" } else { "S" });
    ui.painter().text(
        pos2(title_right + 8.0, header.center().y),
        Align2::LEFT_CENTER,
        count_text,
        p.font_mono(8.2),
        p.faint,
    );
    scoped(
        ui,
        Rect::from_min_max(pos2(header.right() - 32.0, header.top()), header.max),
        Layout::right_to_left(Align::Center),
        |ui| {
            if widgets::icon_button(ui, &p, Icon::Import, "Import media (Ctrl+O)", false, 26.0)
                .clicked()
            {
                actions.push(Action::Import);
            }
        },
    );

    let search_rect = Rect::from_min_max(
        pos2(inner.left(), header.bottom() + 6.0),
        pos2(inner.right(), header.bottom() + 34.0),
    );
    scoped(ui, search_rect, Layout::top_down(Align::Min), |ui| {
        widgets::search_box(ui, &p, "media_search", &mut app.search, "Search clips");
    });

    let filter_rect = Rect::from_min_max(
        pos2(inner.left(), search_rect.bottom() + 7.0),
        pos2(inner.right(), search_rect.bottom() + 31.0),
    );
    scoped(
        ui,
        filter_rect,
        Layout::left_to_right(Align::Center),
        |ui| {
            for (filter, label) in [
                (MediaFilter::All, "All"),
                (MediaFilter::Video, "Video"),
                (MediaFilter::Audio, "Audio"),
            ] {
                if widgets::chip(ui, &p, label, app.media_filter == filter, true).clicked() {
                    app.media_filter = filter;
                }
            }
        },
    );

    let drop_h = 46.0;
    let drop_rect = Rect::from_min_max(pos2(inner.left(), inner.bottom() - drop_h), inner.max);
    let list_rect = Rect::from_min_max(
        pos2(inner.left(), filter_rect.bottom() + 8.0),
        pos2(inner.right(), drop_rect.top() - 8.0),
    );

    let query = app.search.trim().to_lowercase();
    let filter = app.media_filter;
    let visible: Vec<u64> = app
        .media
        .iter()
        .filter(|media| match filter {
            MediaFilter::All => true,
            MediaFilter::Video => !media.is_audio_only(),
            MediaFilter::Audio => media.is_audio_only(),
        })
        .filter(|media| query.is_empty() || media.name.to_lowercase().contains(&query))
        .map(|media| media.id)
        .collect();

    if visible.is_empty() {
        let card = Rect::from_min_max(
            pos2(list_rect.left(), list_rect.top() + 6.0),
            pos2(
                list_rect.right(),
                (list_rect.top() + 132.0).min(list_rect.bottom()),
            ),
        );
        if card.height() > 60.0 {
            theme::paint_card(ui.painter(), card, &p, 8);
            widgets::icon_in_circle(
                ui.painter(),
                pos2(card.center().x, card.top() + 36.0),
                17.0,
                if app.media.is_empty() {
                    Icon::Import
                } else {
                    Icon::Search
                },
                if app.media.is_empty() {
                    p.accent
                } else {
                    p.muted
                },
            );
            let title = if app.media.is_empty() {
                "No media imported"
            } else {
                "No matching clips"
            };
            ui.painter().text(
                pos2(card.center().x, card.top() + 70.0),
                Align2::CENTER_CENTER,
                title,
                p.font_heading(11.0),
                p.text,
            );
            ui.painter().text(
                pos2(card.center().x, card.top() + 88.0),
                Align2::CENTER_CENTER,
                "Drop footage or click Import",
                p.font_body(9.2),
                p.faint,
            );
        }
    } else {
        scoped(ui, list_rect, Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("media-bin-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for id in &visible {
                        let Some(media) = app.media.iter().find(|media| media.id == *id) else {
                            continue;
                        };
                        let selected = app.active_media == Some(*id);
                        let thumb_tex = app
                            .filmstrips
                            .get(id)
                            .and_then(|s| s.get(s.len() / 3).or_else(|| s.first()))
                            .map(|t| t.texture.id());
                        let (response, remove) = media_card(ui, &p, media, selected, thumb_tex);
                        if remove {
                            actions.push(Action::RemoveMedia(*id));
                        } else if response.clicked() {
                            actions.push(Action::SelectMedia(*id));
                        }
                    }
                    ui.add_space(4.0);
                });
        });
    }

    paint_drop_zone(ui, &p, drop_rect, actions);
}

fn media_card(
    ui: &mut Ui,
    p: &Palette,
    media: &MediaItem,
    selected: bool,
    thumb_tex: Option<egui::TextureId>,
) -> (Response, bool) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 64.0), Sense::click());
    let remove_rect = Rect::from_center_size(
        pos2(rect.right() - 13.0, rect.top() + 13.0),
        vec2(20.0, 20.0),
    );
    let remove_response = ui.interact(
        remove_rect,
        response.id.with("remove-media"),
        Sense::click(),
    );

    let is_hovered = response.hovered() || remove_response.hovered();
    let hover = ui.ctx().animate_bool_responsive(response.id, is_hovered);
    let radius = 7;
    let fill = if selected {
        p.card_active
    } else {
        mix(p.card, p.card_hover, hover)
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(radius), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(
            1.0,
            if selected {
                p.accent
            } else if hover > 0.1 {
                p.stroke_strong
            } else {
                p.stroke
            },
        ),
        StrokeKind::Inside,
    );
    if selected {
        ui.painter().rect_filled(
            Rect::from_min_max(
                pos2(rect.left() + 1.0, rect.top() + 10.0),
                pos2(rect.left() + 3.0, rect.bottom() - 10.0),
            ),
            CornerRadius::same(1),
            p.accent,
        );
    }

    let audio = media.is_audio_only();
    let thumb = Rect::from_min_size(
        pos2(rect.left() + 7.0, rect.center().y - 22.0),
        vec2(68.0, 44.0),
    );
    let (top, bottom) = if audio {
        (
            mix(p.audio_clip, Color32::WHITE, 0.14),
            mix(p.audio_clip, Color32::BLACK, 0.25),
        )
    } else {
        (p.video_clip_cap, mix(p.video_clip, Color32::BLACK, 0.28))
    };
    if let Some(tex_id) = thumb_tex {
        ui.painter().image(
            tex_id,
            thumb,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        theme::paint_vertical_gradient(ui.painter(), thumb, 5, top, bottom);
        icons::paint(
            ui.painter(),
            if audio { Icon::Wave } else { Icon::Film },
            Rect::from_center_size(thumb.center() - vec2(0.0, 4.0), vec2(18.0, 18.0)),
            alpha(Color32::WHITE, 210),
            1.4,
        );
    }
    ui.painter().rect_stroke(
        thumb,
        CornerRadius::same(5),
        Stroke::new(1.0, alpha(Color32::WHITE, 42)),
        StrokeKind::Inside,
    );
    if let Some(meta) = &media.meta {
        if meta.duration > 0.0 {
            let badge = Rect::from_min_size(
                pos2(thumb.left() + 3.0, thumb.bottom() - 14.0),
                vec2(34.0, 11.0),
            );
            ui.painter().rect_filled(
                badge,
                CornerRadius::same(3),
                Color32::from_rgba_unmultiplied(0, 0, 0, 165),
            );
            ui.painter().text(
                badge.center(),
                Align2::CENTER_CENTER,
                util::format_duration(meta.duration),
                p.font_mono(7.4),
                Color32::WHITE,
            );
        }
    }

    let text_left = thumb.right() + 9.0;
    let text_right = rect.right() - 12.0;
    let name_width = (text_right - text_left - 12.0).max(10.0);
    let name = widgets::ellipsize(&media.name, p.font_heading(10.6), ui.painter(), name_width);
    ui.painter().text(
        pos2(text_left, rect.top() + 9.0),
        Align2::LEFT_TOP,
        name,
        p.font_heading(10.6),
        if selected { p.text_bright } else { p.text },
    );

    let (meta_text, meta_color) = if let Some(error) = &media.probe_error {
        (error.clone(), p.danger)
    } else if media.analyzing {
        ("Analysing cuts…".to_owned(), p.cyan)
    } else if let Some(error) = &media.analysis_error {
        (error.clone(), p.warning)
    } else if media.meta.is_some() {
        (media.meta_line(), p.muted)
    } else {
        ("Reading media…".to_owned(), p.faint)
    };
    let meta_text = widgets::ellipsize(&meta_text, p.font_body(9.2), ui.painter(), name_width);
    ui.painter().text(
        pos2(text_left, rect.top() + 26.0),
        Align2::LEFT_TOP,
        meta_text,
        p.font_body(9.2),
        meta_color,
    );

    let footer = if media.analyzing {
        "Building waveform + cut map".to_owned()
    } else if let Some(stats) = &media.stats {
        format!(
            "{} clips · {:.0}% removed",
            stats.clips, stats.percent_removed
        )
    } else if media.has_analysis() {
        "Cuts ready".to_owned()
    } else {
        media.extension()
    };
    let footer = widgets::ellipsize(&footer, p.font_mono(8.0), ui.painter(), name_width);
    ui.painter().text(
        pos2(text_left, rect.top() + 43.0),
        Align2::LEFT_TOP,
        footer,
        p.font_mono(8.0),
        if media.stats.is_some() {
            p.success
        } else {
            p.faint
        },
    );

    if remove_response.hovered() || hover > 0.35 {
        ui.painter().circle_filled(
            remove_rect.center(),
            8.5,
            alpha(p.danger, if remove_response.hovered() { 56 } else { 22 }),
        );
        icons::paint(
            ui.painter(),
            Icon::Trash,
            remove_rect.shrink(4.0),
            if remove_response.hovered() {
                p.danger
            } else {
                p.muted
            },
            1.3,
        );
    }

    (response, remove_response.clicked())
}

fn paint_drop_zone(ui: &mut Ui, p: &Palette, rect: Rect, actions: &mut Vec<Action>) {
    let response = ui.interact(
        rect,
        ui.make_persistent_id("media-drop-zone"),
        Sense::click(),
    );
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(7),
        mix(p.input, p.card_hover, hover),
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(
            1.0,
            if hover > 0.2 {
                alpha(p.accent, 140)
            } else {
                p.stroke
            },
        ),
        StrokeKind::Inside,
    );
    widgets::icon_in_circle(
        ui.painter(),
        pos2(rect.left() + 24.0, rect.center().y),
        11.0,
        Icon::Import,
        if hover > 0.2 { p.accent } else { p.muted },
    );
    ui.painter().text(
        pos2(rect.left() + 43.0, rect.center().y - 6.0),
        Align2::LEFT_CENTER,
        "Drop media here",
        p.font_heading(10.0),
        if hover > 0.2 { p.text_bright } else { p.text },
    );
    ui.painter().text(
        pos2(rect.left() + 43.0, rect.center().y + 7.0),
        Align2::LEFT_CENTER,
        "or click to browse",
        p.font_body(8.6),
        p.faint,
    );
    if response.clicked() {
        actions.push(Action::Import);
    }
}
