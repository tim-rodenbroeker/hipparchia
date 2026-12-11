//! Plain monochrome keyboard-shortcuts & plugin help overlay.
//!
//! Pure `egui` UI module (no desktop-only OS APIs) — web-buildable.

use crate::plugin::PluginRegistry;
use crate::theme::{thin_hrule, MonoPalette};
use eframe::egui::{self, Align2, Color32, Margin, RichText, ScrollArea, TextStyle, Vec2};

const HELP_TITLE: &str = "[HIPPARCHIA EDITOR -- KEYBOARD SHORTCUTS & PLUGINS]";
const HELP_CLOSE_LABEL: &str = "[ESC: CLOSE]";
/// Minimum horizontal margin between the overlay and the viewport edges (each side).
const VIEWPORT_MARGIN_X: f32 = 16.0;
/// Minimum outer overlay width on very small viewports.
const MIN_OVERLAY_WIDTH: f32 = 240.0;
/// Extra horizontal slack to absorb sub-pixel rounding so single-line rows never wrap.
const ROW_SLACK_PX: f32 = 4.0;
/// Minimum description width kept before shrinking the key column on very narrow viewports.
const MIN_DESC_WIDTH: f32 = 80.0;

/// Core shortcuts always provided by the editor host (supplemented by registered plugins).
const CORE_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl/Cmd+S", "Save & live-reload sketch"),
    ("Ctrl/Cmd+Shift+S", "Save sketch as..."),
    ("Ctrl/Cmd+O", "Open sketch file (.rs)"),
    ("Ctrl/Cmd+N", "New sketch from template"),
    ("Ctrl/Cmd+2", "Focus Code editor pane"),
    ("Ctrl/Cmd+3", "Focus Render preview pane"),
    ("Ctrl/Cmd+P or F5", "Play / Pause preview"),
    ("Ctrl/Cmd+R", "Restart preview from frame 1"),
    ("F6", "Step one frame (when paused)"),
    ("Ctrl/Cmd+L", "Toggle Loop playback"),
    ("Ctrl/Cmd+D", "Duplicate active read-only example"),
    ("Ctrl/Cmd+I", "Invert theme (Dark / Light)"),
    ("F1 or Ctrl/Cmd+/", "Toggle this Help overlay"),
    ("Esc", "Close active overlay"),
];

