mod edit_tab;
mod export_tab;
mod queue;

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui,
};

use crate::model::{Container, OutputFormat, VideoCodec};
use crate::state::{Action, App, InspectorTab};
use crate::ui::icons::Icon;
use crate::ui::scoped;
use crate::ui::theme::{self, alpha, mix, Palette};
use crate::ui::widgets::{self, ButtonKind};
use crate::util;

pub fn show(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>, rect: Rect) {
    let p = app.palette;
    theme::paint_panel(ui.painter(), rect, &p, 8, None);
    let inner = rect.shrink2(vec2(12.0, 9.0));

    let header = Rect::from_min_max(inner.min, pos2(inner.right(), inner.top() + 28.0));
    let title_galley =
        ui.painter()
            .layout_no_wrap("Inspector".to_owned(), p.font_heading(13.5), p.text_bright);
    let title_pos = pos2(
        header.left(),
        header.center().y - title_galley.size().y / 2.0,
    );
    let title_right = header.left() + title_galley.size().x;
    ui.painter().galley(title_pos, title_galley, p.text_bright);

    let kicker = match app.inspector_tab {
        InspectorTab::Edit => "CUT & DETECT",
        InspectorTab::Export => "ENCODE & DELIVER",
    };
    ui.painter().text(
        pos2(title_right + 8.0, header.center().y),
        Align2::LEFT_CENTER,
        kicker,
        p.font_mono(7.8),
        p.faint,
    );
    if let Some(version) = &app.exe_version {
        ui.painter().text(
            pos2(header.right(), header.center().y),
            Align2::RIGHT_CENTER,
            format!("v{version}"),
            p.font_mono(7.8),
            p.faint,
        );
    }

    let tabs = Rect::from_min_max(
        pos2(inner.left(), header.bottom() + 6.0),
        pos2(inner.right(), header.bottom() + 36.0),
    );
    let current = match app.inspector_tab {
        InspectorTab::Edit => 0,
        InspectorTab::Export => 1,
    };
    scoped(ui, tabs, Layout::top_down(Align::Min), |ui| {
        if let Some(index) = widgets::segmented(ui, &p, &["Edit", "Export"], current, 29.0) {
            app.inspector_tab = if index == 0 {
                InspectorTab::Edit
            } else {
                InspectorTab::Export
            };
        }
    });

    let export_tab_active = matches!(app.inspector_tab, InspectorTab::Export);
    let stream_issue = export_stream_issue(app);
    let footer_h = if export_tab_active {
        if stream_issue.is_some() {
            116.0
        } else {
            88.0
        }
    } else {
        0.0
    };

    let content = Rect::from_min_max(
        pos2(inner.left(), tabs.bottom() + 8.0),
        pos2(inner.right(), inner.bottom() - footer_h),
    );
    scoped(ui, content, Layout::top_down(Align::Min), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("inspector-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 7.0;
                match app.inspector_tab {
                    InspectorTab::Edit => edit_tab::edit_tab(app, ui, actions),
                    InspectorTab::Export => export_tab::export_tab(app, ui, actions),
                }
                ui.add_space(6.0);
            });
    });

    if export_tab_active {
        let footer = Rect::from_min_max(
            pos2(inner.left(), inner.bottom() - footer_h + 4.0),
            inner.max,
        );
        export_footer(app, ui, actions, footer, stream_issue);
    }
}

pub(super) fn select_row<T: PartialEq + Copy>(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    id: &str,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).font(p.font_body(10.4)).color(p.muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            changed = widgets::select(ui, p, id, value, options, 152.0);
        });
    });
    changed
}

enum StreamIssue {
    VideoDisabled,
    AudioDisabled,
    NoVideoStream,
    NoAudioStream,
    ProResInMp4,
}

fn export_stream_issue(app: &App) -> Option<StreamIssue> {
    let meta = app.active_item().and_then(|m| m.meta.as_ref());
    match app.export.format {
        OutputFormat::Video => {
            if !app.edit.keep_video {
                Some(StreamIssue::VideoDisabled)
            } else if meta.map(|m| !m.has_video).unwrap_or(false) {
                Some(StreamIssue::NoVideoStream)
            } else if app.export.codec == VideoCodec::ProRes
                && app.export.container == Container::Mp4
            {
                Some(StreamIssue::ProResInMp4)
            } else {
                None
            }
        }
        OutputFormat::Audio => {
            if !app.edit.keep_audio {
                Some(StreamIssue::AudioDisabled)
            } else if meta.map(|m| !m.has_audio).unwrap_or(false) {
                Some(StreamIssue::NoAudioStream)
            } else {
                None
            }
        }
        OutputFormat::Timeline => None,
    }
}

