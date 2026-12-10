//! Crisp hand-drawn vector icons for the pro NLE toolbar, transport, and timeline.

use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Start,
    End,
    PrevCut,
    NextCut,
    Plus,
    Search,
    Folder,
    Sun,
    Moon,
    Export,
    Sparkle,
    Close,
    Fit,
    ZoomIn,
    ZoomOut,
    Film,
    Wave,
    Scissors,
    Trash,
    Reveal,
    Eye,
    Speaker,
    Muted,
    Import,
    Layers,
    IndexList,
    Magnet,
    Queue,
    Help,
    SidebarLeft,
    SidebarRight,
}

fn draw_lines(painter: &Painter, points: &[Pos2], stroke: Stroke) {
    painter.add(Shape::line(points.to_vec(), stroke));
}

fn closed(painter: &Painter, points: Vec<Pos2>, fill: Color32, stroke: Stroke) {
    painter.add(Shape::convex_polygon(points, fill, stroke));
}

pub fn paint(painter: &Painter, icon: Icon, rect: Rect, color: Color32, stroke_width: f32) {
    let rect = rect.shrink(rect.width().min(rect.height()) * 0.14);
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let stroke = Stroke::new(stroke_width, color);
    let r = s * 0.5;

    match icon {
        Icon::Play => {
            closed(
                painter,
                vec![
                    pos2(c.x - s * 0.22, c.y - s * 0.30),
                    pos2(c.x + s * 0.32, c.y),
                    pos2(c.x - s * 0.22, c.y + s * 0.30),
                ],
                color,
                Stroke::NONE,
            );
        }
        Icon::Pause => {
            let w = s * 0.14;
            let h = s * 0.48;
            painter.rect_filled(
                Rect::from_center_size(pos2(c.x - s * 0.14, c.y), vec2(w, h)),
                (w / 2.0) as u8,
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(pos2(c.x + s * 0.14, c.y), vec2(w, h)),
                (w / 2.0) as u8,
                color,
            );
        }
        Icon::Start | Icon::End => {
            let dir = if matches!(icon, Icon::Start) {
                -1.0
            } else {
                1.0
            };
            let bar_x = c.x - dir * s * 0.29;
            painter.line_segment(
                [pos2(bar_x, c.y - s * 0.30), pos2(bar_x, c.y + s * 0.30)],
                stroke,
            );
            closed(
                painter,
                vec![
                    pos2(c.x + dir * s * 0.26, c.y - s * 0.28),
                    pos2(c.x + dir * s * 0.26, c.y + s * 0.28),
                    pos2(c.x - dir * s * 0.12, c.y),
                ],
                color,
                Stroke::NONE,
            );
        }
        Icon::PrevCut | Icon::NextCut => {
            let dir = if matches!(icon, Icon::PrevCut) {
                -1.0
            } else {
                1.0
            };
            painter.line_segment(
                [
                    pos2(c.x - dir * s * 0.24, c.y - s * 0.28),
                    pos2(c.x - dir * s * 0.24, c.y + s * 0.28),
                ],
                stroke,
            );
            draw_lines(
                painter,
                &[
                    pos2(c.x + dir * s * 0.24, c.y - s * 0.24),
                    pos2(c.x - dir * s * 0.04, c.y),
                    pos2(c.x + dir * s * 0.24, c.y + s * 0.24),
                ],
                stroke,
            );
        }
        Icon::Plus => {
            painter.line_segment(
                [pos2(c.x - r * 0.55, c.y), pos2(c.x + r * 0.55, c.y)],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x, c.y - r * 0.55), pos2(c.x, c.y + r * 0.55)],
                stroke,
            );
        }
        Icon::Search => {
            painter.circle_stroke(pos2(c.x - s * 0.10, c.y - s * 0.10), s * 0.24, stroke);
            painter.line_segment(
                [
                    pos2(c.x + s * 0.08, c.y + s * 0.08),
                    pos2(c.x + s * 0.32, c.y + s * 0.32),
                ],
                stroke,
            );
        }
        Icon::Folder | Icon::Reveal => {
            let left = c.x - r * 0.75;
            let right = c.x + r * 0.75;
            let top = c.y - r * 0.42;
            let bottom = c.y + r * 0.53;
            let points = vec![
                pos2(left, top + s * 0.12),
                pos2(left + s * 0.12, top),
                pos2(c.x - s * 0.02, top),
                pos2(c.x + s * 0.06, top + s * 0.14),
                pos2(right, top + s * 0.14),
                pos2(right, bottom),
                pos2(left, bottom),
            ];
            draw_lines(painter, &points, stroke);
            if matches!(icon, Icon::Reveal) {
                painter.line_segment(
                    [pos2(c.x, c.y + s * 0.06), pos2(c.x, c.y - s * 0.22)],
                    stroke,
                );
                painter.line_segment(
                    [
                        pos2(c.x - s * 0.10, c.y - s * 0.12),
                        pos2(c.x, c.y - s * 0.23),
                    ],
                    stroke,
                );
                painter.line_segment(
                    [
                        pos2(c.x + s * 0.10, c.y - s * 0.12),
                        pos2(c.x, c.y - s * 0.23),
                    ],
                    stroke,
                );
            }
        }
        Icon::Sun => {
            painter.circle_stroke(c, s * 0.19, stroke);
            for i in 0..8 {
                let angle = i as f32 * std::f32::consts::TAU / 8.0;
                let (sin, cos) = angle.sin_cos();
                painter.line_segment(
                    [
                        pos2(c.x + cos * s * 0.31, c.y + sin * s * 0.31),
                        pos2(c.x + cos * s * 0.43, c.y + sin * s * 0.43),
                    ],
                    stroke,
                );
            }
        }
        Icon::Moon => {
            let mut outer = Vec::new();
            let mut inner = Vec::new();
            for i in 0..=18 {
                let a = 0.75 + i as f32 * (std::f32::consts::TAU - 1.5) / 18.0;
                outer.push(pos2(c.x + a.cos() * s * 0.37, c.y + a.sin() * s * 0.37));
            }
            for i in 0..=14 {
                let a = 0.35 + i as f32 * (std::f32::consts::TAU - 0.7) / 14.0;
                inner.push(pos2(
                    c.x + s * 0.14 + a.cos() * s * 0.30,
                    c.y + a.sin() * s * 0.30,
                ));
            }
            inner.reverse();
            outer.extend(inner);
            closed(painter, outer, color, Stroke::NONE);
        }
        Icon::Export => {
            let box_rect =
                Rect::from_center_size(c, vec2(s * 0.54, s * 0.50)).translate(vec2(0.0, s * 0.08));
            painter.rect_stroke(box_rect, 2, stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [pos2(c.x, c.y + s * 0.10), pos2(c.x, c.y - s * 0.34)],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x - s * 0.15, c.y - s * 0.20),
                    pos2(c.x, c.y - s * 0.35),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x + s * 0.15, c.y - s * 0.20),
                    pos2(c.x, c.y - s * 0.35),
                ],
                stroke,
            );
        }
        Icon::Sparkle => {
            let points = vec![
                pos2(c.x, c.y - s * 0.38),
                pos2(c.x + s * 0.10, c.y - s * 0.10),
                pos2(c.x + s * 0.38, c.y),
                pos2(c.x + s * 0.10, c.y + s * 0.10),
                pos2(c.x, c.y + s * 0.38),
                pos2(c.x - s * 0.10, c.y + s * 0.10),
                pos2(c.x - s * 0.38, c.y),
                pos2(c.x - s * 0.10, c.y - s * 0.10),
            ];
            closed(painter, points, color, Stroke::NONE);
        }
        Icon::Close => {
            painter.line_segment(
                [
                    pos2(c.x - s * 0.22, c.y - s * 0.22),
                    pos2(c.x + s * 0.22, c.y + s * 0.22),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x + s * 0.22, c.y - s * 0.22),
                    pos2(c.x - s * 0.22, c.y + s * 0.22),
                ],
                stroke,
            );
        }
        Icon::Fit => {
            let h = s * 0.18;
            let v = s * 0.36;
            for (corner, dx, dy) in [
                (pos2(c.x - r * 0.70, c.y - r * 0.70), 1.0, 1.0),
                (pos2(c.x + r * 0.70, c.y - r * 0.70), -1.0, 1.0),
                (pos2(c.x - r * 0.70, c.y + r * 0.70), 1.0, -1.0),
                (pos2(c.x + r * 0.70, c.y + r * 0.70), -1.0, -1.0),
            ] {
                painter.line_segment([corner, pos2(corner.x + dx * h, corner.y)], stroke);
                painter.line_segment([corner, pos2(corner.x, corner.y + dy * v)], stroke);
            }
        }
        Icon::ZoomIn | Icon::ZoomOut => {
            painter.circle_stroke(pos2(c.x - s * 0.10, c.y - s * 0.10), s * 0.24, stroke);
            painter.line_segment(
                [
                    pos2(c.x + s * 0.08, c.y + s * 0.08),
                    pos2(c.x + s * 0.32, c.y + s * 0.32),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x - s * 0.20, c.y - s * 0.10),
                    pos2(c.x, c.y - s * 0.10),
                ],
                stroke,
            );
            if matches!(icon, Icon::ZoomIn) {
                painter.line_segment(
                    [
                        pos2(c.x - s * 0.10, c.y - s * 0.20),
                        pos2(c.x - s * 0.10, c.y),
                    ],
                    stroke,
                );
            }
        }
        Icon::Film => {
            let rect = Rect::from_center_size(c, vec2(s * 0.68, s * 0.50));
            painter.rect_stroke(rect, 2, stroke, egui::StrokeKind::Inside);
            for i in 0..3 {
                let x = rect.left() + rect.width() * (i as f32 + 0.5) / 3.0;
                painter.line_segment(
                    [pos2(x, rect.top()), pos2(x, rect.bottom())],
                    Stroke::new(stroke_width * 0.7, color),
                );
            }
        }
        Icon::Wave => {
            let heights = [0.22, 0.38, 0.58, 0.30, 0.66, 0.44, 0.24];
            for (i, h) in heights.iter().enumerate() {
                let x = c.x - s * 0.32 + i as f32 * s * 0.106;
                painter.line_segment(
                    [pos2(x, c.y - s * h * 0.5), pos2(x, c.y + s * h * 0.5)],
                    Stroke::new(stroke_width * 1.15, color),
                );
            }
        }
        Icon::Scissors => {
            painter.circle_stroke(pos2(c.x - s * 0.20, c.y + s * 0.20), s * 0.12, stroke);
            painter.circle_stroke(pos2(c.x + s * 0.20, c.y + s * 0.20), s * 0.12, stroke);
            painter.line_segment(
                [
                    pos2(c.x - s * 0.12, c.y + s * 0.12),
                    pos2(c.x + s * 0.24, c.y - s * 0.30),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x + s * 0.12, c.y + s * 0.12),
                    pos2(c.x - s * 0.24, c.y - s * 0.30),
                ],
                stroke,
            );
        }
        Icon::Trash => {
            let top = c.y - s * 0.24;
            let bottom = c.y + s * 0.34;
            painter.line_segment(
                [pos2(c.x - s * 0.32, top), pos2(c.x + s * 0.32, top)],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x - s * 0.10, top - s * 0.10),
                    pos2(c.x + s * 0.10, top - s * 0.10),
                ],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x - s * 0.25, top), pos2(c.x - s * 0.20, bottom)],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x + s * 0.25, top), pos2(c.x + s * 0.20, bottom)],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x - s * 0.20, bottom), pos2(c.x + s * 0.20, bottom)],
                stroke,
            );
        }
        Icon::Eye => {
            let points = vec![
                pos2(c.x - r * 0.80, c.y),
                pos2(c.x - r * 0.35, c.y - r * 0.34),
                pos2(c.x, c.y - r * 0.40),
                pos2(c.x + r * 0.35, c.y - r * 0.34),
                pos2(c.x + r * 0.80, c.y),
                pos2(c.x + r * 0.35, c.y + r * 0.34),
                pos2(c.x, c.y + r * 0.40),
                pos2(c.x - r * 0.35, c.y + r * 0.34),
            ];
            draw_lines(painter, &points, stroke);
            painter.circle_filled(c, s * 0.11, color);
        }
        Icon::Speaker => {
            closed(
                painter,
                vec![
                    pos2(c.x - s * 0.34, c.y - s * 0.12),
                    pos2(c.x - s * 0.18, c.y - s * 0.12),
                    pos2(c.x - s * 0.02, c.y - s * 0.28),
                    pos2(c.x - s * 0.02, c.y + s * 0.28),
                    pos2(c.x - s * 0.18, c.y + s * 0.12),
                    pos2(c.x - s * 0.34, c.y + s * 0.12),
                ],
                color,
                Stroke::NONE,
            );
            for i in 0..2 {
                let rr = s * (0.16 + i as f32 * 0.13);
                painter.add(Shape::circle_stroke(
                    c,
                    rr,
                    Stroke::new(stroke_width * 0.8, color),
                ));
            }
        }
        Icon::Import => {
            painter.line_segment(
                [pos2(c.x, c.y - s * 0.34), pos2(c.x, c.y + s * 0.12)],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x - s * 0.16, c.y - s * 0.02),
                    pos2(c.x, c.y + s * 0.14),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x + s * 0.16, c.y - s * 0.02),
                    pos2(c.x, c.y + s * 0.14),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x - s * 0.30, c.y + s * 0.30),
                    pos2(c.x + s * 0.30, c.y + s * 0.30),
                ],
                stroke,
            );
        }
        Icon::Layers => {
            for i in 0..3 {
                let y = c.y - s * 0.18 + i as f32 * s * 0.18;
                painter.add(Shape::line(
                    vec![
                        pos2(c.x - s * 0.32, y),
                        pos2(c.x, y - s * 0.16),
                        pos2(c.x + s * 0.32, y),
                    ],
                    stroke,
                ));
            }
        }
        Icon::IndexList => {
            for row in [-0.24_f32, 0.0, 0.24] {
                let y = c.y + s * row;
                painter.circle_filled(pos2(c.x - s * 0.26, y), s * 0.065, color);
                painter.line_segment([pos2(c.x - s * 0.10, y), pos2(c.x + s * 0.30, y)], stroke);
            }
        }
        Icon::Magnet => {
            // Simple U-shaped snapping magnet
            let w = s * 0.26;
            let top = c.y - s * 0.28;
            let bot = c.y + s * 0.16;
            draw_lines(
                painter,
                &[
                    pos2(c.x - w, top),
                    pos2(c.x - w, bot),
                    pos2(c.x, c.y + s * 0.30),
                    pos2(c.x + w, bot),
                    pos2(c.x + w, top),
                ],
                stroke,
            );
        }
        Icon::Muted => {
            // Speaker cone with diagonal mute slash.
            closed(
                painter,
                vec![
                    pos2(c.x - s * 0.30, c.y - s * 0.11),
                    pos2(c.x - s * 0.14, c.y - s * 0.11),
                    pos2(c.x + s * 0.06, c.y - s * 0.27),
                    pos2(c.x + s * 0.06, c.y + s * 0.27),
                    pos2(c.x - s * 0.14, c.y + s * 0.11),
                    pos2(c.x - s * 0.30, c.y + s * 0.11),
                ],
                color,
                Stroke::NONE,
            );
            painter.line_segment(
                [
                    pos2(c.x + s * 0.14, c.y - s * 0.16),
                    pos2(c.x + s * 0.34, c.y + s * 0.16),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x + s * 0.34, c.y - s * 0.16),
                    pos2(c.x + s * 0.14, c.y + s * 0.16),
                ],
                stroke,
            );
        }
        Icon::Queue => {
            for row in [-0.22_f32, 0.0, 0.22] {
                let y = c.y + s * row;
                painter.line_segment([pos2(c.x - s * 0.28, y), pos2(c.x + s * 0.14, y)], stroke);
                painter.circle_filled(pos2(c.x + s * 0.27, y), s * 0.055, color);
            }
        }
        Icon::Help => {
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(s * 0.78),
                color,
            );
        }
        Icon::SidebarLeft | Icon::SidebarRight => {
            let box_rect = Rect::from_center_size(c, vec2(s * 0.72, s * 0.56));
            painter.rect_stroke(box_rect, 2, stroke, egui::StrokeKind::Inside);
            let split_x = if matches!(icon, Icon::SidebarLeft) {
                box_rect.left() + box_rect.width() * 0.34
            } else {
                box_rect.right() - box_rect.width() * 0.34
            };
            painter.line_segment(
                [
                    pos2(split_x, box_rect.top()),
                    pos2(split_x, box_rect.bottom()),
                ],
                stroke,
            );
        }
    }
}