#[derive(Debug, Clone, Copy)]
struct HelpChromeMetrics {
    frame_margin_x: f32,
    header_chrome_x: f32,
    scrollbar_reserve: f32,
    viewport_width: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct HelpOverlayLayout {
    outer_width: f32,
    inner_width: f32,
    indent_w: f32,
    gap_w: f32,
    shortcut_key_col_w: f32,
    plugin_id_col_w: f32,
}

fn compute_help_layout(
    registry: &PluginRegistry,
    measure: &mut impl FnMut(&str, bool) -> f32,
    chrome: HelpChromeMetrics,
) -> HelpOverlayLayout {
    let indent_w = measure("  ", false).ceil();
    let gap_w = measure("  ", false).ceil();

    let mut shortcut_key_max = 0.0_f32;
    let mut shortcut_desc_max = 0.0_f32;
    for (keys, desc) in CORE_SHORTCUTS {
        shortcut_key_max = shortcut_key_max.max(measure(keys, false));
        shortcut_desc_max = shortcut_desc_max.max(measure(desc, false));
    }
    for kb in registry.keybindings() {
        shortcut_key_max = shortcut_key_max.max(measure(kb.keys, false));
        let desc = format!("[{}] {}", kb.context, kb.description);
        shortcut_desc_max = shortcut_desc_max.max(measure(&desc, false));
    }
    let shortcut_key_col_w = shortcut_key_max.ceil() + 1.0;

    let mut plugin_id_max = 0.0_f32;
    let mut plugin_name_max = 0.0_f32;
    for (id, name) in registry.plugins() {
        plugin_id_max = plugin_id_max.max(measure(id, false));
        plugin_name_max = plugin_name_max.max(measure(name, false));
    }
    let plugin_id_col_w = if plugin_id_max > 0.0 {
        plugin_id_max.ceil() + 1.0
    } else {
        0.0
    };

    let shortcut_row_w = indent_w + shortcut_key_col_w + gap_w + shortcut_desc_max.ceil();
    let plugin_row_w = if registry.plugins().is_empty() {
        0.0
    } else {
        indent_w + plugin_id_col_w + gap_w + plugin_name_max.ceil()
    };
    let plugins_heading = format!("LOADED BUILT-IN PLUGINS ({})", registry.plugins().len());
    let heading_w = measure("CORE SHORTCUTS", false)
        .max(measure("PLUGIN SHORTCUTS", false))
        .max(measure(&plugins_heading, false))
        .ceil();

    let scroll_content_w = shortcut_row_w.max(plugin_row_w).max(heading_w) + ROW_SLACK_PX;
    let header_w = measure(HELP_TITLE, false).ceil()
        + measure(HELP_CLOSE_LABEL, true).ceil()
        + chrome.header_chrome_x
        + ROW_SLACK_PX;

    let desired_inner_w = (scroll_content_w + chrome.scrollbar_reserve).max(header_w);
    let desired_outer_w = (desired_inner_w + chrome.frame_margin_x).ceil();
    let max_outer_w = (chrome.viewport_width - 2.0 * VIEWPORT_MARGIN_X).max(1.0);
    let min_outer_w = MIN_OVERLAY_WIDTH.min(max_outer_w);
    let outer_width = desired_outer_w.clamp(min_outer_w, max_outer_w).floor();
    let inner_width = (outer_width - chrome.frame_margin_x).max(1.0);

    HelpOverlayLayout {
        outer_width,
        inner_width,
        indent_w,
        gap_w,
        shortcut_key_col_w,
        plugin_id_col_w,
    }
}

fn render_two_column_row(
    ui: &mut egui::Ui,
    layout: &HelpOverlayLayout,
    key_col_w: f32,
    key: &str,
    desc: &str,
    color: Color32,
) {
    let row_avail = ui.available_width().max(1.0);
    let max_key_w = (row_avail - layout.indent_w - layout.gap_w - MIN_DESC_WIDTH)
        .max((row_avail * 0.4).max(1.0));
    let effective_key_w = key_col_w.min(max_key_w);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(layout.indent_w);
        ui.allocate_ui_with_layout(
            Vec2::new(effective_key_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_min_width(effective_key_w);
                ui.add(egui::Label::new(RichText::new(key).color(color)).wrap());
            },
        );
        ui.add_space(layout.gap_w);
        ui.add(egui::Label::new(RichText::new(desc).color(color)).wrap());
    });
}

