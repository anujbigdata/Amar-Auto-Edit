//! Reusable FCP-styled pro-app controls.
//!
//! Fixes slider click-to-seek and `Response::mark_changed()`, prevents NaN
//! propagation, and gives search boxes distinct ID salts.

use std::time::Instant;

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, Response, Sense,
    Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2,
};

use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, alpha, mix, Palette};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

pub fn button(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    icon: Option<Icon>,
    kind: ButtonKind,
    enabled: bool,
    full_width: bool,
) -> Response {
    let font = p.font_heading(if kind == ButtonKind::Primary {
        12.4
    } else {
        12.0
    });
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, p.text_bright);
    let height = if kind == ButtonKind::Primary {
        32.0
    } else {
        30.0
    };
    let icon_space = if icon.is_some() { 18.0 } else { 0.0 };
    let text_w = galley.size().x;
    let width = if full_width {
        ui.available_width()
    } else {
        (text_w + icon_space + 24.0).max(66.0)
    };

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered() && enabled);

    let r = CornerRadius::same(7);
    let fg = match kind {
        ButtonKind::Primary => {
            if enabled {
                let top = mix(p.accent, Color32::WHITE, 0.10 + hover * 0.10);
                let bottom = mix(p.accent_deep, p.accent, 0.25 + hover * 0.15);
                theme::paint_vertical_gradient(ui.painter(), rect, 7, top, bottom);
                ui.painter().rect_stroke(
                    rect,
                    r,
                    Stroke::new(1.0, alpha(Color32::WHITE, 46)),
                    StrokeKind::Inside,
                );
                Color32::WHITE
            } else {
                ui.painter().rect_filled(rect, r, alpha(p.accent, 34));
                alpha(p.text_bright, 88)
            }
        }
        ButtonKind::Secondary | ButtonKind::Ghost => {
            let fill = if kind == ButtonKind::Ghost {
                alpha(p.card, (hover * 170.0) as u8)
            } else {
                mix(p.card, p.card_hover, hover)
            };
            ui.painter().rect_filled(rect, r, fill);
            if kind == ButtonKind::Secondary || hover > 0.1 {
                ui.painter().rect_stroke(
                    rect,
                    r,
                    Stroke::new(
                        1.0,
                        if hover > 0.1 {
                            p.stroke_strong
                        } else {
                            p.stroke
                        },
                    ),
                    StrokeKind::Inside,
                );
            }
            if enabled {
                if hover > 0.1 {
                    p.text_bright
                } else {
                    p.text
                }
            } else {
                alpha(p.text, 80)
            }
        }
        ButtonKind::Danger => {
            let base = alpha(p.danger, if hover > 0.1 { 52 } else { 28 });
            ui.painter().rect_filled(rect, r, base);
            ui.painter().rect_stroke(
                rect,
                r,
                Stroke::new(1.0, alpha(p.danger, 120)),
                StrokeKind::Inside,
            );
            p.danger
        }
    };

    let icon_w = if icon.is_some() { 15.0 } else { 0.0 };
    let total = text_w + if icon.is_some() { icon_w + 6.0 } else { 0.0 };
    let start_x = rect.center().x - total / 2.0;
    if let Some(icon) = icon {
        icons::paint(
            ui.painter(),
            icon,
            Rect::from_center_size(
                pos2(start_x + icon_w / 2.0, rect.center().y),
                vec2(icon_w, icon_w),
            ),
            fg,
            1.5,
        );
    }
    let text_x = start_x + if icon.is_some() { icon_w + 6.0 } else { 0.0 };
    let text_pos = pos2(text_x, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_pos, galley, fg);

    response
}

pub fn icon_button(
    ui: &mut Ui,
    p: &Palette,
    icon: Icon,
    tip: &str,
    active: bool,
    size: f32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered());
    let radius = (size * 0.24) as u8;
    if active || hover > 0.01 {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(radius),
            if active {
                p.accent_soft
            } else {
                alpha(p.card_hover, (hover * 210.0) as u8)
            },
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(radius),
            Stroke::new(
                1.0,
                if active {
                    alpha(p.accent, 150)
                } else {
                    p.stroke
                },
            ),
            StrokeKind::Inside,
        );
    }
    let ink = if active {
        p.accent
    } else if hover > 0.2 {
        p.text_bright
    } else {
        p.muted
    };
    icons::paint(ui.painter(), icon, rect.shrink(size * 0.24), ink, 1.5);
    response.on_hover_text(tip)
}

