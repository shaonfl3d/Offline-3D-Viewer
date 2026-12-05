//! Look of the app UI (dark and light), icon font and the colour palette used by custom widgets.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Rounding, Stroke, TextStyle};

pub use egui_phosphor::regular as icon;

pub const ACCENT: Color32 = Color32::from_rgb(92, 124, 250);
pub const OK: Color32 = Color32::from_rgb(64, 192, 140);
pub const ERR: Color32 = Color32::from_rgb(240, 98, 98);

/// Colours for custom-drawn parts of the UI.
#[derive(Clone, Copy)]
pub struct Pal {
    pub panel: Color32,
    pub card: Color32,
    pub card_hi: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub view_top: Color32,
    pub view_bottom: Color32,
    pub accent_soft: Color32,
}

pub fn pal(dark: bool) -> Pal {
    if dark {
        Pal {
            panel: Color32::from_rgb(19, 21, 27),
            card: Color32::from_rgb(28, 31, 39),
            card_hi: Color32::from_rgb(38, 42, 53),
            line: Color32::from_rgb(40, 44, 55),
            text: Color32::from_rgb(230, 233, 241),
            muted: Color32::from_rgb(140, 147, 166),
            faint: Color32::from_rgb(96, 102, 120),
            view_top: Color32::from_rgb(44, 49, 62),
            view_bottom: Color32::from_rgb(20, 22, 28),
            accent_soft: Color32::from_rgba_unmultiplied(92, 124, 250, 46),
        }
    } else {
        Pal {
            panel: Color32::from_rgb(246, 247, 250),
            card: Color32::WHITE,
            card_hi: Color32::from_rgb(236, 239, 246),
            line: Color32::from_rgb(222, 226, 235),
            text: Color32::from_rgb(24, 27, 36),
            muted: Color32::from_rgb(102, 110, 128),
            faint: Color32::from_rgb(150, 156, 172),
            view_top: Color32::from_rgb(250, 251, 253),
            view_bottom: Color32::from_rgb(214, 220, 232),
            accent_soft: Color32::from_rgba_unmultiplied(92, 124, 250, 36),
        }
    }
}

/// Segoe UI on Windows (falls back to egui's font elsewhere) plus the Phosphor icon font.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert("segoe".to_owned(), FontData::from_owned(bytes));
        if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
            list.insert(0, "segoe".to_owned());
        }
    }
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context, dark: bool) {
    let p = pal(dark);
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let r = Rounding::same(8.0);
    v.panel_fill = p.panel;
    v.window_fill = p.card;
    v.extreme_bg_color = if dark { Color32::from_rgb(14, 15, 20) } else { Color32::WHITE };
    v.faint_bg_color = p.card;
    v.window_rounding = Rounding::same(14.0);
    v.menu_rounding = Rounding::same(10.0);
    v.window_stroke = Stroke::new(1.0_f32, p.line);
    v.window_shadow = egui::epaint::Shadow { offset: egui::vec2(0.0, 10.0), blur: 30.0, spread: 0.0, color: Color32::from_black_alpha(if dark { 140 } else { 50 }) };
    v.popup_shadow = egui::epaint::Shadow { offset: egui::vec2(0.0, 6.0), blur: 18.0, spread: 0.0, color: Color32::from_black_alpha(if dark { 120 } else { 40 }) };

    v.widgets.noninteractive.bg_fill = p.panel;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.line);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    v.widgets.noninteractive.rounding = r;

    v.widgets.inactive.bg_fill = p.card_hi;
    v.widgets.inactive.weak_bg_fill = p.card_hi;
    // A thin outline keeps empty checkboxes and quiet buttons visible in both themes.
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.line);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text);
    v.widgets.inactive.rounding = r;

    let hover = if dark { Color32::from_rgb(50, 56, 72) } else { Color32::from_rgb(226, 231, 242) };
    v.widgets.hovered.bg_fill = hover;
    v.widgets.hovered.weak_bg_fill = hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text);
    v.widgets.hovered.rounding = r;

    v.widgets.active.bg_fill = ACCENT;
    v.widgets.active.weak_bg_fill = ACCENT;
    v.widgets.active.bg_stroke = Stroke::NONE;
    // egui draws "strong" text (section titles) in this colour, so it must contrast with the panel.
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, if dark { Color32::WHITE } else { Color32::from_rgb(12, 14, 20) });
    v.widgets.active.rounding = r;

    v.widgets.open.bg_fill = hover;
    v.widgets.open.weak_bg_fill = hover;
    v.widgets.open.rounding = r;

    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

    // Pin the theme: otherwise egui follows the Windows light/dark setting and swaps in its own
    // style, which left light text on white cards on PCs set to the light theme.
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|s| {
        s.visuals = v.clone();
        s.spacing.item_spacing = egui::vec2(8.0, 7.0);
        s.spacing.button_padding = egui::vec2(10.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.slider_width = 140.0;
        s.text_styles.insert(TextStyle::Heading, FontId::new(19.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(14.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(12.0, FontFamily::Proportional));
    });
}

#[cfg(test)]
mod tests {
    use eframe::egui;
    /// On a PC set to the Windows light theme egui would pick its light style; the app's own
    /// choice must win (light text on white cards otherwise).
    #[test]
    fn theme_ignores_system_setting() {
        for (system, dark) in [(egui::Theme::Light, true), (egui::Theme::Dark, false), (egui::Theme::Light, false)] {
            let ctx = egui::Context::default();
            ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::System);
            super::apply(&ctx, dark);
            // eframe reports the Windows setting after the app has started.
            ctx.options_mut(|o| o.fallback_theme = system);
            assert_eq!(ctx.style().visuals.dark_mode, dark, "system {system:?}");
            assert_eq!(ctx.style().visuals.panel_fill, super::pal(dark).panel);
        }
    }
}
