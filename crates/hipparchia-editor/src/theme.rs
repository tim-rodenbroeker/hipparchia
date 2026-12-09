//! Single-file permacomputing monochrome theme for the Hipparchia Editor.
//!
//! Principles:
//! - Strictly monochrome chrome: black, white, and two grays (`surface`, `muted`),
//!   with light/dark mode implemented purely by inversion.
//! - One embedded open-licensed monospace font (`Hack-Regular.ttf`) for both
//!   proportional and monospace text families.
//! - Zero gradients, shadows, rounded corners, icons, or animations.
//! - Crisp 1px rules separating fixed panes.
//! - Pure `egui` (no desktop-only APIs), so the same theme builds for desktop and web.

use eframe::egui::{
    self,
    style::{Selection, WidgetVisuals, Widgets},
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke,
    TextStyle, Visuals,
};
use std::sync::Arc;

/// Embedded MIT-licensed monospace font (`Hack-Regular.ttf`).
const EMBEDDED_MONO_FONT: &[u8] = include_bytes!("../assets/fonts/Hack-Regular.ttf");
const EMBEDDED_FONT_NAME: &str = "hipparchia-mono";

/// Default base monospace font size in logical pixels.
pub const FONT_SIZE: f32 = 13.0;
pub const SMALL_FONT_SIZE: f32 = 11.5;

/// Strict monochrome palette (black, white, and two grays).
/// Light mode is the exact bitwise inversion (`255 - v`) of dark mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonoPalette {
    pub dark_mode: bool,
    /// Primary background (black in dark mode, white in light mode).
    pub bg: Color32,
    /// Primary foreground text & active borders (white in dark, black in light).
    pub fg: Color32,
    /// Subtle surface tint for unfocused headers & line highlights (gray 24 / 231).
    pub surface: Color32,
    /// Secondary muted gray for 1px rules, line numbers, comments & identifiers (gray 152 / 103).
    pub muted: Color32,
}

impl MonoPalette {
    pub const fn for_mode(dark_mode: bool) -> Self {
        if dark_mode {
            Self {
                dark_mode: true,
                bg: Color32::BLACK,
                fg: Color32::WHITE,
                surface: Color32::from_gray(24),
                muted: Color32::from_gray(152),
            }
        } else {
            Self {
                dark_mode: false,
                bg: Color32::WHITE,
                fg: Color32::BLACK,
                surface: Color32::from_gray(231),
                muted: Color32::from_gray(103),
            }
        }
    }

    /// Crisp 1px rule stroke.
    pub const fn rule(&self) -> Stroke {
        Stroke {
            width: 1.0,
            color: self.muted,
        }
    }

    /// High-contrast 1px border stroke (used for focused panes and dialogs).
    pub const fn strong_rule(&self) -> Stroke {
        Stroke {
            width: 1.0,
            color: self.fg,
        }
    }

    /// Explicit spec exception: 128 KB GIF budget status color (green under, red over).
    pub const fn gif_budget_color(within_budget: bool, dark_mode: bool) -> Color32 {
        match (within_budget, dark_mode) {
            (true, true) => Color32::from_rgb(70, 210, 110),
            (true, false) => Color32::from_rgb(0, 130, 45),
            (false, true) => Color32::from_rgb(245, 85, 85),
            (false, false) => Color32::from_rgb(190, 20, 20),
        }
    }
}

/// Installs the single embedded monospace font for every `egui` font family.
pub fn install_embedded_font(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::empty();
    fonts.font_data.insert(
        EMBEDDED_FONT_NAME.to_owned(),
        Arc::new(FontData::from_static(EMBEDDED_MONO_FONT)),
    );
    fonts
        .families
        .insert(FontFamily::Proportional, vec![EMBEDDED_FONT_NAME.to_owned()]);
    fonts
        .families
        .insert(FontFamily::Monospace, vec![EMBEDDED_FONT_NAME.to_owned()]);
    ctx.set_fonts(fonts);
}