pub fn chip(ui: &mut Ui, p: &Palette, label: &str, selected: bool, enabled: bool) -> Response {
    let font = p.font_heading(11.0);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, p.text);
    let (rect, response) = ui.allocate_exact_size(
        vec2(galley.size().x + 18.0, 24.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered() && enabled);
    let r = CornerRadius::same(6);
    if selected {
        ui.painter().rect_filled(rect, r, p.accent_soft);
        ui.painter().rect_stroke(
            rect,
            r,
            Stroke::new(1.0, alpha(p.accent, 175)),
            StrokeKind::Inside,
        );
    } else {
        ui.painter().rect_filled(
            rect,
            r,
            if enabled {
                mix(alpha(p.card, 140), p.card_hover, hover)
            } else {
                alpha(p.card, 80)
            },
        );
        ui.painter().rect_stroke(
            rect,
            r,
            Stroke::new(
                1.0,
                if hover > 0.1 {
                    p.stroke_strong
                } else {
                    p.stroke
                },
            ),
            StrokeKind::Inside,
        );
    }
    let color = if selected {
        p.text_bright
    } else if enabled {
        mix(p.muted, p.text_bright, hover)
    } else {
        alpha(p.muted, 80)
    };
    theme::text_center(ui.painter(), rect, label, p.font_heading(11.0), color);
    response
}

/// Draws a segmented control and returns the newly selected index when clicked.
pub fn segmented(
    ui: &mut Ui,
    p: &Palette,
    labels: &[&str],
    selected: usize,
    height: f32,
) -> Option<usize> {
    if labels.is_empty() {
        return None;
    }
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let r = CornerRadius::same(7);
    ui.painter().rect_filled(rect, r, p.input);
    ui.painter()
        .rect_stroke(rect, r, Stroke::new(1.0, p.stroke), StrokeKind::Inside);

    let segment_w = rect.width() / labels.len() as f32;
    let mut changed = None;
    for (i, label) in labels.iter().enumerate() {
        let seg = Rect::from_min_max(
            pos2(rect.left() + i as f32 * segment_w, rect.top()),
            pos2(rect.left() + (i + 1) as f32 * segment_w, rect.bottom()),
        );
        if response.clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                if seg.contains(pos) {
                    changed = Some(i);
                }
            }
        }
        if i == selected {
            let pill = seg.shrink2(vec2(2.0, 2.0));
            let pill_r = CornerRadius::same(5);
            ui.painter().rect_filled(
                pill,
                pill_r,
                if p.dark {
                    p.panel_strong
                } else {
                    Color32::WHITE
                },
            );
            ui.painter().rect_stroke(
                pill,
                pill_r,
                Stroke::new(1.0, alpha(p.accent, 110)),
                StrokeKind::Inside,
            );
            theme::text_center(
                ui.painter(),
                seg,
                label,
                p.font_heading(11.4),
                p.text_bright,
            );
        } else {
            theme::text_center(ui.painter(), seg, label, p.font_heading(11.4), p.muted);
        }
    }
    changed
}

pub struct SliderSpec<'a> {
    pub label: &'a str,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub accent: Color32,
}

/// Interactive slider supporting both click-to-jump and drag, calling
/// `Response::mark_changed()` whenever `*value` changes.
pub fn labeled_slider(
    ui: &mut Ui,
    p: &Palette,
    spec: SliderSpec<'_>,
    value: &mut f32,
    display: impl Fn(f32) -> String,
) -> Response {
    let height = 38.0;
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());

    let span = (spec.max - spec.min).max(1e-6);
    if !value.is_finite() {
        *value = spec.min;
    }

    let track = Rect::from_min_max(
        pos2(rect.left() + 6.0, rect.top() + 26.0),
        pos2(rect.right() - 6.0, rect.top() + 30.0),
    );

    if response.clicked() || response.dragged() {
        if let Some(pos) = response.interact_pointer_pos() {
            let frac = ((pos.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
            let mut next = spec.min + frac * span;
            if spec.step > 0.0 && !ui.input(|i| i.modifiers.shift) {
                next = (next / spec.step).round() * spec.step;
                next = next.clamp(spec.min, spec.max);
            }
            if (next - *value).abs() > 1e-6 {
                *value = next;
                response.mark_changed();
            }
        }
    }

    ui.painter().text(
        pos2(rect.left(), rect.top() + 1.0),
        Align2::LEFT_TOP,
        spec.label,
        p.font_body(11.6),
        p.muted,
    );
    ui.painter().text(
        pos2(rect.right(), rect.top() + 1.0),
        Align2::RIGHT_TOP,
        display(*value),
        p.font_mono(11.0),
        spec.accent,
    );

    let t = ((*value - spec.min) / span).clamp(0.0, 1.0);
    ui.painter().rect_filled(
        track,
        CornerRadius::same(2),
        alpha(p.text_bright, if p.dark { 22 } else { 30 }),
    );
    let fill = Rect::from_min_max(
        track.left_top(),
        pos2(track.left() + track.width() * t, track.bottom()),
    );
    ui.painter()
        .rect_filled(fill, CornerRadius::same(2), spec.accent);

    let knob = pos2(track.left() + track.width() * t, track.center().y);
    if response.hovered() || response.dragged() {
        ui.painter()
            .circle_filled(knob, 8.5, alpha(spec.accent, 42));
    }
    ui.painter().circle_filled(knob, 6.0, Color32::WHITE);
    ui.painter()
        .circle_stroke(knob, 6.0, Stroke::new(1.2, alpha(spec.accent, 210)));

    response
}

pub fn toggle(ui: &mut Ui, p: &Palette, label: &str, value: &mut bool) -> Response {
    let width = ui.available_width();
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered());
    ui.painter().text(
        pos2(rect.left() + 2.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        p.font_body(12.0),
        mix(p.muted, p.text, hover),
    );
    let track =
        Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(34.0, 18.0));
    let t = ui
        .ctx()
        .animate_bool_responsive(response.id.with("knob"), *value);
    ui.painter().rect_filled(
        track,
        CornerRadius::same(9),
        if *value || t > 0.01 {
            mix(alpha(p.accent, 75), p.accent, t)
        } else {
            alpha(p.text_bright, if p.dark { 26 } else { 36 })
        },
    );
    ui.painter().rect_stroke(
        track,
        CornerRadius::same(9),
        Stroke::new(
            1.0,
            if *value {
                alpha(p.accent, 180)
            } else {
                p.stroke
            },
        ),
        StrokeKind::Inside,
    );
    let x = track.left() + 9.0 + (track.width() - 18.0) * t;
    ui.painter().circle_filled(
        pos2(x, track.center().y),
        6.5,
        if *value { Color32::WHITE } else { p.muted },
    );
    response
}