fn export_footer(
    app: &mut App,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
    rect: Rect,
    stream_issue: Option<StreamIssue>,
) {
    let p = app.palette;
    ui.painter().line_segment(
        [
            pos2(rect.left(), rect.top()),
            pos2(rect.right(), rect.top()),
        ],
        Stroke::new(1.0, p.stroke_strong),
    );

    let dest = Rect::from_min_size(
        pos2(rect.left(), rect.top() + 8.0),
        vec2(rect.width(), 34.0),
    );
    destination_row(app, ui, actions, dest);

    if let Some(issue) = &stream_issue {
        let msg = match issue {
            StreamIssue::VideoDisabled => "Enable 'Include video' in Edit tab.",
            StreamIssue::AudioDisabled => "Enable 'Include audio' in Edit tab.",
            StreamIssue::NoVideoStream => "Audio-only clip: switch to Audio.",
            StreamIssue::NoAudioStream => "Clip has no audio stream.",
            StreamIssue::ProResInMp4 => "ProRes requires MOV or MKV container.",
        };
        let warn_y = dest.bottom() + 14.0;
        ui.painter().text(
            pos2(rect.left(), warn_y),
            Align2::LEFT_CENTER,
            msg,
            p.font_body(8.6),
            p.warning,
        );
        if matches!(issue, StreamIssue::NoVideoStream) {
            let chip_rect =
                Rect::from_min_size(pos2(rect.right() - 88.0, warn_y - 10.0), vec2(88.0, 20.0));
            scoped(ui, chip_rect, Layout::right_to_left(Align::Center), |ui| {
                if widgets::chip(ui, &p, "Use Audio", false, true).clicked() {
                    actions.push(Action::SetExportFormat(OutputFormat::Audio));
                }
            });
        }
    }

    let has_media = app.active_item().is_some();
    let has_meta = app
        .active_item()
        .map(|media| media.meta.is_some())
        .unwrap_or(false);
    let stream_ok = stream_issue.is_none();
    let ready = has_media && has_meta && stream_ok && app.job.is_none();

    let gap = 8.0;
    let half = (rect.width() - gap) * 0.5;
    let top = rect.bottom() - 32.0;
    let export_rect = Rect::from_min_size(pos2(rect.left(), top), vec2(half, 32.0));
    scoped(ui, export_rect, Layout::top_down(Align::Min), |ui| {
        let label = if app.job.is_some() {
            "Rendering…"
        } else {
            "Export now"
        };
        if widgets::button(
            ui,
            &p,
            label,
            Some(Icon::Export),
            ButtonKind::Primary,
            ready,
            true,
        )
        .clicked()
        {
            actions.push(Action::ExportNow);
        }
    });
    let queue_rect = Rect::from_min_size(pos2(rect.left() + half + gap, top), vec2(half, 32.0));
    scoped(ui, queue_rect, Layout::top_down(Align::Min), |ui| {
        if widgets::button(
            ui,
            &p,
            "Add to queue",
            Some(Icon::Plus),
            ButtonKind::Secondary,
            has_media && has_meta && stream_ok,
            true,
        )
        .clicked()
        {
            actions.push(Action::Enqueue);
        }
    });
}

fn destination_row(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>, rect: Rect) {
    let p = app.palette;
    let output = app.export.output.clone();
    theme::paint_card(ui.painter(), rect, &p, 6);
    crate::ui::icons::paint(
        ui.painter(),
        Icon::Folder,
        Rect::from_center_size(pos2(rect.left() + 15.0, rect.center().y), vec2(14.0, 14.0)),
        p.accent,
        1.4,
    );
    let name = output
        .as_ref()
        .map(|path| util::file_name_or_default(path))
        .unwrap_or_else(|| "Choose an output file".to_owned());
    let dir = output
        .as_ref()
        .and_then(|path| path.parent())
        .map(util::sanitize_path_text)
        .unwrap_or_else(|| "No destination selected".to_owned());
    let text_width = (rect.width() - 72.0).max(20.0);
    ui.painter().text(
        pos2(rect.left() + 28.0, rect.top() + 6.0),
        Align2::LEFT_TOP,
        widgets::ellipsize(&name, p.font_heading(9.4), ui.painter(), text_width),
        p.font_heading(9.4),
        p.text_bright,
    );
    ui.painter().text(
        pos2(rect.left() + 28.0, rect.bottom() - 6.0),
        Align2::LEFT_BOTTOM,
        widgets::ellipsize(&dir, p.font_mono(7.2), ui.painter(), text_width),
        p.font_mono(7.2),
        p.faint,
    );

    let browse = Rect::from_min_max(rect.min, pos2(rect.right() - 30.0, rect.bottom()));
    let reveal =
        Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(22.0, 22.0));
    let browse_response = ui.interact(
        browse,
        ui.make_persistent_id("destination-browse"),
        Sense::click(),
    );
    let reveal_response = ui.interact(
        reveal,
        ui.make_persistent_id("destination-reveal"),
        Sense::click(),
    );
    if browse_response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if browse_response.clicked() {
        actions.push(Action::BrowseOutput);
    }
    let reveal_hover = ui
        .ctx()
        .animate_bool_responsive(reveal_response.id, reveal_response.hovered());
    ui.painter().rect_filled(
        reveal,
        CornerRadius::same(5),
        mix(Color32::TRANSPARENT, p.card_hover, reveal_hover),
    );
    crate::ui::icons::paint(
        ui.painter(),
        Icon::Reveal,
        reveal.shrink(5.0),
        mix(p.faint, p.text_bright, reveal_hover),
        1.3,
    );
    if reveal_response.on_hover_text("Reveal output").clicked() {
        actions.push(Action::RevealOutput);
    }
}