/// Renders the plain monochrome Help overlay listing core shortcuts and all
/// registered built-in plugins + their keybindings.
///
/// Returns `true` when the user clicks `[CHECK FOR UPDATES]`.
pub fn show_help_overlay(
    ctx: &egui::Context,
    open: &mut bool,
    registry: &PluginRegistry,
    palette: MonoPalette,
    checking_updates: bool,
) -> bool {
    if !*open {
        return false;
    }

    let frame = egui::Frame::NONE
        .fill(palette.bg)
        .stroke(palette.strong_rule())
        .inner_margin(Margin::same(8));
    let header_frame = egui::Frame::NONE
        .fill(palette.fg)
        .inner_margin(Margin::symmetric(6, 2));

    let style = ctx.global_style();
    let body_font = TextStyle::Body.resolve(&style);
    let small_font = TextStyle::Small.resolve(&style);
    let scroll = style.spacing.scroll;
    let scrollbar_reserve = scroll
        .allocated_width()
        .max(scroll.bar_inner_margin + scroll.bar_width + scroll.bar_outer_margin);
    let header_chrome_x = header_frame.total_margin().sum().x + style.spacing.item_spacing.x + 8.0;
    let screen_rect = ctx.content_rect();

    let chrome = HelpChromeMetrics {
        frame_margin_x: frame.total_margin().sum().x,
        header_chrome_x,
        scrollbar_reserve,
        viewport_width: screen_rect.width(),
    };

    let layout = ctx.fonts_mut(|fonts| {
        let mut measure = |text: &str, small: bool| -> f32 {
            let font = if small { &small_font } else { &body_font };
            fonts
                .layout_no_wrap(text.to_owned(), font.clone(), Color32::TRANSPARENT)
                .size()
                .x
        };
        compute_help_layout(registry, &mut measure, chrome)
    });

    let max_scroll_height = (screen_rect.height() - 80.0).clamp(80.0, 420.0);

    let mut close_clicked = false;
    let mut check_updates_clicked = false;
    egui::Window::new("HELP")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .frame(frame)
        .default_width(layout.outer_width)
        .min_width(layout.outer_width)
        .max_width(layout.outer_width)
        .show(ctx, |ui| {
            ui.set_width(layout.inner_width);
            header_frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(HELP_CLOSE_LABEL).color(palette.bg).small(),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            close_clicked = true;
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(HELP_TITLE).color(palette.bg))
                                    .truncate(),
                            );
                        });
                    });
                });
            });

            ui.add_space(6.0);

            ScrollArea::vertical()
                .id_salt("help_overlay_scroll")
                .max_height(max_scroll_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new("CORE SHORTCUTS").color(palette.fg)).wrap(),
                    );
                    thin_hrule(ui, palette);
                    ui.add_space(2.0);
                    for (keys, desc) in CORE_SHORTCUTS {
                        render_two_column_row(
                            ui,
                            &layout,
                            layout.shortcut_key_col_w,
                            keys,
                            desc,
                            palette.fg,
                        );
                    }

                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(RichText::new("PLUGIN SHORTCUTS").color(palette.fg))
                            .wrap(),
                    );
                    thin_hrule(ui, palette);
                    ui.add_space(2.0);
                    for kb in registry.keybindings() {
                        let desc = format!("[{}] {}", kb.context, kb.description);
                        render_two_column_row(
                            ui,
                            &layout,
                            layout.shortcut_key_col_w,
                            kb.keys,
                            &desc,
                            palette.fg,
                        );
                    }

                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "LOADED BUILT-IN PLUGINS ({})",
                                registry.plugins().len()
                            ))
                            .color(palette.fg),
                        )
                        .wrap(),
                    );
                    thin_hrule(ui, palette);
                    ui.add_space(2.0);
                    for (id, name) in registry.plugins() {
                        render_two_column_row(
                            ui,
                            &layout,
                            layout.plugin_id_col_w,
                            id,
                            name,
                            palette.muted,
                        );
                    }
                });

            ui.add_space(6.0);
            thin_hrule(ui, palette);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !checking_updates,
                        egui::Button::new(RichText::new("[CHECK FOR UPDATES]").color(palette.fg)),
                    )
                    .clicked()
                {
                    check_updates_clicked = true;
                }
                if checking_updates {
                    ui.label(RichText::new("Checking...").color(palette.muted).small());
                }
            });
        });

    if close_clicked {
        *open = false;
    }

    check_updates_clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::{EditorPlugin, KeybindingSpec};

    struct LongShortcutPlugin;

    impl EditorPlugin for LongShortcutPlugin {
        fn id(&self) -> &'static str {
            "autocomplete"
        }

        fn name(&self) -> &'static str {
            "Autocomplete & Live WGSL Check"
        }

        fn register(&self, reg: &mut PluginRegistry) {
            reg.add_keybinding(KeybindingSpec {
                keys: "j/k or Up/Down, Enter",
                context: "Explorer",
                description: "Navigate tree & open sketch / create from template",
                plugin_id: self.id(),
            });
        }
    }

    #[test]
    fn help_layout_fits_widest_row_and_clamps_to_narrow_viewport() {
        let mut reg = PluginRegistry::default();
        reg.register_plugin(&LongShortcutPlugin);

        let mut mono_measure = |text: &str, small: bool| -> f32 {
            let char_w = if small { 7.0 } else { 8.0 };
            text.chars().count() as f32 * char_w
        };

        let wide = compute_help_layout(
            &reg,
            &mut mono_measure,
            HelpChromeMetrics {
                frame_margin_x: 18.0,
                header_chrome_x: 26.0,
                scrollbar_reserve: 9.0,
                viewport_width: 1280.0,
            },
        );
        let longest_desc_w = mono_measure(
            "[Explorer] Navigate tree & open sketch / create from template",
            false,
        );
        let needed_row_w = wide.indent_w + wide.shortcut_key_col_w + wide.gap_w + longest_desc_w;
        assert!(
            wide.inner_width - 9.0 >= needed_row_w,
            "wide viewport must fit the widest row without wrapping"
        );
        assert!(wide.outer_width <= 1280.0 - 2.0 * VIEWPORT_MARGIN_X);

        let narrow = compute_help_layout(
            &reg,
            &mut mono_measure,
            HelpChromeMetrics {
                frame_margin_x: 18.0,
                header_chrome_x: 26.0,
                scrollbar_reserve: 9.0,
                viewport_width: 480.0,
            },
        );
        let expected_narrow = 480.0 - 2.0 * VIEWPORT_MARGIN_X;
        assert!((narrow.outer_width - expected_narrow).abs() < f32::EPSILON);
        assert!((narrow.inner_width - (expected_narrow - 18.0)).abs() < f32::EPSILON);
    }
}