pub fn section_label(ui: &mut Ui, p: &Palette, text: &str, trailing: Option<&str>) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
    ui.painter().text(
        pos2(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        text.to_uppercase(),
        p.font_heading(9.5),
        p.faint,
    );
    if let Some(trailing) = trailing {
        ui.painter().text(
            pos2(rect.right(), rect.center().y),
            Align2::RIGHT_CENTER,
            trailing,
            p.font_mono(9.5),
            p.faint,
        );
    }
    ui.add_space(-2.0);
}

pub fn divider(ui: &mut Ui, p: &Palette) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 11.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(rect.left(), rect.center().y),
            pos2(rect.right(), rect.center().y),
        ],
        Stroke::new(1.0, p.stroke),
    );
}

pub fn search_box(ui: &mut Ui, p: &Palette, id_salt: &str, text: &mut String, hint: &str) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    let id = ui.make_persistent_id(id_salt);
    let focused = ui.memory(|m| m.has_focus(id));
    let r = CornerRadius::same(6);
    ui.painter().rect_filled(rect, r, p.input);
    ui.painter().rect_stroke(
        rect,
        r,
        Stroke::new(1.0, if focused { p.accent } else { p.stroke }),
        StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        Icon::Search,
        Rect::from_center_size(pos2(rect.left() + 15.0, rect.center().y), vec2(13.0, 13.0)),
        p.faint,
        1.4,
    );
    let inner = Rect::from_min_max(
        pos2(rect.left() + 26.0, rect.top() + 1.0),
        pos2(rect.right() - 8.0, rect.bottom() - 1.0),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.add(
        TextEdit::singleline(text)
            .id(id)
            .frame(egui::Frame::NONE)
            .hint_text(egui::RichText::new(hint).color(p.faint).size(11.4))
            .text_color(p.text)
            .font(p.font_body(11.8)),
    );
}

/// Compact single-line text input matching the FCP pro-graphite style.
pub fn text_input(
    ui: &mut Ui,
    p: &Palette,
    id_salt: &str,
    text: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    let id = ui.make_persistent_id(id_salt);
    let focused = ui.memory(|m| m.has_focus(id));
    let r = CornerRadius::same(5);
    ui.painter().rect_filled(rect, r, p.input);
    ui.painter().rect_stroke(
        rect,
        r,
        Stroke::new(1.0, if focused { p.accent } else { p.stroke }),
        StrokeKind::Inside,
    );
    let inner = rect.shrink2(vec2(7.0, 2.0));
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.add(
        TextEdit::singleline(text)
            .id(id)
            .desired_width(inner.width())
            .frame(egui::Frame::NONE)
            .hint_text(egui::RichText::new(hint).color(p.faint).size(10.8))
            .text_color(p.text_bright)
            .font(p.font_mono(11.0)),
    )
}

