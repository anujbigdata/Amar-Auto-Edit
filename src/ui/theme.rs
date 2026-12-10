//! Visual language inspired by Apple Final Cut Pro: calibrated neutral
//! pro-graphite surfaces, crisp 1px structural hairlines, Cobalt Blue active
//! accents, Gold playhead, and Role-coded clip colors (Slate Blue video,
//! Teal-Cyan audio, Emerald music, Purple markers).

use std::sync::Arc;

use egui::{
    pos2, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter,
    Rect, Stroke, StrokeKind, TextStyle, Visuals,
};

use crate::model::queue::ThemeMode;

/// Calibrated Final Cut Pro–inspired palette tokens.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub canvas: Color32,
    pub toolbar: Color32,
    pub panel: Color32,
    pub panel_strong: Color32,
    pub card: Color32,
    pub card_hover: Color32,
    pub card_active: Color32,
    pub stage: Color32,
    pub track_well: Color32,
    pub lcd_well: Color32,
    pub stroke: Color32,
    pub stroke_strong: Color32,
    pub text: Color32,
    pub text_bright: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_deep: Color32,
    pub playhead: Color32,
    pub skimmer: Color32,
    pub cyan: Color32,
    pub purple: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub wave: Color32,
    pub track: Color32,
    pub shadow: Color32,
    pub input: Color32,
    pub video_clip: Color32,
    pub video_clip_cap: Color32,
    pub audio_clip: Color32,
    pub music_clip: Color32,
}

impl Palette {
    pub fn get(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    /// Final Cut Pro calibrated Pro-Dark studio palette.
    fn dark() -> Self {
        Self {
            dark: true,
            canvas: Color32::from_rgb(18, 18, 20), // #121214 app well
            toolbar: Color32::from_rgb(40, 40, 43), // #28282B FCP top/timeline toolbar
            panel: Color32::from_rgb(30, 30, 32),  // #1E1E20 FCP sidebar / inspector
            panel_strong: Color32::from_rgb(38, 38, 42), // #26262A menus / active pills
            card: Color32::from_rgb(42, 42, 46),   // #2A2A2E browser & index rows
            card_hover: Color32::from_rgb(52, 52, 57), // #343439 hover row
            card_active: Color32::from_rgba_unmultiplied(47, 124, 246, 48),
            stage: Color32::from_rgb(10, 10, 12), // #0A0A0C viewer stage
            track_well: Color32::from_rgb(20, 20, 22), // #141416 magnetic timeline well
            lcd_well: Color32::from_rgb(15, 15, 17), // #0F0F11 FCP timecode LCD
            stroke: Color32::from_rgb(50, 50, 55), // #323237 hairline divider
            stroke_strong: Color32::from_rgb(68, 68, 75), // #44444B crisp outer border
            text: Color32::from_rgb(214, 214, 221), // #D6D6DD primary copy
            text_bright: Color32::from_rgb(242, 242, 247),
            muted: Color32::from_rgb(152, 152, 162),
            faint: Color32::from_rgb(104, 104, 114),
            accent: Color32::from_rgb(47, 124, 246), // #2F7CF6 FCP Cobalt Blue
            accent_soft: Color32::from_rgba_unmultiplied(47, 124, 246, 44),
            accent_deep: Color32::from_rgb(28, 95, 204), // #1C5FCC pressed/gradient bottom
            playhead: Color32::from_rgb(239, 194, 66),   // #EFC242 FCP Gold Playhead
            skimmer: Color32::from_rgb(200, 200, 208),   // #C8C8D0 FCP Skimmer
            cyan: Color32::from_rgb(76, 186, 214),       // #4CBAD6 Effects / Audio teal
            purple: Color32::from_rgb(126, 92, 194),     // #7E5CC2 FCP Connected Title purple
            success: Color32::from_rgb(54, 199, 123),    // #36C77B Music / Kept green
            warning: Color32::from_rgb(235, 168, 56),    // #EBA838 Amber warning
            danger: Color32::from_rgb(232, 84, 97),      // #E85461 Error red
            wave: Color32::from_rgb(124, 186, 242),      // #7CBAF2 FCP dialogue waveform
            track: Color32::from_rgb(25, 25, 28),        // #19191C storyline lane
            shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 96),
            input: Color32::from_rgb(20, 20, 23), // #141417 search & inputs
            video_clip: Color32::from_rgb(56, 98, 156), // #38629C FCP slate-blue clip
            video_clip_cap: Color32::from_rgb(78, 130, 196),
            audio_clip: Color32::from_rgb(35, 112, 126), // #23707E FCP teal audio lane
            music_clip: Color32::from_rgb(39, 116, 68),  // #277444 FCP emerald music lane
        }
    }

