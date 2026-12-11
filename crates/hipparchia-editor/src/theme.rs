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
    let target_theme = if dark_mode {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    // Pin egui's active theme preference so OS `system_theme` updates on Frame 1
    // or at runtime cannot switch popups/widgets onto an unthemed style slot.
    ctx.set_theme(target_theme);

    let mut style = (*ctx.style_of(target_theme)).clone();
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
    // Leave `override_text_color` as `None` so widget states can pick their own
    // contrasting foreground color while default text still resolves to
    // `widgets.noninteractive.text_color()` (`p.fg`).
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

    // Monochrome selection highlight distinct from both `bg` and `surface`
    // (exact bitwise inversion `56 + 199 = 255`) paired with normal high-contrast
    // `p.fg` text/stroke (>11:1 WCAG AAA contrast in both themes). Keeping
    // `selection.stroke` at `p.fg` also keeps `RichText::strong()` / explicit
    // `p.fg` text readable on selected rows and preserves focused `TextEdit`
    // borders instead of painting `p.bg` on `p.bg`.
    let selection_fill = if dark_mode {
        Color32::from_gray(56)
    } else {
        Color32::from_gray(199)
    };
    visuals.selection = Selection {
        bg_fill: selection_fill,
        stroke: Stroke::new(1.0, p.fg),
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
    ctx.set_style_of(target_theme, style);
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
pub(crate) fn wcag_contrast_ratio(a: Color32, b: Color32) -> f32 {
    fn channel_linear(c: u8) -> f32 {
        let s = c as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    fn rel_luminance(c: Color32) -> f32 {
        0.2126 * channel_linear(c.r())
            + 0.7152 * channel_linear(c.g())
            + 0.0722 * channel_linear(c.b())
    }
    let l1 = rel_luminance(a);
    let l2 = rel_luminance(b);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// Finds the painted row rect behind the last matching `Shape::Text` containing `needle`
/// (falling back to `default_bg`) and resolves the text's effective foreground color.
#[cfg(test)]
pub(crate) fn find_row_fill_and_text_color(
    shapes: &[egui::epaint::ClippedShape],
    needle: &str,
    default_bg: Color32,
) -> Option<(egui::Rect, Color32, Color32)> {
    fn collect(
        shape: &egui::epaint::Shape,
        rects: &mut Vec<(egui::Rect, Color32)>,
        texts: &mut Vec<(String, egui::Rect, Color32)>,
    ) {
        match shape {
            egui::epaint::Shape::Rect(rs) => {
                if rs.fill != Color32::TRANSPARENT {
                    rects.push((rs.rect, rs.fill));
                }
            }
            egui::epaint::Shape::Text(ts) => {
                let color = ts
                    .override_text_color
                    .or_else(|| {
                        ts.galley
                            .job
                            .sections
                            .first()
                            .map(|s| s.format.color)
                            .filter(|c| *c != Color32::PLACEHOLDER)
                    })
                    .unwrap_or(ts.fallback_color);
                texts.push((
                    ts.galley.text().to_owned(),
                    ts.galley.rect.translate(ts.pos.to_vec2()),
                    color,
                ));
            }
            egui::epaint::Shape::Vec(children) => {
                for ch in children {
                    collect(ch, rects, texts);
                }
            }
            _ => {}
        }
    }
    let mut rects = Vec::new();
    let mut texts = Vec::new();
    for cs in shapes {
        collect(&cs.shape, &mut rects, &mut texts);
    }
    let (_, text_rect, text_color) = texts
        .into_iter()
        .rev()
        .find(|(t, _, _)| t.contains(needle))?;
    let text_center = text_rect.center();
    let row_fill = rects
        .into_iter()
        .rev()
        .find(|(r, _)| r.contains(text_center) && r.height() <= 40.0)
        .map(|(_, fill)| fill)
        .unwrap_or(default_bg);
    Some((text_rect, row_fill, text_color))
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

    #[test]
    fn apply_theme_selection_visuals_invert_cleanly_and_resist_system_theme_override() {
        let dark_ctx = egui::Context::default();
        let dark_palette = apply_theme(&dark_ctx, true);
        let dark_sel = dark_ctx.global_style().visuals.selection;

        let light_ctx = egui::Context::default();
        let light_palette = apply_theme(&light_ctx, false);
        let light_sel = light_ctx.global_style().visuals.selection;

        // Exact monochrome bitwise inversion between dark and light selection fills
        assert_eq!(dark_sel.bg_fill.r(), dark_sel.bg_fill.g());
        assert_eq!(dark_sel.bg_fill.r(), dark_sel.bg_fill.b());
        assert_eq!(light_sel.bg_fill.r(), light_sel.bg_fill.g());
        assert_eq!(light_sel.bg_fill.r(), light_sel.bg_fill.b());
        assert_eq!(dark_sel.bg_fill.r() as u16 + light_sel.bg_fill.r() as u16, 255);

        for (dark_mode, ctx, palette) in [
            (true, &dark_ctx, dark_palette),
            (false, &light_ctx, light_palette),
        ] {
            let visuals = &ctx.global_style().visuals;
            assert_ne!(visuals.selection.bg_fill, palette.bg);
            assert_ne!(visuals.selection.bg_fill, palette.surface);
            assert_ne!(visuals.selection.bg_fill, palette.fg);
            assert_eq!(
                visuals.selection.stroke.color, palette.fg,
                "selection stroke (selected text & focused TextEdit outline) must be fg (dark={dark_mode})"
            );
            assert!(
                wcag_contrast_ratio(visuals.selection.stroke.color, visuals.selection.bg_fill)
                    >= 7.0,
                "selected text must have >=7:1 contrast on selection fill (dark={dark_mode})"
            );
            assert!(
                wcag_contrast_ratio(visuals.strong_text_color(), visuals.selection.bg_fill) >= 7.0,
                "RichText::strong() must remain readable on selection fill (dark={dark_mode})"
            );
            assert!(
                wcag_contrast_ratio(
                    visuals.widgets.hovered.text_color(),
                    visuals.widgets.hovered.weak_bg_fill
                ) >= 7.0,
                "hovered text must have >=7:1 contrast (dark={dark_mode})"
            );

            // Passing the opposite OS system_theme on Frame 1 must not reset our monochrome style.
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(400.0, 300.0),
                )),
                ..Default::default()
            };
            raw.system_theme = Some(if dark_mode {
                egui::Theme::Light
            } else {
                egui::Theme::Dark
            });
            let mut out = ctx.run_ui(raw, |ui| {
                assert_eq!(ui.visuals().dark_mode, dark_mode);
                assert_eq!(ui.visuals().selection.bg_fill, visuals.selection.bg_fill);
                assert_eq!(ui.visuals().window_fill, palette.bg);
            });
            out.textures_delta.clear();
        }
    }

    #[test]
    fn headless_selectable_rows_and_combobox_maintain_contrast_in_both_themes() {
        for dark_mode in [true, false] {
            let ctx = egui::Context::default();
            install_embedded_font(&ctx);
            let palette = apply_theme(&ctx, dark_mode);
            let expected_sel_fill = ctx.global_style().visuals.selection.bg_fill;

            let mut choice = 1usize;
            let make_input = |events: Vec<egui::Event>| egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(500.0, 400.0),
                )),
                events,
                system_theme: Some(if dark_mode {
                    egui::Theme::Light
                } else {
                    egui::Theme::Dark
                }),
                ..Default::default()
            };

            let render_ui = |ui: &mut egui::Ui, choice: &mut usize| {
                egui::CentralPanel::default().show(ui, |ui| {
                    egui::ComboBox::from_id_salt("theme_test_combo")
                        .selected_text(format!("Option {}", *choice))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(choice, 0, "Option 0");
                            ui.selectable_value(choice, 1, "Option 1");
                            ui.selectable_value(choice, 2, "Option 2");
                        });
                    ui.add_space(6.0);
                    let _ = ui.selectable_label(true, egui::RichText::new("Selected Strong").strong());
                    let _ = ui.selectable_label(true, egui::RichText::new("Selected Small").small());
                    let _ = ui.selectable_label(
                        true,
                        egui::RichText::new("Selected Explicit").color(palette.fg),
                    );
                    let _ = ui.selectable_label(false, "Unselected Row");
                });
            };

            // Open ComboBox by clicking it
            let mut out = ctx.run_ui(make_input(vec![]), |ui| render_ui(ui, &mut choice));
            let (combo_rect, _, _) = find_row_fill_and_text_color(&out.shapes, "Option 1", palette.bg)
                .expect("combo button must render");
            out.textures_delta.clear();
            let click_pos = combo_rect.center();
            for pressed in [true, false] {
                let mut out = ctx.run_ui(
                    make_input(vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]),
                    |ui| render_ui(ui, &mut choice),
                );
                out.textures_delta.clear();
            }

            // Settle popup and check selected + inactive rows
            let mut out = ctx.run_ui(
                make_input(vec![egui::Event::PointerMoved(egui::pos2(2.0, 2.0))]),
                |ui| render_ui(ui, &mut choice),
            );
            let (sel_rect, sel_fill, sel_fg) =
                find_row_fill_and_text_color(&out.shapes, "Option 1", palette.bg)
                    .expect("selected ComboBox row must render");
            assert_eq!(sel_fill, expected_sel_fill);
            assert!(
                wcag_contrast_ratio(sel_fg, sel_fill) >= 7.0,
                "selected ComboBox row contrast too low: fg={sel_fg:?} on fill={sel_fill:?} (dark={dark_mode})"
            );

            for label in ["Selected Strong", "Selected Small", "Selected Explicit"] {
                let (_, fill, fg) = find_row_fill_and_text_color(&out.shapes, label, palette.bg)
                    .unwrap_or_else(|| panic!("{label} must render"));
                assert_eq!(fill, expected_sel_fill, "{label} should use selection fill");
                assert!(
                    wcag_contrast_ratio(fg, fill) >= 7.0,
                    "{label} must have >=7:1 contrast: fg={fg:?} on fill={fill:?} (dark={dark_mode})"
                );
            }

            let (unsel_rect, _, _) =
                find_row_fill_and_text_color(&out.shapes, "Option 0", palette.bg)
                    .expect("unselected ComboBox row must render");
            out.textures_delta.clear();

            // Hover selected row (2 frames so previous-frame widget state applies)
            for _ in 0..2 {
                let mut out = ctx.run_ui(
                    make_input(vec![egui::Event::PointerMoved(sel_rect.center())]),
                    |ui| render_ui(ui, &mut choice),
                );
                let (_, fill, fg) =
                    find_row_fill_and_text_color(&out.shapes, "Option 1", palette.bg)
                        .expect("hovered selected row must render");
                assert_eq!(fill, expected_sel_fill);
                assert!(
                    wcag_contrast_ratio(fg, fill) >= 7.0,
                    "hovered selected row contrast too low: fg={fg:?} on fill={fill:?} (dark={dark_mode})"
                );
                out.textures_delta.clear();
            }

            // Hover unselected row
            for _ in 0..2 {
                let mut out = ctx.run_ui(
                    make_input(vec![egui::Event::PointerMoved(unsel_rect.center())]),
                    |ui| render_ui(ui, &mut choice),
                );
                let (_, fill, fg) =
                    find_row_fill_and_text_color(&out.shapes, "Option 0", palette.bg)
                        .expect("hovered unselected row must render");
                assert_eq!(fill, palette.surface);
                assert!(
                    wcag_contrast_ratio(fg, fill) >= 7.0,
                    "hovered unselected row contrast too low: fg={fg:?} on fill={fill:?} (dark={dark_mode})"
                );
                out.textures_delta.clear();
            }
        }
    }
}