pub fn select<T: PartialEq + Copy>(
    ui: &mut Ui,
    _p: &Palette,
    id: impl std::hash::Hash + std::fmt::Debug,
    value: &mut T,
    options: &[(T, &str)],
    width: f32,
) -> bool {
    let current = options
        .iter()
        .find(|(v, _)| v == value)
        .map(|(_, l)| *l)
        .unwrap_or("—");
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(egui::RichText::new(current).size(11.8))
        .show_ui(ui, |ui| {
            for (v, label) in options {
                if ui.selectable_label(*value == *v, *label).clicked() {
                    *value = *v;
                    changed = true;
                }
            }
        });
    changed
}

pub fn dot(painter: &egui::Painter, pos: egui::Pos2, radius: f32, color: Color32) {
    painter.circle_filled(pos, radius + 2.5, alpha(color, 34));
    painter.circle_filled(pos, radius, color);
}

pub fn stat_tile(ui: &mut Ui, p: &Palette, label: &str, value: &str, color: Color32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 48.0), Sense::hover());
    theme::paint_card(ui.painter(), rect, p, 7);
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.top() + 8.0),
        Align2::LEFT_TOP,
        label.to_uppercase(),
        p.font_heading(8.6),
        p.faint,
    );
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.bottom() - 8.0),
        Align2::LEFT_BOTTOM,
        value,
        p.font_heading(14.0),
        color,
    );
}

/// FCP-style recessed dark LCD timecode readout pill.
pub fn timecode_lcd(
    painter: &egui::Painter,
    center: egui::Pos2,
    text: &str,
    p: &Palette,
    active: bool,
    skimming: bool,
    size: Vec2,
) {
    let rect = Rect::from_center_size(center, size);
    painter.rect_filled(rect, CornerRadius::same(6), p.lcd_well);
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(
            1.0,
            if skimming && active {
                alpha(p.skimmer, 130)
            } else {
                p.stroke
            },
        ),
        StrokeKind::Inside,
    );
    theme::text_center(
        painter,
        rect,
        text,
        p.font_mono(13.5),
        if !active {
            p.faint
        } else if skimming {
            p.skimmer
        } else {
            p.text_bright
        },
    );
}

pub fn ellipsize(text: &str, font: FontId, painter: &egui::Painter, width: f32) -> String {
    if painter
        .layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE)
        .size()
        .x
        <= width
    {
        return text.to_owned();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let candidate = format!("{}…", chars.iter().collect::<String>());
        if painter
            .layout_no_wrap(candidate.clone(), font.clone(), Color32::WHITE)
            .size()
            .x
            <= width
        {
            return candidate;
        }
    }
    "…".to_owned()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Warning,
    Error,
    Info,
}

pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub created: Instant,
}

impl Toast {
    pub fn new(text: impl Into<String>, kind: ToastKind) -> Self {
        Self {
            text: text.into(),
            kind,
            created: Instant::now(),
        }
    }
}

pub fn toast(ui: &mut Ui, p: &Palette, toast: &Toast) {
    let age = toast.created.elapsed().as_secs_f32();
    let fade = if age > 4.0 {
        (1.0 - (age - 4.0) / 1.2).clamp(0.0, 1.0)
    } else {
        1.0
    };
    if fade <= 0.01 {
        return;
    }
    let color = match toast.kind {
        ToastKind::Success => p.success,
        ToastKind::Warning => p.warning,
        ToastKind::Error => p.danger,
        ToastKind::Info => p.accent,
    };
    let galley = ui
        .painter()
        .layout(toast.text.clone(), p.font_body(12.0), p.text_bright, 340.0);
    let size = vec2(galley.size().x + 54.0, galley.size().y + 22.0);
    let screen = ui.max_rect();
    let rect = Rect::from_min_size(
        pos2(
            screen.right() - size.x - 16.0,
            screen.bottom() - size.y - 38.0,
        ),
        size,
    );
    let painter = ui.painter();
    painter.rect_filled(
        rect.translate(vec2(0.0, 4.0)),
        CornerRadius::same(8),
        p.shadow,
    );
    painter.rect_filled(rect, CornerRadius::same(8), p.panel_strong);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, alpha(color, 130)),
        StrokeKind::Inside,
    );
    painter.circle_filled(
        pos2(rect.left() + 20.0, rect.center().y),
        6.5,
        alpha(color, 48),
    );
    painter.circle_filled(pos2(rect.left() + 20.0, rect.center().y), 3.2, color);
    painter.galley(
        pos2(rect.left() + 34.0, rect.center().y - galley.size().y / 2.0),
        galley,
        p.text_bright,
    );
}

pub fn icon_in_circle(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    icon: Icon,
    accent: Color32,
) {
    painter.circle_filled(center, radius + 4.0, alpha(accent, 22));
    painter.circle_filled(center, radius, alpha(accent, 42));
    painter.circle_stroke(center, radius, Stroke::new(1.0, alpha(accent, 110)));
    icons::paint(
        painter,
        icon,
        Rect::from_center_size(center, Vec2::splat(radius * 1.0)),
        accent,
        1.6,
    );
}
