//! Monochrome `egui` UI for the opt-in local AI Coach panel and first-time opt-in dialog.
//!
//! Hidden and inert when the Coach is turned off or disabled via `--no-ai` / `ai=off`.

use crate::coach::{
    CoachMode, CoachPromptContext, CodeVerifyResult, DEFAULT_COACH_ENDPOINT, DEFAULT_COACH_MODEL,
};
use crate::coach_catalogue::CoachRefDoc;
use crate::plugin::{CommandSpec, EditorPlugin, KeybindingSpec, PaneSlot, PaneSpec, PluginRegistry};
use crate::theme::{pane_toolbar, thin_hrule, MonoPalette};
use eframe::egui::{self, Key, Margin, RichText, ScrollArea, TextEdit, Vec2};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Built-in plugin entry for the local Coach panel (registered only when AI is allowed).
pub struct CoachPlugin;

impl EditorPlugin for CoachPlugin {
    fn id(&self) -> &'static str {
        "coach"
    }

    fn name(&self) -> &'static str {
        "Local AI Coach"
    }

    fn register(&self, reg: &mut PluginRegistry) {
        reg.add_pane(PaneSpec {
            id: "coach",
            title: "5: COACH",
            slot: PaneSlot::Right,
            plugin_id: self.id(),
        });
        reg.add_command(CommandSpec {
            name: "toggle-coach",
            aliases: &["ai"],
            usage: "Toggle local AI Coach",
            description: "Enable or hide the opt-in local AI Coach panel",
            plugin_id: self.id(),
        });
        reg.add_keybinding(KeybindingSpec {
            keys: "Ctrl/Cmd+K",
            context: "Global",
            description: "Toggle local AI Coach panel",
            plugin_id: self.id(),
        });
    }
}

/// Actions emitted by the Coach panel or opt-in dialog to [`crate::app::EditorApp`].
#[derive(Debug, Clone)]
pub enum CoachAction {
    ConfirmOptIn { endpoint: String, model: String },
    SaveConfig { endpoint: String, model: String },
    SelectModel(String),
    RefreshModels,
    SwitchMode(CoachMode),
    SubmitQuestion(String),
    CancelRequest,
    ApplyVerifiedCode(String),
    CloseCoach,
}

/// UI and request state owned by the Coach panel.
#[derive(Debug)]
pub struct CoachPaneState {
    pub opted_in: bool,
    pub open: bool,
    pub opt_in_dialog_open: bool,
    pub config_open: bool,
    pub mode: CoachMode,
    pub endpoint: String,
    pub model: String,
    pub draft_endpoint: String,
    pub draft_model: String,
    pub available_models: Vec<String>,
    pub models_loading: bool,
    pub server_error: Option<String>,
    pub question_input: String,
    pub streaming: bool,
    pub verifying_code: bool,
    pub active_request_id: u64,
    pub cancel_flag: Option<Arc<AtomicBool>>,
    pub response_text: String,
    pub retrieved_docs: Vec<&'static CoachRefDoc>,
    pub code_verify: Option<CodeVerifyResult>,
    pub focused_diagnostic_summary: Option<String>,
    pub last_context: Option<CoachPromptContext>,
}

impl Default for CoachPaneState {
    fn default() -> Self {
        Self {
            opted_in: false,
            open: false,
            opt_in_dialog_open: false,
            config_open: false,
            mode: CoachMode::Hint,
            endpoint: DEFAULT_COACH_ENDPOINT.to_string(),
            model: DEFAULT_COACH_MODEL.to_string(),
            draft_endpoint: DEFAULT_COACH_ENDPOINT.to_string(),
            draft_model: DEFAULT_COACH_MODEL.to_string(),
            available_models: Vec::new(),
            models_loading: false,
            server_error: None,
            question_input: String::new(),
            streaming: false,
            verifying_code: false,
            active_request_id: 0,
            cancel_flag: None,
            response_text: String::new(),
            retrieved_docs: Vec::new(),
            code_verify: None,
            focused_diagnostic_summary: None,
            last_context: None,
        }
    }
}