/// Applies the monochrome permacomputing style (no rounding, no shadows,
/// no animations, 1px rules, pure inversion for light/dark) to `ctx`.
pub fn apply_theme(ctx: &egui::Context, dark_mode: bool) -> MonoPalette {
    let p = MonoPalette::for_mode(dark_mode);

    let mut style = (*ctx.global_style()).clone();
    style.animation_time = 0.0;
    style.spacing.item_spacing = egui::vec2(6.0, 2.0);
    style.spacing.window_margin = Margin::same(6);
    style.spacing.button_padding = egui::vec2(6.0, 2.0);
    style.spacing.menu_margin = Margin::same(4);
    style.spacing.indent = 14.0;
    style.spacing.scroll.bar_width = 6.0;
    style.spacing.scroll.bar_inner_margin = 2.0;
    style.spacing.scroll.bar_outer_margin = 1.0;

    style.text_styles = [
        (TextStyle::Small, FontId::monospace(SMALL_FONT_SIZE)),
        (TextStyle::Body, FontId::monospace(FONT_SIZE)),
        (TextStyle::Button, FontId::monospace(FONT_SIZE)),
        (TextStyle::Heading, FontId::monospace(FONT_SIZE + 1.0)),
        (TextStyle::Monospace, FontId::monospace(FONT_SIZE)),
    ]
    .into();

    let mut visuals = if dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.dark_mode = dark_mode;
    visuals.override_text_color = Some(p.fg);
    visuals.weak_text_color = Some(p.muted);
    visuals.hyperlink_color = p.fg;
    visuals.warn_fg_color = p.fg;
    visuals.error_fg_color = p.fg;

    visuals.panel_fill = p.bg;
    visuals.window_fill = p.bg;
    visuals.faint_bg_color = p.surface;
    visuals.extreme_bg_color = p.bg;
    visuals.text_edit_bg_color = Some(p.bg);

    visuals.window_corner_radius = CornerRadius::ZERO;
    visuals.menu_corner_radius = CornerRadius::ZERO;
    visuals.window_shadow = Shadow::NONE;
    visuals.popup_shadow = Shadow::NONE;
    visuals.window_stroke = p.strong_rule();
    visuals.window_highlight_topmost = false;
    visuals.resize_corner_size = 8.0;
    visuals.button_frame = true;

    visuals.selection = Selection {
        bg_fill: p.fg,
        stroke: Stroke::new(1.0, p.bg),
    };

    visuals.widgets = Widgets {
        noninteractive: WidgetVisuals {
            bg_fill: p.bg,
            weak_bg_fill: p.bg,
            bg_stroke: p.rule(),
            corner_radius: CornerRadius::ZERO,
            fg_stroke: Stroke::new(1.0, p.fg),
            expansion: 0.0,
        },
        inactive: WidgetVisuals {
            bg_fill: p.bg,
            weak_bg_fill: p.bg,
            bg_stroke: p.rule(),
            corner_radius: CornerRadius::ZERO,
            fg_stroke: Stroke::new(1.0, p.fg),
            expansion: 0.0,
        },
        hovered: WidgetVisuals {
            bg_fill: p.surface,
            weak_bg_fill: p.surface,
            bg_stroke: p.strong_rule(),
            corner_radius: CornerRadius::ZERO,
            fg_stroke: Stroke::new(1.0, p.fg),
            expansion: 0.0,
        },
        active: WidgetVisuals {
            bg_fill: p.fg,
            weak_bg_fill: p.fg,
            bg_stroke: p.strong_rule(),
            corner_radius: CornerRadius::ZERO,
            fg_stroke: Stroke::new(1.0, p.bg),
            expansion: 0.0,
        },
        open: WidgetVisuals {
            bg_fill: p.surface,
            weak_bg_fill: p.surface,
            bg_stroke: p.strong_rule(),
            corner_radius: CornerRadius::ZERO,
            fg_stroke: Stroke::new(1.0, p.fg),
            expansion: 0.0,
        },
    };

    style.visuals = visuals;
    ctx.set_global_style(style);
    p
}

/// Renders a sharp monochrome pane header bar (inverted when the pane has focus).
pub fn pane_header(
    ui: &mut egui::Ui,
    palette: MonoPalette,
    title: &str,
    focused: bool,
    right_content: impl FnOnce(&mut egui::Ui, Color32),
) -> egui::Response {
    let (bg, fg) = if focused {
        (palette.fg, palette.bg)
    } else {
        (palette.surface, palette.fg)
    };

    let frame = egui::Frame::NONE
        .fill(bg)
        .inner_margin(Margin::symmetric(6, 2));

    let inner = frame.show(ui, |ui| {
        ui.visuals_mut().override_text_color = Some(fg);
        ui.horizontal(|ui| {
            let label_resp = ui.add(
                egui::Label::new(egui::RichText::new(title).color(fg))
                    .sense(egui::Sense::click()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                right_content(ui, fg);
            });
            label_resp
        })
        .inner
    });

    // Crisp 1px rule below the header bar
    let rect = inner.response.rect;
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), rect.bottom()),
            egui::pos2(rect.right(), rect.bottom()),
        ],
        palette.rule(),
    );
    inner.inner
}

/// Renders a crisp 1px horizontal separator rule with zero extra bloat.
pub fn thin_hrule(ui: &mut egui::Ui, palette: MonoPalette) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(1.0), 1.0),
        egui::Sense::hover(),
    );
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), rect.center().y),
            egui::pos2(rect.right(), rect.center().y),
        ],
        palette.rule(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_mode_is_exact_inversion_of_dark_mode() {
        let dark = MonoPalette::for_mode(true);
        let light = MonoPalette::for_mode(false);
        assert_eq!(dark.bg, Color32::BLACK);
        assert_eq!(dark.fg, Color32::WHITE);
        assert_eq!(light.bg, Color32::WHITE);
        assert_eq!(light.fg, Color32::BLACK);
        assert_eq!(dark.bg.r() as u16 + light.bg.r() as u16, 255);
        assert_eq!(dark.fg.r() as u16 + light.fg.r() as u16, 255);
        assert_eq!(dark.surface.r() as u16 + light.surface.r() as u16, 255);
        assert_eq!(dark.muted.r() as u16 + light.muted.r() as u16, 255);
    }

    #[test]
    fn embedded_mono_font_is_non_empty_ttf() {
        assert!(EMBEDDED_MONO_FONT.len() > 10_000);
        // TrueType header starts with 0x00010000
        assert_eq!(&EMBEDDED_MONO_FONT[0..4], &[0x00, 0x01, 0x00, 0x00]);
    }
}