    /// Clean macOS / Pro-Studio Light counterpart preserving FCP role hues.
    fn light() -> Self {
        Self {
            dark: false,
            canvas: Color32::from_rgb(225, 226, 231),
            toolbar: Color32::from_rgb(238, 239, 243),
            panel: Color32::from_rgb(245, 245, 248),
            panel_strong: Color32::from_rgb(255, 255, 255),
            card: Color32::from_rgb(255, 255, 255),
            card_hover: Color32::from_rgb(248, 249, 252),
            card_active: Color32::from_rgb(230, 240, 255),
            stage: Color32::from_rgb(14, 14, 17),
            track_well: Color32::from_rgb(232, 233, 238),
            lcd_well: Color32::from_rgb(233, 235, 240),
            stroke: Color32::from_rgb(206, 208, 216),
            stroke_strong: Color32::from_rgb(180, 184, 195),
            text: Color32::from_rgb(34, 36, 44),
            text_bright: Color32::from_rgb(14, 16, 22),
            muted: Color32::from_rgb(94, 98, 110),
            faint: Color32::from_rgb(130, 134, 146),
            accent: Color32::from_rgb(28, 108, 232),
            accent_soft: Color32::from_rgba_unmultiplied(28, 108, 232, 36),
            accent_deep: Color32::from_rgb(18, 82, 194),
            playhead: Color32::from_rgb(214, 152, 18),
            skimmer: Color32::from_rgb(76, 80, 92),
            cyan: Color32::from_rgb(15, 138, 166),
            purple: Color32::from_rgb(104, 72, 178),
            success: Color32::from_rgb(20, 148, 88),
            warning: Color32::from_rgb(186, 118, 12),
            danger: Color32::from_rgb(206, 46, 62),
            wave: Color32::from_rgb(212, 238, 255),
            track: Color32::from_rgb(224, 226, 232),
            shadow: Color32::from_rgba_unmultiplied(20, 24, 38, 36),
            input: Color32::from_rgb(234, 236, 241),
            video_clip: Color32::from_rgb(58, 106, 172),
            video_clip_cap: Color32::from_rgb(78, 130, 198),
            audio_clip: Color32::from_rgb(30, 124, 140),
            music_clip: Color32::from_rgb(36, 128, 72),
        }
    }

    pub fn font_heading(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Name("heading".into()))
    }

    pub fn font_body(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Proportional)
    }

    pub fn font_mono(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Monospace)
    }

    pub fn color_for_removed(&self) -> Color32 {
        if self.dark {
            Color32::from_rgba_unmultiplied(10, 10, 12, 196)
        } else {
            Color32::from_rgba_unmultiplied(96, 100, 116, 46)
        }
    }
}

pub fn alpha(color: Color32, a: u8) -> Color32 {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(lerp(ar, br), lerp(ag, bg), lerp(ab, bb), lerp(aa, ba))
}

pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();

    let add = |fonts: &mut FontDefinitions, key: &str, path: &str| -> bool {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
            true
        } else {
            false
        }
    };

    // No fonts are bundled in the executable. Windows always ships Segoe UI,
    // with Arial/Tahoma as defensive fallbacks for stripped-down images.
    let regular = add(&mut fonts, "segoe", r"C:\Windows\Fonts\segoeui.ttf")
        || add(&mut fonts, "segoe", r"C:\Windows\Fonts\SegUIVar.ttf")
        || add(&mut fonts, "segoe", r"C:\Windows\Fonts\arial.ttf")
        || add(&mut fonts, "segoe", r"C:\Windows\Fonts\tahoma.ttf");
    let semibold = add(
        &mut fonts,
        "segoe_semibold",
        r"C:\Windows\Fonts\seguisb.ttf",
    ) || add(
        &mut fonts,
        "segoe_semibold",
        r"C:\Windows\Fonts\segoeuib.ttf",
    );
    let mono = add(&mut fonts, "consolas", r"C:\Windows\Fonts\consola.ttf")
        || add(&mut fonts, "consolas", r"C:\Windows\Fonts\cour.ttf");

    let proportional = if regular {
        vec!["segoe".to_owned()]
    } else if mono {
        vec!["consolas".to_owned()]
    } else {
        Vec::new()
    };
    let monospace = if mono {
        vec!["consolas".to_owned()]
    } else {
        proportional.clone()
    };
    fonts
        .families
        .insert(FontFamily::Proportional, proportional.clone());
    fonts.families.insert(FontFamily::Monospace, monospace);

    let mut heading = Vec::new();
    if semibold {
        heading.push("segoe_semibold".to_owned());
    }
    heading.extend(proportional);
    // Always register `heading` even on systems without Windows fonts so
    // `FontFamily::Name("heading")` never panics.
    fonts
        .families
        .insert(FontFamily::Name("heading".into()), heading);

    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &Context, mode: ThemeMode) {
    let p = Palette::get(mode);
    let mut visuals = if mode == ThemeMode::Dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.dark_mode = mode == ThemeMode::Dark;
    visuals.override_text_color = Some(p.text);
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = p.panel_strong;
    visuals.window_stroke = Stroke::new(1.0, p.stroke_strong);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.extreme_bg_color = p.input;
    visuals.faint_bg_color = p.card;
    visuals.selection.bg_fill = alpha(p.accent, 84);
    visuals.selection.stroke = Stroke::new(1.0, p.accent);
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.warning;
    visuals.error_fg_color = p.danger;
    visuals.slider_trailing_fill = true;

    visuals.widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.noninteractive.weak_bg_fill = p.card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.stroke);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = p.card;
    visuals.widgets.inactive.weak_bg_fill = p.card;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.stroke);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = p.card_hover;
    visuals.widgets.hovered.weak_bg_fill = p.card_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.stroke_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.1, p.text_bright);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.weak_bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.1, p.text_bright);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    visuals.widgets.open.bg_fill = p.card_hover;
    visuals.widgets.open.weak_bg_fill = p.card_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, p.stroke_strong);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text_bright);
    visuals.widgets.open.corner_radius = CornerRadius::same(6);

    ctx.set_theme(match mode {
        ThemeMode::Dark => egui::ThemePreference::Dark,
        ThemeMode::Light => egui::ThemePreference::Light,
    });
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.animation_time = 0.12;
        style.spacing.item_spacing = egui::vec2(7.0, 7.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 28.0;
        style.spacing.slider_width = 156.0;
        style.spacing.window_margin = egui::Margin::same(10);
        style.spacing.scroll.bar_width = 6.0;
        style.spacing.scroll.floating = true;

        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(18.0, FontFamily::Name("heading".into())),
        );
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(12.5, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(11.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(11.5, FontFamily::Monospace),
        );
    });
}

/// Calibrated flat pro-studio background (zero neon color casts so editors judge
/// video & timeline colors accurately).
pub fn paint_background(painter: &Painter, rect: Rect, p: &Palette) {
    painter.rect_filled(rect, CornerRadius::ZERO, p.canvas);
}

