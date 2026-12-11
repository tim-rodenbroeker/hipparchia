//! Single-file permacomputing monochrome theme for the Hipparchia Editor.
//!
//! Principles:
//! - Strictly monochrome chrome: black, white, and two grays (`surface`, `muted`),
//!   with light/dark mode implemented purely by inversion.
//! - Syntax tokens use a separate nine-color palette (`SyntaxPalette`) in dark
//!   and light mode (types: cyan on dark, red on light; numbers: yellow on
//!   dark, blue on light); only the chrome stays monochrome.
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

/// Nine-color syntax-highlighting palette for the dark and light themes.
///
/// Uses exactly: `#000000`, `#ffffff`, `#aaaaaa`, `#ff0000`, `#ffff00`,
/// `#0000ff`, `#00ff00`, `#00ffff`, `#ff00ff`.
/// Hues are identical in both modes except three readability swaps on the
/// inverted background: `plain` is white in dark / black in light, `ty` is
/// cyan in dark / red in light (`#00ffff` on white is unreadable), and
/// `number` is yellow in dark / blue in light (`#ffff00` on white is
/// unreadable).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxPalette {
    /// Identifiers & whitespace.
    pub plain: Color32,
    /// Rust keywords (`fn`, `let`, ...).
    pub keyword: Color32,
    /// Types (`u32`, `String`, PascalCase, ...) — `#00ffff` in dark, `#ff0000` in light.
    pub ty: Color32,
    /// String & char literals.
    pub string: Color32,
    /// Numeric literals (`#ffff00` in dark, `#0000ff` in light).
    pub number: Color32,
    /// Line & block comments.
    pub comment: Color32,
    /// Macros (`foo!`) & attributes (`#[...]`).
    pub macro_or_attr: Color32,
    /// Punctuation & operators.
    pub punct: Color32,
}

impl SyntaxPalette {
    pub const fn for_mode(dark_mode: bool) -> Self {
        let plain = if dark_mode {
            Color32::from_rgb(0xff, 0xff, 0xff) // #ffffff
        } else {
            Color32::from_rgb(0x00, 0x00, 0x00) // #000000
        };
        // #00ffff and #ffff00 are unreadable on the light background, so
        // light mode highlights types in red and numbers in blue instead.
        let ty = if dark_mode {
            Color32::from_rgb(0x00, 0xff, 0xff) // #00ffff
        } else {
            Color32::from_rgb(0xff, 0x00, 0x00) // #ff0000
        };
        let number = if dark_mode {
            Color32::from_rgb(0xff, 0xff, 0x00) // #ffff00
        } else {
            Color32::from_rgb(0x00, 0x00, 0xff) // #0000ff
        };
        Self {
            plain,
            keyword: Color32::from_rgb(0xff, 0x00, 0xff),       // #ff00ff
            ty,
            string: Color32::from_rgb(0x00, 0xff, 0x00),        // #00ff00
            number,
            comment: Color32::from_rgb(0xaa, 0xaa, 0xaa),       // #aaaaaa
            macro_or_attr: Color32::from_rgb(0xff, 0x00, 0x00), // #ff0000
            punct: Color32::from_rgb(0x00, 0x00, 0xff),         // #0000ff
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
    // Leave `override_text_color` as `None` so widget states (such as selected
    // ComboBox entries using `selection.stroke` on `selection.bg_fill`) can
    // pick their own contrasting foreground color while default text still
    // resolves to `widgets.noninteractive.text_color()` (`p.fg`).
    visuals.override_text_color = None;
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
            // `Visuals::strong_text_color()` returns `widgets.active.fg_stroke.color`,
            // so `active.fg_stroke` MUST stay high-contrast `p.fg` (never `p.bg`);
            // otherwise `RichText::strong()` paints invisible `p.bg` text on `p.bg`.
            bg_fill: p.surface,
            weak_bg_fill: p.surface,
            bg_stroke: p.strong_rule(),
            corner_radius: CornerRadius::ZERO,
            fg_stroke: Stroke::new(1.5, p.fg),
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

/// Renders a slim plain toolbar row at the top of a pane — no filled header
/// bar. The pane title sits on the left in small text (foreground color when
/// the pane has focus, muted otherwise) and `right_content` on the right,
/// with a crisp 1px rule below. Returns the title label's response so callers
/// can keep click-title-to-focus behavior.
pub fn pane_toolbar(
    ui: &mut egui::Ui,
    palette: MonoPalette,
    title: &str,
    focused: bool,
    right_content: impl FnOnce(&mut egui::Ui, Color32),
) -> egui::Response {
    let fg = if focused { palette.fg } else { palette.muted };

    let frame = egui::Frame::NONE.inner_margin(Margin::symmetric(6, 2));

    let inner = frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            let label_resp = ui.add(
                egui::Label::new(egui::RichText::new(title).color(fg).small())
                    .sense(egui::Sense::click()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                right_content(ui, fg);
            });
            label_resp
        })
        .inner
    });

    // Crisp 1px rule below the toolbar row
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