pub(super) fn render_card(app: &App, ui: &mut Ui, actions: &mut Vec<Action>) {
    let p = app.palette;
    let Some(active) = &app.job else {
        return;
    };
    let progress = active.progress.as_ref();
    let name = active
        .output
        .file_name()
        .map(|name| util::sanitize_display_text(&name.to_string_lossy()))
        .unwrap_or_else(|| util::sanitize_display_text(&active.label));
    let fraction = progress
        .map(|progress| {
            if progress.total > 0.0 {
                (progress.done / progress.total).clamp(0.0, 1.0) as f32
            } else {
                0.0
            }
        })
        .unwrap_or(0.0);
    let eta = progress.map(|p| p.eta).unwrap_or(-1.0);

    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 78.0), Sense::hover());
    theme::paint_card(ui.painter(), rect, &p, 7);
    ui.painter().text(
        pos2(rect.left() + 11.0, rect.top() + 8.0),
        Align2::LEFT_TOP,
        "RENDERING",
        p.font_heading(7.8),
        p.warning,
    );
    ui.painter().text(
        pos2(rect.left() + 11.0, rect.top() + 20.0),
        Align2::LEFT_TOP,
        widgets::ellipsize(
            &name,
            p.font_heading(10.0),
            ui.painter(),
            rect.width() - 96.0,
        ),
        p.font_heading(10.0),
        p.text,
    );
    ui.painter().text(
        pos2(rect.right() - 11.0, rect.top() + 20.0),
        Align2::RIGHT_TOP,
        format!("{:.0}%", fraction * 100.0),
        p.font_mono(9.8),
        p.cyan,
    );
    let bar = Rect::from_min_size(
        pos2(rect.left() + 11.0, rect.top() + 43.0),
        vec2(rect.width() - 22.0, 4.5),
    );
    theme::paint_progress(ui.painter(), bar, &p, fraction, app.frame_time as f32 * 0.7);
    let eta_text = if eta > 0.0 {
        format!(
            "{} remaining · {}",
            util::format_duration(eta),
            active
                .progress
                .as_ref()
                .map(|p| util::sanitize_display_text(&p.title))
                .unwrap_or_default()
        )
    } else {
        "Preparing the encoder…".to_owned()
    };
    ui.painter().text(
        pos2(rect.left() + 11.0, rect.bottom() - 8.0),
        Align2::LEFT_BOTTOM,
        widgets::ellipsize(
            &eta_text,
            p.font_mono(7.4),
            ui.painter(),
            rect.width() - 102.0,
        ),
        p.font_mono(7.4),
        p.faint,
    );
    let cancel_rect = Rect::from_min_size(
        pos2(rect.right() - 88.0, rect.bottom() - 32.0),
        vec2(78.0, 24.0),
    );
    scoped(
        ui,
        cancel_rect,
        Layout::left_to_right(Align::Center),
        |ui| {
            if widgets::button(
                ui,
                &p,
                "Cancel",
                Some(Icon::Close),
                ButtonKind::Danger,
                true,
                true,
            )
            .clicked()
            {
                actions.push(Action::CancelJob);
            }
        },
    );
}

pub(super) fn note(ui: &mut Ui, p: &Palette, text: &str, color: Color32) {
    let mut styled = text.to_owned();
    if text.chars().count() > 155 {
        styled = format!("{}…", text.chars().take(152).collect::<String>());
    }
    let width = ui.available_width();
    let galley = ui
        .painter()
        .layout(styled, p.font_body(8.8), color, (width - 18.0).max(40.0));
    let (rect, _) = ui.allocate_exact_size(vec2(width, galley.size().y + 12.0), Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(6),
        alpha(color, if p.dark { 16 } else { 14 }),
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, alpha(color, 44)),
        StrokeKind::Inside,
    );
    ui.painter().galley(
        pos2(rect.left() + 9.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
}