/// Matte pro-app docked panel with crisp 1px edge and subtle top bevel.
pub fn paint_panel(painter: &Painter, rect: Rect, p: &Palette, radius: u8, fill: Option<Color32>) {
    let r = CornerRadius::same(radius);
    painter.rect_filled(rect, r, fill.unwrap_or(p.panel));
    painter.rect_stroke(rect, r, Stroke::new(1.0, p.stroke), StrokeKind::Inside);
    if p.dark && rect.width() > 32.0 {
        painter.line_segment(
            [
                pos2(rect.left() + radius as f32 + 2.0, rect.top() + 1.0),
                pos2(rect.right() - radius as f32 - 2.0, rect.top() + 1.0),
            ],
            Stroke::new(1.0, alpha(Color32::WHITE, 14)),
        );
    }
}

pub fn paint_card(painter: &Painter, rect: Rect, p: &Palette, radius: u8) {
    let r = CornerRadius::same(radius);
    painter.rect_filled(rect, r, p.card);
    painter.rect_stroke(rect, r, Stroke::new(1.0, p.stroke), StrokeKind::Inside);
}

pub fn paint_vertical_gradient(
    painter: &Painter,
    rect: Rect,
    radius: u8,
    top: Color32,
    bottom: Color32,
) {
    let steps = 16usize;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let y0 = rect.top() + rect.height() * i as f32 / steps as f32;
        let y1 = rect.top() + rect.height() * (i + 1) as f32 / steps as f32;
        let strip = Rect::from_min_max(pos2(rect.left(), y0), pos2(rect.right(), y1 + 0.5));
        painter.rect_filled(
            strip,
            if i == 0 || i == steps - 1 {
                CornerRadius::same(radius)
            } else {
                CornerRadius::ZERO
            },
            mix(top, bottom, t),
        );
    }
}

pub fn paint_horizontal_gradient(
    painter: &Painter,
    rect: Rect,
    radius: u8,
    left: Color32,
    right: Color32,
) {
    let steps = 24usize;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let x0 = rect.left() + rect.width() * i as f32 / steps as f32;
        let x1 = rect.left() + rect.width() * (i + 1) as f32 / steps as f32;
        let strip = Rect::from_min_max(pos2(x0, rect.top()), pos2(x1 + 0.5, rect.bottom()));
        painter.rect_filled(
            strip,
            if i == 0 || i == steps - 1 {
                CornerRadius::same(radius)
            } else {
                CornerRadius::ZERO
            },
            mix(left, right, t),
        );
    }
}

pub fn paint_progress(painter: &Painter, rect: Rect, p: &Palette, fraction: f32, shimmer: f32) {
    let radius = (rect.height() / 2.0) as u8;
    painter.rect_filled(
        rect,
        radius,
        alpha(p.text_bright, if p.dark { 22 } else { 28 }),
    );
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction > 0.0 {
        let fill = Rect::from_min_max(
            rect.left_top(),
            pos2(rect.left() + rect.width() * fraction, rect.bottom()),
        );
        paint_horizontal_gradient(painter, fill, radius, p.accent, p.cyan);
        if shimmer > 0.0 {
            let x = rect.left() + rect.width() * shimmer.fract();
            if x <= fill.right() {
                painter.line_segment(
                    [pos2(x, rect.top() + 1.0), pos2(x, rect.bottom() - 1.0)],
                    Stroke::new(1.5, alpha(Color32::WHITE, 120)),
                );
            }
        }
    }
}

pub fn text_center(painter: &Painter, rect: Rect, text: &str, font: FontId, color: Color32) {
    let galley = painter.layout_no_wrap(text.to_owned(), font, color);
    let pos = rect.center() - galley.size() / 2.0;
    painter.galley(pos, galley, color);
}