/// Renders the first-time opt-in confirmation modal before enabling the local Coach.
pub fn show_coach_opt_in_dialog(
    ctx: &egui::Context,
    state: &mut CoachPaneState,
    palette: MonoPalette,
) -> Option<CoachAction> {
    if !state.opt_in_dialog_open {
        return None;
    }

    let mut action: Option<CoachAction> = None;
    let mut close_clicked = false;

    let frame = egui::Frame::NONE
        .fill(palette.bg)
        .stroke(palette.strong_rule())
        .inner_margin(Margin::same(8));

    egui::Window::new("COACH_OPT_IN")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(frame)
        .default_width(520.0)
        .default_pos(ctx.content_rect().center() - Vec2::new(260.0, 170.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(palette.fg)
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("[LOCAL AI COACH -- OPT-IN]").color(palette.bg),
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
            ui.label(
                RichText::new(
                    "Hipparchia Coach runs strictly against a local OpenAI-compatible server on your machine (Ollama, LM Studio, or llama-server). Your sketch code never leaves localhost.",
                )
                .color(palette.fg),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Modes: HINT (default, short nudge + reference link), EXPLAIN (what an error means), CODE (fix verified with rustc before [APPLY]).",
                )
                .color(palette.muted)
                .small(),
            );
            ui.add_space(6.0);
            thin_hrule(ui, palette);
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("Endpoint:").color(palette.muted).small());
                ui.add(
                    TextEdit::singleline(&mut state.draft_endpoint)
                        .desired_width(f32::INFINITY),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Model:   ").color(palette.muted).small());
                ui.add(
                    TextEdit::singleline(&mut state.draft_model)
                        .desired_width(f32::INFINITY),
                );
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Any model on your local server works (listed via GET /v1/models). Quick start: ollama serve && ollama pull {DEFAULT_COACH_MODEL}"
                ))
                .color(palette.muted)
                .small(),
            );

            ui.add_space(8.0);
            thin_hrule(ui, palette);
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                if ui.button("[CANCEL]").clicked() {
                    close_clicked = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(RichText::new("[ENABLE LOCAL COACH]").strong())
                        .clicked()
                    {
                        let ep = state.draft_endpoint.trim().to_string();
                        let md = state.draft_model.trim().to_string();
                        action = Some(CoachAction::ConfirmOptIn {
                            endpoint: if ep.is_empty() {
                                DEFAULT_COACH_ENDPOINT.to_string()
                            } else {
                                ep
                            },
                            model: if md.is_empty() {
                                DEFAULT_COACH_MODEL.to_string()
                            } else {
                                md
                            },
                        });
                    }
                });
            });
        });

    if close_clicked {
        state.opt_in_dialog_open = false;
    }

    action
}

