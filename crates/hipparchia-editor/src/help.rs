//! Plain monochrome keyboard-shortcuts & plugin help overlay.
//!
//! Pure `egui` UI module (no desktop-only OS APIs) — web-buildable.

use crate::plugin::PluginRegistry;
use crate::theme::{thin_hrule, MonoPalette};
use eframe::egui::{self, Margin, RichText, ScrollArea, Vec2};

/// Core shortcuts always provided by the editor host (supplemented by registered plugins).
const CORE_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl/Cmd+S", "Save & live-reload sketch"),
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

    let mut close_clicked = false;
    let mut check_updates_clicked = false;
    egui::Window::new("HELP")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(frame)
        .default_width(560.0)
        .default_pos(ctx.content_rect().center() - Vec2::new(280.0, 230.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(palette.fg)
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("[HIPPARCHIA EDITOR -- KEYBOARD SHORTCUTS & PLUGINS]")
                                .color(palette.bg),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("[ESC: CLOSE]").color(palette.bg).small(),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                close_clicked = true;
                            }
                        });
                    });
                });

            ui.add_space(6.0);

            ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    ui.label(RichText::new("CORE SHORTCUTS").color(palette.fg));
                    thin_hrule(ui, palette);
                    ui.add_space(2.0);
                    for (keys, desc) in CORE_SHORTCUTS {
                        ui.label(
                            RichText::new(format!("  {keys:<22} {desc}")).color(palette.fg),
                        );
                    }

                    ui.add_space(8.0);
                    ui.label(RichText::new("PLUGIN SHORTCUTS").color(palette.fg));
                    thin_hrule(ui, palette);
                    ui.add_space(2.0);
                    for kb in registry.keybindings() {
                        ui.label(
                            RichText::new(format!(
                                "  {:<22} [{}] {}",
                                kb.keys, kb.context, kb.description
                            ))
                            .color(palette.fg),
                        );
                    }

                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!(
                            "LOADED BUILT-IN PLUGINS ({})",
                            registry.plugins().len()
                        ))
                        .color(palette.fg),
                    );
                    thin_hrule(ui, palette);
                    ui.add_space(2.0);
                    for (id, name) in registry.plugins() {
                        ui.label(
                            RichText::new(format!("  {id:<14} {name}")).color(palette.muted),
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
