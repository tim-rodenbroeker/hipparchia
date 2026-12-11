//! Plain-text output & compiler diagnostics plugin.
//!
//! Pure `egui` UI module (no desktop-only OS APIs) — web-buildable.

use crate::diagnostics::{CompilerDiagnostic, DiagnosticSeverity};
use crate::plugin::{CommandSpec, EditorPlugin, KeybindingSpec, PaneSlot, PaneSpec, PluginRegistry};
use crate::theme::{pane_toolbar, MonoPalette};
use eframe::egui::{self, FontId, Key, Margin, RichText, ScrollArea, Sense, TextEdit};
use std::collections::VecDeque;

/// Built-in plugin providing the plain-text Output & Problems pane.
pub struct OutputPlugin;

impl EditorPlugin for OutputPlugin {
    fn id(&self) -> &'static str {
        "output"
    }

    fn name(&self) -> &'static str {
        "Output & Diagnostics"
    }

    fn register(&self, reg: &mut PluginRegistry) {
        reg.add_pane(PaneSpec {
            id: "output",
            title: "4: OUTPUT",
            slot: PaneSlot::Bottom,
            plugin_id: self.id(),
        });
        reg.add_command(CommandSpec {
            name: "toggle-output",
            aliases: &[],
            usage: "Toggle Output pane",
            description: "Show or hide the bottom compiler diagnostics and log panel",
            plugin_id: self.id(),
        });
        reg.add_command(CommandSpec {
            name: "next-diagnostic",
            aliases: &[],
            usage: "Jump to next diagnostic",
            description: "Jump the code cursor to the next compiler error or warning",
            plugin_id: self.id(),
        });
        reg.add_keybinding(KeybindingSpec {
            keys: "Ctrl/Cmd+J",
            context: "Global",
            description: "Toggle Output pane",
            plugin_id: self.id(),
        });
        reg.add_keybinding(KeybindingSpec {
            keys: "Ctrl/Cmd+4",
            context: "Global",
            description: "Focus Output pane",
            plugin_id: self.id(),
        });
        reg.add_keybinding(KeybindingSpec {
            keys: "F8 / Shift+F8",
            context: "Global",
            description: "Jump to next / previous error or warning",
            plugin_id: self.id(),
        });
        reg.add_keybinding(KeybindingSpec {
            keys: "j/k, Enter, Tab",
            context: "Output",
            description: "Select diagnostic, jump to line, switch Problems/Raw",
            plugin_id: self.id(),
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputTab {
    Problems,
    RawOutput,
}

/// Actions emitted by the Output pane.
#[derive(Debug, Clone)]
pub enum OutputAction {
    FocusOutput,
    JumpTo(usize, usize),
    AppendSketchMacro(String),
    ExplainDiagnostic(usize),
}

/// State owned by the Output pane.
#[derive(Debug, Clone)]
pub struct OutputPaneState {
    pub open: bool,
    pub tab: OutputTab,
    pub selected_idx: usize,
}

impl Default for OutputPaneState {
    fn default() -> Self {
        Self {
            open: true,
            tab: OutputTab::Problems,
            selected_idx: 0,
        }
    }
}

/// Renders the plain-text monochrome Output pane (clickable diagnostic rows + raw compiler/runtime text).
#[allow(clippy::too_many_arguments)]
pub fn show_output_pane(
    ui: &mut egui::Ui,
    state: &mut OutputPaneState,
    diagnostics: &[CompilerDiagnostic],
    missing_main_fix: Option<&str>,
    compiler_output: &str,
    io_error: Option<&str>,
    runtime_error: Option<&str>,
    gif_export_error: Option<&str>,
    sketch_logs: &VecDeque<String>,
    toolchain_summary: &str,
    build_status_text: &str,
    show_explain_button: bool,
    focused: bool,
    palette: MonoPalette,
) -> Option<OutputAction> {
    if !state.open {
        return None;
    }

    let mut action: Option<OutputAction> = None;

    if !diagnostics.is_empty() && state.selected_idx >= diagnostics.len() {
        state.selected_idx = diagnostics.len() - 1;
    }

    if focused {
        ui.input_mut(|i| {
            let no_mods = !i.modifiers.command && !i.modifiers.ctrl && !i.modifiers.alt;
            if no_mods && i.consume_key(egui::Modifiers::NONE, Key::Tab) {
                state.tab = match state.tab {
                    OutputTab::Problems => OutputTab::RawOutput,
                    OutputTab::RawOutput => OutputTab::Problems,
                };
            }
            if state.tab == OutputTab::Problems && !diagnostics.is_empty() {
                if no_mods
                    && (i.consume_key(egui::Modifiers::NONE, Key::J)
                        || i.consume_key(egui::Modifiers::NONE, Key::ArrowDown))
                {
                    state.selected_idx = (state.selected_idx + 1).min(diagnostics.len() - 1);
                }
                if no_mods
                    && (i.consume_key(egui::Modifiers::NONE, Key::K)
                        || i.consume_key(egui::Modifiers::NONE, Key::ArrowUp))
                {
                    state.selected_idx = state.selected_idx.saturating_sub(1);
                }
                if no_mods && i.consume_key(egui::Modifiers::NONE, Key::Enter) {
                    if let Some(d) = diagnostics.get(state.selected_idx) {
                        action = Some(OutputAction::JumpTo(d.line_start, d.column_start));
                    }
                }
            }
        });
    }

    let panel_frame = egui::Frame::NONE
        .fill(palette.bg)
        .inner_margin(Margin::ZERO);

    egui::Panel::bottom("compiler_output_panel")
        .resizable(true)
        .default_size(150.0)
        .min_size(76.0)
        .frame(panel_frame)
        .show(ui, |ui| {
            // Crisp 1px top border rule
            let rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    egui::pos2(rect.left(), rect.top() + 0.5),
                    egui::pos2(rect.right(), rect.top() + 0.5),
                ],
                palette.rule(),
            );

            let hdr_resp = pane_toolbar(ui, palette, "[OUTPUT]", focused, |ui, fg| {
                ui.label(RichText::new(toolchain_summary).color(fg).small());
                ui.label(RichText::new("|").color(fg).small());
                let raw_lbl = if state.tab == OutputTab::RawOutput {
                    "[RAW*]"
                } else {
                    "[RAW]"
                };
                if ui
                    .add(egui::Button::new(RichText::new(raw_lbl).color(fg).small()).frame(false))
                    .clicked()
                {
                    state.tab = OutputTab::RawOutput;
                }
                let prob_lbl = if state.tab == OutputTab::Problems {
                    format!("[PROBLEMS ({})*]", diagnostics.len())
                } else {
                    format!("[PROBLEMS ({})]", diagnostics.len())
                };
                if ui
                    .add(egui::Button::new(RichText::new(prob_lbl).color(fg).small()).frame(false))
                    .clicked()
                {
                    state.tab = OutputTab::Problems;
                }
            });
            if hdr_resp.clicked() && action.is_none() {
                action = Some(OutputAction::FocusOutput);
            }

            egui::Frame::NONE
                .inner_margin(Margin::symmetric(8, 4))
                .show(ui, |ui| match state.tab {
                    OutputTab::Problems => {
                        ScrollArea::vertical()
                            .id_salt("hipparchia_problems_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if let Some(err) = io_error {
                                    ui.label(RichText::new(format!("[IO] {err}")).color(palette.fg));
                                }
                                if let Some(err) = runtime_error {
                                    ui.label(
                                        RichText::new(format!("[RUNTIME] {err}"))
                                            .color(palette.fg),
                                    );
                                }
                                if let Some(err) = gif_export_error {
                                    ui.label(
                                        RichText::new(format!("[GIF] {err}")).color(palette.fg),
                                    );
                                }

                                if diagnostics.is_empty() {
                                    ui.label(
                                        RichText::new(build_status_text).color(palette.muted),
                                    );
                                    return;
                                }

                                for (idx, diag) in diagnostics.iter().enumerate() {
                                    let is_selected = focused && idx == state.selected_idx;
                                    let (bg, fg) = if is_selected {
                                        (palette.fg, palette.bg)
                                    } else {
                                        (palette.bg, palette.fg)
                                    };
                                    let tag = match diag.severity {
                                        DiagnosticSeverity::Error => "[ERR]",
                                        DiagnosticSeverity::Warning => "[WRN]",
                                        DiagnosticSeverity::Note => "[NOTE]",
                                        DiagnosticSeverity::Help => "[HELP]",
                                    };
                                    let detail = match &diag.label {
                                        Some(lbl) if !lbl.is_empty() && lbl != &diag.message => {
                                            format!("{} -- {}", diag.display_headline(), lbl)
                                        }
                                        _ => diag.display_headline(),
                                    };
                                    let row_text = format!(
                                        "{tag} {:>4}:{:<3} {}",
                                        diag.line_start, diag.column_start, detail
                                    );

                                    egui::Frame::NONE
                                        .fill(bg)
                                        .inner_margin(Margin::symmetric(4, 1))
                                        .show(ui, |ui| {
                                            ui.set_min_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                let resp = ui
                                                    .add(
                                                        egui::Label::new(
                                                            RichText::new(row_text).color(fg),
                                                        )
                                                        .sense(Sense::click()),
                                                    )
                                                    .on_hover_text(
                                                        "Click or press Enter to jump to line",
                                                    );
                                                if resp.clicked() {
                                                    state.selected_idx = idx;
                                                    action = Some(OutputAction::JumpTo(
                                                        diag.line_start,
                                                        diag.column_start,
                                                    ));
                                                }

                                                if diag.code.as_deref() == Some("E0601") {
                                                    if let Some(snippet) = missing_main_fix {
                                                        let btn = egui::Button::new(
                                                            RichText::new(format!(
                                                                "[ADD {snippet}]"
                                                            ))
                                                            .color(fg)
                                                            .strong(),
                                                        )
                                                        .frame(false);
                                                        if ui
                                                            .add(btn)
                                                            .on_hover_text(format!(
                                                                "Append `{snippet}` to this file"
                                                            ))
                                                            .clicked()
                                                        {
                                                            action = Some(
                                                                OutputAction::AppendSketchMacro(
                                                                    snippet.to_string(),
                                                                ),
                                                            );
                                                        }
                                                    }
                                                }
                                                if show_explain_button {
                                                    let explain_btn = egui::Button::new(
                                                        RichText::new("[EXPLAIN]")
                                                            .color(fg)
                                                            .small(),
                                                    )
                                                    .frame(false);
                                                    if ui
                                                        .add(explain_btn)
                                                        .on_hover_text(
                                                            "Ask local AI Coach to explain this diagnostic",
                                                        )
                                                        .clicked()
                                                    {
                                                        state.selected_idx = idx;
                                                        action =
                                                            Some(OutputAction::ExplainDiagnostic(
                                                                idx,
                                                            ));
                                                    }
                                                }
                                            });
                                        });
                                }
                            });
                    }
                    OutputTab::RawOutput => {
                        ScrollArea::both()
                            .id_salt("hipparchia_raw_output_scroll")
                            .auto_shrink([false, false])
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                let mut full = String::new();
                                if let Some(err) = io_error {
                                    full.push_str(&format!("[IO ERROR]\n{err}\n\n"));
                                }
                                if let Some(err) = runtime_error {
                                    full.push_str(&format!("[RUNTIME ERROR]\n{err}\n\n"));
                                }
                                if let Some(err) = gif_export_error {
                                    full.push_str(&format!("[GIF EXPORT ERROR]\n{err}\n\n"));
                                }
                                if !sketch_logs.is_empty() {
                                    full.push_str("[SKETCH LOG]\n");
                                    for line in sketch_logs {
                                        full.push_str(line);
                                        full.push('\n');
                                    }
                                    full.push('\n');
                                }
                                if compiler_output.is_empty() {
                                    full.push_str(build_status_text);
                                } else {
                                    full.push_str(compiler_output);
                                }

                                let mut read_only = full.as_str();
                                ui.add(
                                    TextEdit::multiline(&mut read_only)
                                        .font(FontId::monospace(12.0))
                                        .desired_width(f32::INFINITY)
                                        .frame(egui::Frame::NONE),
                                );
                            });
                    }
                });
        });

    action
}