/// Renders the right-hand monochrome Coach panel when enabled and open.
pub fn show_coach_panel(
    ui: &mut egui::Ui,
    state: &mut CoachPaneState,
    read_only_doc: bool,
    palette: MonoPalette,
) -> Option<CoachAction> {
    if !state.open {
        return None;
    }

    let mut action: Option<CoachAction> = None;

    let panel_frame = egui::Frame::NONE
        .fill(palette.bg)
        .inner_margin(Margin::ZERO);

    egui::Panel::right("coach_panel")
        .resizable(true)
        .default_size(340.0)
        .min_size(260.0)
        .max_size(560.0)
        .frame(panel_frame)
        .show(ui, |ui| {
            // Crisp 1px left vertical border separating Render from Coach.
            let rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    egui::pos2(rect.left() + 0.5, rect.top()),
                    egui::pos2(rect.left() + 0.5, rect.bottom()),
                ],
                palette.rule(),
            );

            // Toolbar: [COACH] + mode tabs + config + close
            pane_toolbar(ui, palette, "[COACH]", true, |ui, fg| {
                if ui
                    .add(egui::Button::new(RichText::new("[X]").color(fg).small()).frame(false))
                    .on_hover_text("Turn off Coach panel")
                    .clicked()
                {
                    action = Some(CoachAction::CloseCoach);
                }
                let cfg_lbl = if state.config_open { "[CFG*]" } else { "[CFG]" };
                if ui
                    .add(egui::Button::new(RichText::new(cfg_lbl).color(fg).small()).frame(false))
                    .on_hover_text("Configure localhost endpoint & model")
                    .clicked()
                {
                    state.config_open = !state.config_open;
                    if state.config_open {
                        state.draft_endpoint = state.endpoint.clone();
                        state.draft_model = state.model.clone();
                    }
                }
                ui.label(RichText::new("|").color(palette.muted).small());

                // Right-to-left order: CODE, EXPLAIN, HINT -> displays HINT EXPLAIN CODE
                for mode in [CoachMode::Code, CoachMode::Explain, CoachMode::Hint] {
                    let active = state.mode == mode;
                    let lbl = if active {
                        format!("[{}*]", mode.label())
                    } else {
                        format!("[{}]", mode.label())
                    };
                    let color = if active { palette.fg } else { palette.muted };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(lbl).color(color).small()).frame(false),
                        )
                        .clicked()
                    {
                        action = Some(CoachAction::SwitchMode(mode));
                    }
                }
            });

            // Model picker & status bar
            egui::Frame::NONE
                .fill(palette.surface)
                .inner_margin(Margin::symmetric(6, 3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("model:").color(palette.muted).small());
                        if !state.available_models.is_empty() {
                            let mut selected = state.model.clone();
                            egui::ComboBox::from_id_salt("coach_model_combo")
                                .selected_text(RichText::new(&selected).small())
                                .width(150.0)
                                .show_ui(ui, |ui| {
                                    for m in &state.available_models {
                                        if ui
                                            .selectable_value(&mut selected, m.clone(), m)
                                            .changed()
                                        {
                                            action = Some(CoachAction::SelectModel(m.clone()));
                                        }
                                    }
                                });
                        } else {
                            ui.label(RichText::new(&state.model).color(palette.fg).small());
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("[REFRESH]").color(palette.muted).small(),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text("Reload models from GET /v1/models")
                                .clicked()
                            {
                                action = Some(CoachAction::RefreshModels);
                            }

                            let status = if state.streaming {
                                "STREAMING..."
                            } else if state.verifying_code {
                                "VERIFYING..."
                            } else if state.models_loading {
                                "CONNECTING..."
                            } else if state.server_error.is_some() {
                                "OFFLINE"
                            } else {
                                "LOCAL"
                            };
                            ui.label(RichText::new(status).color(palette.muted).small());
                        });
                    });
                });
            thin_hrule(ui, palette);

            // Optional collapsible config drawer
            if state.config_open {
                egui::Frame::NONE
                    .fill(palette.bg)
                    .inner_margin(Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("url:  ").color(palette.muted).small());
                            ui.add(
                                TextEdit::singleline(&mut state.draft_endpoint)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("model:").color(palette.muted).small());
                            ui.add(
                                TextEdit::singleline(&mut state.draft_model)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            if ui.small_button("[SAVE & CONNECT]").clicked() {
                                action = Some(CoachAction::SaveConfig {
                                    endpoint: state.draft_endpoint.trim().to_string(),
                                    model: state.draft_model.trim().to_string(),
                                });
                                state.config_open = false;
                            }
                            ui.label(
                                RichText::new("localhost only")
                                    .color(palette.muted)
                                    .small(),
                            );
                        });
                    });
                thin_hrule(ui, palette);
            }

            // Bottom "Ask about your sketch" input row anchored via bottom panel inside this UI
            let input_height = 36.0;
            let body_height = (ui.available_height() - input_height - 2.0).max(80.0);

            ScrollArea::vertical()
                .id_salt("hipparchia_coach_scroll")
                .max_height(body_height)
                .auto_shrink([false, false])
                .stick_to_bottom(state.streaming)
                .show(ui, |ui| {
                    egui::Frame::NONE
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            if let Some(diag) = &state.focused_diagnostic_summary {
                                egui::Frame::NONE
                                    .fill(palette.surface)
                                    .stroke(palette.rule())
                                    .inner_margin(Margin::symmetric(6, 3))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.label(
                                            RichText::new(format!("DIAG: {diag}"))
                                                .color(palette.fg)
                                                .small(),
                                        );
                                    });
                                ui.add_space(6.0);
                            }

                            if let Some(err) = &state.server_error {
                                egui::Frame::NONE
                                    .fill(palette.surface)
                                    .stroke(palette.strong_rule())
                                    .inner_margin(Margin::same(6))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(err).color(palette.fg).small());
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            if ui.small_button("[RETRY]").clicked() {
                                                action = Some(CoachAction::RefreshModels);
                                            }
                                            if ui.small_button("[CONFIGURE]").clicked() {
                                                state.config_open = true;
                                                state.draft_endpoint = state.endpoint.clone();
                                                state.draft_model = state.model.clone();
                                            }
                                        });
                                    });
                                ui.add_space(6.0);
                            }

                            if state.response_text.is_empty() && !state.streaming {
                                let intro = match state.mode {
                                    CoachMode::Hint => {
                                        "HINT mode: short nudge + reference link (no full code).\nClick [EXPLAIN] on any problem below, or ask about your sketch."
                                    }
                                    CoachMode::Explain => {
                                        "EXPLAIN mode: beginner-friendly explanation of errors and Hipparchia APIs.\nClick [EXPLAIN] on any problem below, or ask a question."
                                    }
                                    CoachMode::Code => {
                                        "CODE mode: suggests a minimal fix and compiles it with rustc before [APPLY] appears."
                                    }
                                };
                                ui.label(RichText::new(intro).color(palette.muted).small());
                            } else {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&state.response_text).color(palette.fg),
                                    )
                                    .wrap()
                                    .selectable(true),
                                );
                            }

                            if state.streaming {
                                ui.add_space(4.0);
                                ui.label(RichText::new("...").color(palette.muted).small());
                            }

                            // Reference links retrieved via BM25
                            if !state.retrieved_docs.is_empty() {
                                ui.add_space(8.0);
                                thin_hrule(ui, palette);
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("REF:").color(palette.muted).small());
                                    for doc in &state.retrieved_docs {
                                        ui.hyperlink_to(
                                            RichText::new(format!("[{}]", doc.title))
                                                .color(palette.fg)
                                                .small(),
                                            doc.url,
                                        );
                                    }
                                });
                            }

                            // CODE mode compile gate status & [APPLY] button
                            if state.mode == CoachMode::Code {
                                if state.verifying_code {
                                    ui.add_space(6.0);
                                    egui::Frame::NONE
                                        .fill(palette.surface)
                                        .stroke(palette.rule())
                                        .inner_margin(Margin::symmetric(6, 4))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new("[VERIFYING FIX WITH RUSTC...]")
                                                    .color(palette.muted)
                                                    .small(),
                                            );
                                        });
                                } else if let Some(verify) = &state.code_verify {
                                    ui.add_space(6.0);
                                    match verify {
                                        CodeVerifyResult::Verified { code } => {
                                            egui::Frame::NONE
                                                .fill(palette.surface)
                                                .stroke(palette.strong_rule())
                                                .inner_margin(Margin::symmetric(6, 4))
                                                .show(ui, |ui| {
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.label(
                                                            RichText::new("[BUILDS OK]")
                                                                .color(palette.fg)
                                                                .strong()
                                                                .small(),
                                                        );
                                                        if read_only_doc {
                                                            ui.label(
                                                                RichText::new(
                                                                    "Read-only example ([DUP] first)",
                                                                )
                                                                .color(palette.muted)
                                                                .small(),
                                                            );
                                                        } else if ui
                                                            .button(
                                                                RichText::new("[APPLY]").strong(),
                                                            )
                                                            .clicked()
                                                        {
                                                            action = Some(
                                                                CoachAction::ApplyVerifiedCode(
                                                                    code.clone(),
                                                                ),
                                                            );
                                                        }
                                                    });
                                                });
                                        }
                                        CodeVerifyResult::NoBuildingFix { reason } => {
                                            egui::Frame::NONE
                                                .fill(palette.surface)
                                                .stroke(palette.rule())
                                                .inner_margin(Margin::symmetric(6, 4))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new("No building fix was found.")
                                                            .color(palette.fg)
                                                            .small(),
                                                    );
                                                    ui.label(
                                                        RichText::new(reason)
                                                            .color(palette.muted)
                                                            .small(),
                                                    );
                                                });
                                        }
                                    }
                                }
                            }
                        });
                });

            thin_hrule(ui, palette);

            egui::Frame::NONE
                .inner_margin(Margin::symmetric(6, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let avail = (ui.available_width() - 62.0).max(100.0);
                        let resp = ui.add(
                            TextEdit::singleline(&mut state.question_input)
                                .hint_text("Ask about your sketch...")
                                .desired_width(avail),
                        );
                        let enter_pressed = resp.lost_focus()
                            && ui.input(|i| i.key_pressed(Key::Enter));

                        if state.streaming {
                            if ui.button("[STOP]").clicked() {
                                action = Some(CoachAction::CancelRequest);
                            }
                        } else if ui.button("[ASK]").clicked() || enter_pressed {
                            let q = std::mem::take(&mut state.question_input);
                            action = Some(CoachAction::SubmitQuestion(q));
                        }
                    });
                });
        });

    action
}