/// Logical height in points of the slim square-cornered monochrome progress bar.
pub const MONO_PROGRESS_BAR_HEIGHT: f32 = 10.0;

/// Clamps a progress fraction into `[0.0, 1.0]`, mapping non-finite inputs to `0.0`.
pub fn clamp_progress_fraction(fraction: f32) -> f32 {
    if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Renders a slim, square-cornered monochrome progress bar (1px rule border,
/// zero rounding, `palette.bg` track, `palette.fg` fill) matching the terminal look.
pub fn mono_progress_bar(ui: &mut egui::Ui, fraction: f32, palette: MonoPalette) -> egui::Response {
    let frac = clamp_progress_fraction(fraction);
    let width = ui.available_width().max(1.0);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, MONO_PROGRESS_BAR_HEIGHT),
        egui::Sense::hover(),
    );
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::ZERO, palette.bg);
        painter.rect_stroke(
            rect,
            CornerRadius::ZERO,
            palette.rule(),
            egui::StrokeKind::Inside,
        );
        let inner = rect.shrink(2.0);
        let fill_w = (inner.width() * frac).max(0.0);
        if fill_w > 0.0 && inner.height() > 0.0 {
            let fill_rect =
                egui::Rect::from_min_size(inner.min, egui::vec2(fill_w, inner.height()));
            painter.rect_filled(fill_rect, CornerRadius::ZERO, palette.fg);
        }
    }
    response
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
    fn syntax_palette_uses_the_nine_requested_colors_in_both_modes() {
        let requested = [
            Color32::from_rgb(0x00, 0x00, 0x00), // #000000
            Color32::from_rgb(0xff, 0xff, 0xff), // #ffffff
            Color32::from_rgb(0xaa, 0xaa, 0xaa), // #aaaaaa
            Color32::from_rgb(0xff, 0x00, 0x00), // #ff0000
            Color32::from_rgb(0xff, 0xff, 0x00), // #ffff00
            Color32::from_rgb(0x00, 0x00, 0xff), // #0000ff
            Color32::from_rgb(0x00, 0xff, 0x00), // #00ff00
            Color32::from_rgb(0x00, 0xff, 0xff), // #00ffff
            Color32::from_rgb(0xff, 0x00, 0xff), // #ff00ff
        ];
        let dark = SyntaxPalette::for_mode(true);
        let light = SyntaxPalette::for_mode(false);
        // Across the two themes, all nine requested colors are used ...
        let all = [
            dark.plain, dark.keyword, dark.ty, dark.string, dark.number, dark.comment,
            dark.macro_or_attr, dark.punct,
            light.plain, light.keyword, light.ty, light.string, light.number, light.comment,
            light.macro_or_attr, light.punct,
        ];
        let present = requested.iter().filter(|c| all.contains(c)).count();
        assert_eq!(present, 9, "all nine requested colors must be used");
        // ... and the two themes differ only where readability on the
        // inverted background demands it: plain text (white/black), types
        // (cyan on dark, red on light), and numbers (yellow on dark, blue
        // on light).
        assert_eq!(dark.keyword, light.keyword);
        assert_eq!(dark.string, light.string);
        assert_eq!(dark.comment, light.comment);
        assert_eq!(dark.macro_or_attr, light.macro_or_attr);
        assert_eq!(dark.punct, light.punct);
        assert_eq!(dark.plain, Color32::WHITE);
        assert_eq!(light.plain, Color32::BLACK);
        assert_eq!(dark.ty, Color32::from_rgb(0x00, 0xff, 0xff)); // #00ffff
        assert_eq!(light.ty, Color32::from_rgb(0xff, 0x00, 0x00)); // #ff0000
        assert_eq!(dark.number, Color32::from_rgb(0xff, 0xff, 0x00)); // #ffff00
        assert_eq!(light.number, Color32::from_rgb(0x00, 0x00, 0xff)); // #0000ff
    }

    #[test]
    fn embedded_mono_font_is_non_empty_ttf() {
        assert!(EMBEDDED_MONO_FONT.len() > 10_000);
        // TrueType header starts with 0x00010000
        assert_eq!(&EMBEDDED_MONO_FONT[0..4], &[0x00, 0x01, 0x00, 0x00]);
    }

    #[test]
    fn apply_theme_keeps_strong_text_visible_in_both_modes() {
        for dark_mode in [true, false] {
            let ctx = egui::Context::default();
            let palette = apply_theme(&ctx, dark_mode);
            let style = ctx.global_style();
            let visuals = &style.visuals;

            assert_eq!(visuals.text_color(), palette.fg);
            assert_eq!(visuals.weak_text_color(), palette.muted);
            assert_eq!(
                visuals.strong_text_color(),
                palette.fg,
                "RichText::strong() must resolve to foreground color, never background (dark={dark_mode})"
            );
            assert_ne!(visuals.strong_text_color(), palette.bg);
            assert_ne!(visuals.strong_text_color(), palette.surface);
            assert_eq!(visuals.override_text_color, None);
        }
    }

    #[test]
    fn clamp_progress_fraction_handles_bounds_and_non_finite() {
        assert_eq!(clamp_progress_fraction(-0.5), 0.0);
        assert_eq!(clamp_progress_fraction(0.0), 0.0);
        assert_eq!(clamp_progress_fraction(0.42), 0.42);
        assert_eq!(clamp_progress_fraction(1.0), 1.0);
        assert_eq!(clamp_progress_fraction(1.5), 1.0);
        assert_eq!(clamp_progress_fraction(f32::NAN), 0.0);
        assert_eq!(clamp_progress_fraction(f32::INFINITY), 0.0);
        assert_eq!(clamp_progress_fraction(f32::NEG_INFINITY), 0.0);
    }

    #[test]
    fn mono_progress_bar_renders_slim_square_rects_in_both_modes() {
        for dark_mode in [true, false] {
            let ctx = egui::Context::default();
            install_embedded_font(&ctx);
            let palette = apply_theme(&ctx, dark_mode);

            let raw_input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(300.0, 100.0),
                )),
                ..Default::default()
            };
            let mut bar_rect = egui::Rect::NOTHING;
            let mut out = ctx.run_ui(raw_input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    bar_rect = mono_progress_bar(ui, 0.5, palette).rect;
                });
            });

            assert_eq!(bar_rect.height(), MONO_PROGRESS_BAR_HEIGHT);
            let mut saw_track = false;
            let mut saw_fill = false;
            fn visit(
                shape: &egui::epaint::Shape,
                palette: MonoPalette,
                bar_rect: egui::Rect,
                saw_track: &mut bool,
                saw_fill: &mut bool,
            ) {
                match shape {
                    egui::epaint::Shape::Rect(rs) => {
                        if rs.rect == bar_rect && rs.fill == palette.bg {
                            assert_eq!(rs.corner_radius, CornerRadius::ZERO);
                            *saw_track = true;
                        } else if bar_rect.contains_rect(rs.rect)
                            && rs.fill == palette.fg
                            && rs.rect.height() <= MONO_PROGRESS_BAR_HEIGHT
                        {
                            assert_eq!(rs.corner_radius, CornerRadius::ZERO);
                            *saw_fill = true;
                        }
                    }
                    egui::epaint::Shape::Vec(children) => {
                        for ch in children {
                            visit(ch, palette, bar_rect, saw_track, saw_fill);
                        }
                    }
                    _ => {}
                }
            }
            for cs in &out.shapes {
                visit(&cs.shape, palette, bar_rect, &mut saw_track, &mut saw_fill);
            }
            out.textures_delta.clear();
            assert!(saw_track, "expected square track rect (dark={dark_mode})");
            assert!(saw_fill, "expected square fill rect (dark={dark_mode})");
        }
    }
}
