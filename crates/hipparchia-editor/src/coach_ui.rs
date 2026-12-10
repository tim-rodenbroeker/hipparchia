//! Monochrome `egui` UI for the opt-in local AI Coach panel and first-time opt-in dialog.
//!
//! Supports two local engines:
//! - **Built-in** (default when the bundled `llama-server` binary is present): downloads
//!   verified GGUF models into the local app data directory and manages `llama-server`
//!   automatically in the background on `127.0.0.1`.
//! - **My own server**: connects strictly to a user-managed localhost OpenAI-compatible
//!   endpoint (Ollama, LM Studio, or `llama-server`).
//!
//! Hidden and inert when the Coach is turned off or disabled via `--no-ai` / `ai=off`.

use crate::coach::{
    format_coach_error, format_code_rationale, format_explain_response, CoachMode,
    CoachPromptContext, CodeDiffSummary, CodeVerifyResult, DiffLineKind,
    DEFAULT_COACH_CONTEXT_WINDOW, DEFAULT_COACH_ENDPOINT, DEFAULT_COACH_MODEL,
};
use crate::coach_catalogue::CoachRefDoc;
use crate::coach_models::{
    check_disk_space_for_model, default_builtin_model, default_models_dir, format_bytes_compact,
    is_model_downloaded, resolve_builtin_model, visible_builtin_models, CoachBuiltinModel,
    DiskSpaceCheck, COACH_BUILTIN_MODELS,
};
use crate::plugin::{CommandSpec, EditorPlugin, KeybindingSpec, PaneSlot, PaneSpec, PluginRegistry};
use crate::settings::CoachEngine;
use crate::theme::{pane_toolbar, thin_hrule, MonoPalette};
use eframe::egui::{self, Key, Margin, RichText, ScrollArea, TextEdit, Vec2};
use std::collections::HashSet;
use std::path::PathBuf;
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoachAction {
    ConfirmOptInBuiltIn { model_id: String },
    ConfirmOptInExternal { endpoint: String, model: String },
    SwitchEngine(CoachEngine),
    SetExperimentalModels(bool),
    SelectBuiltinModel(String),
    DownloadBuiltinModel(String),
    CancelDownload,
    RemoveBuiltinModel(String),
    RetryBuiltInSidecar,
    SaveExternalConfig { endpoint: String, model: String },
    SelectExternalModel(String),
    RefreshExternalModels,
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

    // Engine & bundled sidecar state
    pub bundled_llama_path: Option<PathBuf>,
    pub models_dir: PathBuf,
    pub engine: CoachEngine,
    pub draft_engine: CoachEngine,
    pub builtin_model_id: String,
    pub draft_builtin_model_id: String,
    pub experimental_models: bool,
    pub pending_download_confirm_model_id: Option<String>,
    pub downloaded_model_ids: HashSet<String>,
    pub disk_space_check: Option<DiskSpaceCheck>,

    // Active built-in model download state
    pub downloading_model_id: Option<String>,
    pub download_id: u64,
    pub download_cancel: Option<Arc<AtomicBool>>,
    pub download_bytes: u64,
    pub download_total: u64,
    pub download_error: Option<String>,

    // Active built-in sidecar state
    pub sidecar_starting: bool,
    pub sidecar_start_id: u64,
    pub sidecar_cancel: Option<Arc<AtomicBool>>,
    pub sidecar_endpoint: Option<String>,
    pub sidecar_context_size: Option<usize>,
    pub sidecar_model_id: Option<String>,
    pub sidecar_used_gpu: bool,
    pub sidecar_notice: Option<String>,
    pub sidecar_error: Option<String>,

    // External ("My own server") state
    pub endpoint: String,
    pub model: String,
    pub draft_endpoint: String,
    pub draft_model: String,
    pub available_models: Vec<String>,
    pub models_loading: bool,
    pub server_error: Option<String>,

    // Chat turn state
    pub question_input: String,
    pub streaming: bool,
    pub verifying_code: bool,
    pub active_request_id: u64,
    pub cancel_flag: Option<Arc<AtomicBool>>,
    pub response_text: String,
    pub retrieved_docs: Vec<&'static CoachRefDoc>,
    pub code_verify: Option<CodeVerifyResult>,
    pub code_diff: Option<CodeDiffSummary>,
    pub request_sketch_source: Option<String>,
    pub focused_diagnostic_summary: Option<String>,
    pub last_context: Option<CoachPromptContext>,
}

impl Default for CoachPaneState {
    fn default() -> Self {
        let default_builtin = default_builtin_model().id.to_string();
        Self {
            opted_in: false,
            open: false,
            opt_in_dialog_open: false,
            config_open: false,
            mode: CoachMode::Hint,
            bundled_llama_path: None,
            models_dir: default_models_dir(),
            engine: CoachEngine::External,
            draft_engine: CoachEngine::External,
            builtin_model_id: default_builtin.clone(),
            draft_builtin_model_id: default_builtin,
            experimental_models: false,
            pending_download_confirm_model_id: None,
            downloaded_model_ids: HashSet::new(),
            disk_space_check: None,
            downloading_model_id: None,
            download_id: 0,
            download_cancel: None,
            download_bytes: 0,
            download_total: 0,
            download_error: None,
            sidecar_starting: false,
            sidecar_start_id: 0,
            sidecar_cancel: None,
            sidecar_endpoint: None,
            sidecar_context_size: None,
            sidecar_model_id: None,
            sidecar_used_gpu: false,
            sidecar_notice: None,
            sidecar_error: None,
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
            code_diff: None,
            request_sketch_source: None,
            focused_diagnostic_summary: None,
            last_context: None,
        }
    }
}

impl CoachPaneState {
    /// Returns `true` when this build includes a bundled `llama-server` binary.
    pub fn has_bundled_llama(&self) -> bool {
        self.bundled_llama_path.is_some()
    }

    /// Re-scans `models_dir` to update which curated GGUF models exist on disk.
    pub fn refresh_downloaded_models(&mut self) {
        self.downloaded_model_ids.clear();
        for model in COACH_BUILTIN_MODELS {
            if is_model_downloaded(&self.models_dir, model) {
                self.downloaded_model_ids.insert(model.id.to_string());
            }
        }
    }

    /// Refreshes the free-space check for the currently highlighted built-in model.
    pub fn refresh_disk_space_check(&mut self, model_id: &str) {
        let model = resolve_builtin_model(Some(model_id));
        self.disk_space_check = Some(check_disk_space_for_model(&self.models_dir, model));
    }

    /// Returns `true` if `model_id` is present on disk in `models_dir`.
    pub fn is_builtin_downloaded(&self, model_id: &str) -> bool {
        self.downloaded_model_ids.contains(model_id)
    }

    /// Returns the curated models currently visible in the picker (hides experimental
    /// models unless `experimental_models` is enabled or already downloaded).
    pub fn visible_models(&self) -> Vec<&'static CoachBuiltinModel> {
        let mut models = visible_builtin_models(self.experimental_models);
        for m in COACH_BUILTIN_MODELS {
            if m.experimental
                && !self.experimental_models
                && self.is_builtin_downloaded(m.id)
                && !models.iter().any(|existing| existing.id == m.id)
            {
                models.push(m);
            }
        }
        models
    }

    /// Requests a download for `model_id`: returns `Some(CoachAction::DownloadBuiltinModel)`
    /// immediately for standard models, or arms `pending_download_confirm_model_id` and
    /// returns `None` when the model requires an explicit pre-download confirmation.
    pub fn request_model_download(&mut self, model_id: &str) -> Option<CoachAction> {
        let model = resolve_builtin_model(Some(model_id));
        if model.requires_download_confirm && !self.is_builtin_downloaded(model.id) {
            self.pending_download_confirm_model_id = Some(model.id.to_string());
            None
        } else {
            self.pending_download_confirm_model_id = None;
            Some(CoachAction::DownloadBuiltinModel(model.id.to_string()))
        }
    }

    /// Returns the active OpenAI-compatible localhost base URL to send chat requests to.
    pub fn active_chat_endpoint(&self) -> Option<&str> {
        match self.engine {
            CoachEngine::BuiltIn => self.sidecar_endpoint.as_deref(),
            CoachEngine::External => Some(self.endpoint.as_str()),
        }
    }

    /// Returns the model identifier to pass in `/v1/chat/completions`.
    pub fn active_chat_model(&self) -> &str {
        match self.engine {
            CoachEngine::BuiltIn => &self.builtin_model_id,
            CoachEngine::External => &self.model,
        }
    }

    /// Returns the active context window size in tokens for the selected engine.
    pub fn active_context_window(&self) -> usize {
        match self.engine {
            CoachEngine::BuiltIn => self
                .sidecar_context_size
                .unwrap_or(crate::coach_sidecar::DEFAULT_CONTEXT_SIZE as usize),
            CoachEngine::External => DEFAULT_COACH_CONTEXT_WINDOW,
        }
    }

    /// Returns `true` when the active engine can accept chat prompts immediately.
    pub fn is_chat_ready(&self) -> bool {
        match self.engine {
            CoachEngine::BuiltIn => {
                self.sidecar_endpoint.is_some()
                    && !self.sidecar_starting
                    && self.downloading_model_id.is_none()
            }
            CoachEngine::External => true,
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
    let has_bundled = state.has_bundled_llama();
    if !has_bundled {
        state.draft_engine = CoachEngine::External;
    }

    let frame = egui::Frame::NONE
        .fill(palette.bg)
        .stroke(palette.strong_rule())
        .inner_margin(Margin::same(8));

    egui::Window::new("COACH_OPT_IN")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(frame)
        .default_width(560.0)
        .default_pos(ctx.content_rect().center() - Vec2::new(280.0, 210.0))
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
                    "Hipparchia Coach runs 100% locally on your machine. Your sketch code never leaves this computer.",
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

            // Engine picker
            ui.horizontal(|ui| {
                ui.label(RichText::new("Engine:").color(palette.muted).small());
                if has_bundled {
                    let builtin_active = state.draft_engine == CoachEngine::BuiltIn;
                    let builtin_lbl = if builtin_active {
                        "[Built-in*]"
                    } else {
                        "[Built-in]"
                    };
                    let own_lbl = if !builtin_active {
                        "[My own server*]"
                    } else {
                        "[My own server]"
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(builtin_lbl)
                                    .color(if builtin_active {
                                        palette.fg
                                    } else {
                                        palette.muted
                                    })
                                    .small(),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        state.draft_engine = CoachEngine::BuiltIn;
                        state.refresh_disk_space_check(&state.draft_builtin_model_id.clone());
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(own_lbl)
                                    .color(if !builtin_active {
                                        palette.fg
                                    } else {
                                        palette.muted
                                    })
                                    .small(),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        state.draft_engine = CoachEngine::External;
                    }
                } else {
                    ui.label(RichText::new("My own server").color(palette.fg).small());
                }
            });

            if !has_bundled {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "Note: Built-in engine is unavailable in this build (bundled llama-server not found).",
                    )
                    .color(palette.muted)
                    .small(),
                );
            }

            ui.add_space(6.0);

            if state.draft_engine == CoachEngine::BuiltIn && has_bundled {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(
                            "Pick a local model to download (Q4_K_M GGUF, SHA-256 verified):",
                        )
                        .color(palette.muted)
                        .small(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut exp = state.experimental_models;
                        if ui
                            .checkbox(
                                &mut exp,
                                RichText::new("Experimental models")
                                    .color(palette.muted)
                                    .small(),
                            )
                            .changed()
                        {
                            state.experimental_models = exp;
                            state.pending_download_confirm_model_id = None;
                            if !exp
                                && resolve_builtin_model(Some(&state.draft_builtin_model_id))
                                    .experimental
                                && !state.is_builtin_downloaded(&state.draft_builtin_model_id)
                            {
                                state.draft_builtin_model_id =
                                    default_builtin_model().id.to_string();
                                state.refresh_disk_space_check(
                                    &state.draft_builtin_model_id.clone(),
                                );
                            }
                        }
                    });
                });
                ui.add_space(4.0);

                for model in state.visible_models() {
                    let selected = state.draft_builtin_model_id == model.id;
                    let installed = state.is_builtin_downloaded(model.id);
                    let marker = if selected { "(*)" } else { "( )" };
                    let mut desc = format!(
                        "{marker} {}  ({}, {}, >={} GB RAM)",
                        model.label,
                        format_bytes_compact(model.size_bytes),
                        model.license,
                        model.recommended_ram_gb,
                    );
                    if let Some(note) = model.note {
                        desc.push_str(&format!(" [{note}]"));
                    }
                    if installed {
                        desc.push_str(" [INSTALLED]");
                    }
                    let text_color = if selected { palette.fg } else { palette.muted };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(desc).color(text_color).small())
                                .frame(false),
                        )
                        .clicked()
                    {
                        state.draft_builtin_model_id = model.id.to_string();
                        state.pending_download_confirm_model_id = None;
                        state.refresh_disk_space_check(model.id);
                    }
                }

                ui.add_space(6.0);
                let selected_model = resolve_builtin_model(Some(&state.draft_builtin_model_id));
                let already_downloaded = state.is_builtin_downloaded(selected_model.id);
                if let Some(space) = &state.disk_space_check {
                    let space_color = if space.sufficient || already_downloaded {
                        palette.muted
                    } else {
                        palette.fg
                    };
                    ui.label(RichText::new(&space.summary_text).color(space_color).small());
                }
                ui.label(
                    RichText::new(format!(
                        "Stored in {} -- delete anytime with [REMOVE].",
                        state.models_dir.display()
                    ))
                    .color(palette.muted)
                    .small(),
                );

                // Explicit confirmation box for experimental / non-production models before download
                let awaiting_confirm = !already_downloaded
                    && selected_model.requires_download_confirm
                    && state.pending_download_confirm_model_id.as_deref()
                        == Some(selected_model.id);
                if awaiting_confirm {
                    ui.add_space(6.0);
                    egui::Frame::NONE
                        .fill(palette.surface)
                        .stroke(palette.strong_rule())
                        .inner_margin(Margin::same(6))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Confirm experimental download: {} ({})",
                                    selected_model.label,
                                    format_bytes_compact(selected_model.size_bytes),
                                ))
                                .color(palette.fg)
                                .strong()
                                .small(),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "Licence: {}. {}.",
                                    selected_model.license,
                                    selected_model.note.unwrap_or("Experimental model")
                                ))
                                .color(palette.muted)
                                .small(),
                            );
                        });
                }

                ui.add_space(8.0);
                thin_hrule(ui, palette);
                ui.add_space(6.0);

                let insufficient_space = !already_downloaded
                    && state
                        .disk_space_check
                        .as_ref()
                        .is_some_and(|s| !s.sufficient);
                let confirm_label = if already_downloaded {
                    "[ENABLE LOCAL COACH]"
                } else if awaiting_confirm {
                    "[CONFIRM & DOWNLOAD]"
                } else {
                    "[DOWNLOAD & ENABLE]"
                };

                ui.horizontal(|ui| {
                    if ui.button("[CANCEL]").clicked() {
                        state.pending_download_confirm_model_id = None;
                        close_clicked = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn = ui.add_enabled(
                            !insufficient_space,
                            egui::Button::new(RichText::new(confirm_label).strong()),
                        );
                        if btn.clicked() {
                            if !already_downloaded
                                && selected_model.requires_download_confirm
                                && !awaiting_confirm
                            {
                                state.pending_download_confirm_model_id =
                                    Some(selected_model.id.to_string());
                            } else {
                                state.pending_download_confirm_model_id = None;
                                action = Some(CoachAction::ConfirmOptInBuiltIn {
                                    model_id: selected_model.id.to_string(),
                                });
                            }
                        }
                    });
                });
            } else {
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
                        "Localhost only (Ollama, LM Studio, or llama-server; listed via GET /v1/models). Quick start: ollama serve && ollama pull {DEFAULT_COACH_MODEL}"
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
                            action = Some(CoachAction::ConfirmOptInExternal {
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
            }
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
    let has_bundled = state.has_bundled_llama();

    let panel_frame = egui::Frame::NONE
        .fill(palette.bg)
        .inner_margin(Margin::ZERO);

    egui::Panel::right("coach_panel")
        .resizable(true)
        .default_size(350.0)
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
                    .on_hover_text("Turn off Coach panel (stops built-in engine)")
                    .clicked()
                {
                    action = Some(CoachAction::CloseCoach);
                }
                let cfg_lbl = if state.config_open { "[CFG*]" } else { "[CFG]" };
                if ui
                    .add(egui::Button::new(RichText::new(cfg_lbl).color(fg).small()).frame(false))
                    .on_hover_text("Configure engine, models, and localhost server")
                    .clicked()
                {
                    state.config_open = !state.config_open;
                    if state.config_open {
                        state.draft_engine = state.engine;
                        state.draft_endpoint = state.endpoint.clone();
                        state.draft_model = state.model.clone();
                        state.draft_builtin_model_id = state.builtin_model_id.clone();
                        state.refresh_downloaded_models();
                        state.refresh_disk_space_check(&state.builtin_model_id.clone());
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
                        match state.engine {
                            CoachEngine::BuiltIn => {
                                let current = resolve_builtin_model(Some(&state.builtin_model_id));
                                let mut selected = current.id.to_string();
                                egui::ComboBox::from_id_salt("coach_builtin_model_combo")
                                    .selected_text(RichText::new(current.label).small())
                                    .width(155.0)
                                    .show_ui(ui, |ui| {
                                        for m in state.visible_models() {
                                            let suffix = if state.is_builtin_downloaded(m.id) {
                                                ""
                                            } else if m.experimental {
                                                " [experimental]"
                                            } else {
                                                " [download]"
                                            };
                                            let lbl = format!("{}{}", m.label, suffix);
                                            if ui
                                                .selectable_value(&mut selected, m.id.to_string(), lbl)
                                                .changed()
                                            {
                                                action = Some(CoachAction::SelectBuiltinModel(
                                                    m.id.to_string(),
                                                ));
                                            }
                                        }
                                    });

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let status = if state.streaming {
                                            "STREAMING...".to_string()
                                        } else if state.verifying_code {
                                            "VERIFYING...".to_string()
                                        } else if state.downloading_model_id.is_some() {
                                            let pct = if state.download_total > 0 {
                                                ((state.download_bytes as f64
                                                    / state.download_total as f64)
                                                    * 100.0)
                                                    .clamp(0.0, 100.0)
                                                    .round()
                                                    as u32
                                            } else {
                                                0
                                            };
                                            format!("DL {pct}%")
                                        } else if state.sidecar_starting {
                                            "STARTING...".to_string()
                                        } else if state.sidecar_error.is_some()
                                            || state.download_error.is_some()
                                        {
                                            "ERROR".to_string()
                                        } else if state.sidecar_endpoint.is_some() {
                                            if state.sidecar_used_gpu {
                                                "BUILT-IN".to_string()
                                            } else {
                                                "BUILT-IN (CPU)".to_string()
                                            }
                                        } else {
                                            "NOT READY".to_string()
                                        };
                                        ui.label(RichText::new(status).color(palette.muted).small());
                                    },
                                );
                            }
                            CoachEngine::External => {
                                if !state.available_models.is_empty() {
                                    let mut selected = state.model.clone();
                                    egui::ComboBox::from_id_salt("coach_model_combo")
                                        .selected_text(RichText::new(&selected).small())
                                        .width(145.0)
                                        .show_ui(ui, |ui| {
                                            for m in &state.available_models {
                                                if ui
                                                    .selectable_value(&mut selected, m.clone(), m)
                                                    .changed()
                                                {
                                                    action = Some(
                                                        CoachAction::SelectExternalModel(m.clone()),
                                                    );
                                                }
                                            }
                                        });
                                } else {
                                    ui.label(
                                        RichText::new(&state.model).color(palette.fg).small(),
                                    );
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("[REFRESH]")
                                                        .color(palette.muted)
                                                        .small(),
                                                )
                                                .frame(false),
                                            )
                                            .on_hover_text("Reload models from GET /v1/models")
                                            .clicked()
                                        {
                                            action = Some(CoachAction::RefreshExternalModels);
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
                                        ui.label(
                                            RichText::new(status).color(palette.muted).small(),
                                        );
                                    },
                                );
                            }
                        }
                    });
                });
            thin_hrule(ui, palette);

            // Collapsible [CFG] drawer
            if state.config_open {
                egui::Frame::NONE
                    .fill(palette.bg)
                    .inner_margin(Margin::symmetric(6, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("engine:").color(palette.muted).small());
                            if has_bundled {
                                let is_builtin = state.engine == CoachEngine::BuiltIn;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(if is_builtin {
                                                "[Built-in*]"
                                            } else {
                                                "[Built-in]"
                                            })
                                            .color(if is_builtin {
                                                palette.fg
                                            } else {
                                                palette.muted
                                            })
                                            .small(),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                    && !is_builtin
                                {
                                    action = Some(CoachAction::SwitchEngine(CoachEngine::BuiltIn));
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(if !is_builtin {
                                                "[My own server*]"
                                            } else {
                                                "[My own server]"
                                            })
                                            .color(if !is_builtin {
                                                palette.fg
                                            } else {
                                                palette.muted
                                            })
                                            .small(),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                    && is_builtin
                                {
                                    action = Some(CoachAction::SwitchEngine(CoachEngine::External));
                                }
                            } else {
                                ui.label(
                                    RichText::new("My own server").color(palette.fg).small(),
                                );
                            }
                        });

                        if !has_bundled {
                            ui.label(
                                RichText::new(
                                    "Built-in engine unavailable in this build (bundled llama-server not found).",
                                )
                                .color(palette.muted)
                                .small(),
                            );
                        }

                        ui.add_space(4.0);

                        match state.engine {
                            CoachEngine::BuiltIn => {
                                let downloading_id = state.downloading_model_id.clone();
                                let visible = state.visible_models();
                                for model in visible {
                                    let is_selected = state.builtin_model_id == model.id;
                                    let is_downloaded = state.is_builtin_downloaded(model.id);
                                    let is_downloading =
                                        downloading_id.as_deref() == Some(model.id);
                                    ui.horizontal(|ui| {
                                        let name_color =
                                            if is_selected { palette.fg } else { palette.muted };
                                        let label = format!(
                                            "{} ({}, {})",
                                            model.label,
                                            format_bytes_compact(model.size_bytes),
                                            model.license
                                        );
                                        ui.label(RichText::new(label).color(name_color).small());
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if is_downloading {
                                                    if ui.small_button("[CANCEL]").clicked() {
                                                        action = Some(CoachAction::CancelDownload);
                                                    }
                                                } else if is_downloaded {
                                                    if ui.small_button("[REMOVE]").clicked() {
                                                        action = Some(
                                                            CoachAction::RemoveBuiltinModel(
                                                                model.id.to_string(),
                                                            ),
                                                        );
                                                    }
                                                    if !is_selected && ui.small_button("[USE]").clicked()
                                                    {
                                                        action = Some(
                                                            CoachAction::SelectBuiltinModel(
                                                                model.id.to_string(),
                                                            ),
                                                        );
                                                    }
                                                } else if downloading_id.is_none()
                                                    && ui.small_button("[DOWNLOAD]").clicked()
                                                {
                                                    if let Some(dl_act) =
                                                        state.request_model_download(model.id)
                                                    {
                                                        action = Some(dl_act);
                                                    }
                                                }
                                            },
                                        );
                                    });
                                    if model.experimental {
                                        if let Some(note) = model.note {
                                            ui.label(
                                                RichText::new(format!("  {note}"))
                                                    .color(palette.muted)
                                                    .small(),
                                            );
                                        }
                                    }
                                }
                                ui.add_space(2.0);
                                let mut exp = state.experimental_models;
                                if ui
                                    .checkbox(
                                        &mut exp,
                                        RichText::new("Experimental models")
                                            .color(palette.muted)
                                            .small(),
                                    )
                                    .changed()
                                {
                                    action = Some(CoachAction::SetExperimentalModels(exp));
                                }
                                if let Some(space) = &state.disk_space_check {
                                    ui.add_space(2.0);
                                    ui.label(
                                        RichText::new(&space.summary_text)
                                            .color(palette.muted)
                                            .small(),
                                    );
                                }
                            }
                            CoachEngine::External => {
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
                                        action = Some(CoachAction::SaveExternalConfig {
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
                            }
                        }
                    });
                thin_hrule(ui, palette);
            }

            // Scrollable response body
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

                            // Built-in engine status banners (confirm experimental download, downloading, starting, error, not downloaded)
                            if state.engine == CoachEngine::BuiltIn {
                                if let Some(confirm_id) =
                                    state.pending_download_confirm_model_id.clone()
                                {
                                    let model = resolve_builtin_model(Some(&confirm_id));
                                    egui::Frame::NONE
                                        .fill(palette.surface)
                                        .stroke(palette.strong_rule())
                                        .inner_margin(Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Confirm download: {} ({})",
                                                    model.label,
                                                    format_bytes_compact(model.size_bytes)
                                                ))
                                                .color(palette.fg)
                                                .strong()
                                                .small(),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "Licence: {}. {}.",
                                                    model.license,
                                                    model.note.unwrap_or("Experimental model")
                                                ))
                                                .color(palette.muted)
                                                .small(),
                                            );
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                if ui.small_button("[CONFIRM DOWNLOAD]").clicked() {
                                                    state.pending_download_confirm_model_id = None;
                                                    action = Some(
                                                        CoachAction::DownloadBuiltinModel(
                                                            model.id.to_string(),
                                                        ),
                                                    );
                                                }
                                                if ui.small_button("[CANCEL]").clicked() {
                                                    state.pending_download_confirm_model_id = None;
                                                }
                                            });
                                        });
                                    ui.add_space(6.0);
                                }
                                if let Some(dl_id) = state.downloading_model_id.clone() {
                                    let model = resolve_builtin_model(Some(&dl_id));
                                    let frac = if state.download_total > 0 {
                                        (state.download_bytes as f32 / state.download_total as f32)
                                            .clamp(0.0, 1.0)
                                    } else {
                                        0.0
                                    };
                                    egui::Frame::NONE
                                        .fill(palette.surface)
                                        .stroke(palette.strong_rule())
                                        .inner_margin(Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Downloading {} ({} / {}, {:.0}%)...",
                                                    model.label,
                                                    format_bytes_compact(state.download_bytes),
                                                    format_bytes_compact(state.download_total),
                                                    frac * 100.0
                                                ))
                                                .color(palette.fg)
                                                .small(),
                                            );
                                            ui.add_space(4.0);
                                            ui.add(egui::ProgressBar::new(frac));
                                            ui.add_space(4.0);
                                            if ui.small_button("[CANCEL DOWNLOAD]").clicked() {
                                                action = Some(CoachAction::CancelDownload);
                                            }
                                        });
                                    ui.add_space(6.0);
                                } else if let Some(err) = state.download_error.clone() {
                                    egui::Frame::NONE
                                        .fill(palette.surface)
                                        .stroke(palette.strong_rule())
                                        .inner_margin(Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new(err).color(palette.fg).small());
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                if ui.small_button("[RETRY DOWNLOAD]").clicked() {
                                                    action = Some(
                                                        CoachAction::DownloadBuiltinModel(
                                                            state.builtin_model_id.clone(),
                                                        ),
                                                    );
                                                }
                                                if ui.small_button("[MY OWN SERVER]").clicked() {
                                                    action = Some(CoachAction::SwitchEngine(
                                                        CoachEngine::External,
                                                    ));
                                                }
                                            });
                                        });
                                    ui.add_space(6.0);
                                } else if state.sidecar_starting {
                                    let model =
                                        resolve_builtin_model(Some(&state.builtin_model_id));
                                    egui::Frame::NONE
                                        .fill(palette.surface)
                                        .stroke(palette.rule())
                                        .inner_margin(Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Starting built-in engine ({})...",
                                                    model.label
                                                ))
                                                .color(palette.fg)
                                                .small(),
                                            );
                                        });
                                    ui.add_space(6.0);
                                } else if let Some(err) = state.sidecar_error.clone() {
                                    egui::Frame::NONE
                                        .fill(palette.surface)
                                        .stroke(palette.strong_rule())
                                        .inner_margin(Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new(err).color(palette.fg).small());
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                if ui.small_button("[RETRY]").clicked() {
                                                    action =
                                                        Some(CoachAction::RetryBuiltInSidecar);
                                                }
                                                if ui.small_button("[MY OWN SERVER]").clicked() {
                                                    action = Some(CoachAction::SwitchEngine(
                                                        CoachEngine::External,
                                                    ));
                                                }
                                            });
                                        });
                                    ui.add_space(6.0);
                                } else if !state.is_builtin_downloaded(&state.builtin_model_id) {
                                    let model =
                                        resolve_builtin_model(Some(&state.builtin_model_id));
                                    egui::Frame::NONE
                                        .fill(palette.surface)
                                        .stroke(palette.rule())
                                        .inner_margin(Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} ({}, {}) is not downloaded yet.",
                                                    model.label,
                                                    format_bytes_compact(model.size_bytes),
                                                    model.license
                                                ))
                                                .color(palette.fg)
                                                .small(),
                                            );
                                            if let Some(space) = &state.disk_space_check {
                                                ui.label(
                                                    RichText::new(&space.summary_text)
                                                        .color(palette.muted)
                                                        .small(),
                                                );
                                            }
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                if ui.small_button("[DOWNLOAD MODEL]").clicked() {
                                                    if let Some(dl_act) =
                                                        state.request_model_download(model.id)
                                                    {
                                                        action = Some(dl_act);
                                                    }
                                                }
                                                if ui.small_button("[MODELS & ENGINE]").clicked() {
                                                    state.config_open = true;
                                                }
                                            });
                                        });
                                    ui.add_space(6.0);
                                }

                                if let Some(notice) = &state.sidecar_notice {
                                    ui.label(
                                        RichText::new(format!("Note: {notice}"))
                                            .color(palette.muted)
                                            .small(),
                                    );
                                    ui.add_space(4.0);
                                }
                            }

                            if let Some(err) = &state.server_error {
                                let formatted = format_coach_error(err);
                                egui::Frame::NONE
                                    .fill(palette.surface)
                                    .stroke(palette.strong_rule())
                                    .inner_margin(Margin::same(6))
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&formatted.summary)
                                                    .color(palette.fg)
                                                    .small(),
                                            )
                                            .wrap(),
                                        );
                                        if let Some(details) = &formatted.details {
                                            ui.add_space(3.0);
                                            egui::CollapsingHeader::new(
                                                RichText::new("[DETAILS]")
                                                    .color(palette.muted)
                                                    .small(),
                                            )
                                            .id_salt("coach_error_details")
                                            .default_open(false)
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(details)
                                                            .color(palette.muted)
                                                            .small(),
                                                    )
                                                    .wrap()
                                                    .selectable(true),
                                                );
                                            });
                                        }
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            if state.engine == CoachEngine::External {
                                                if ui.small_button("[RETRY]").clicked() {
                                                    action =
                                                        Some(CoachAction::RefreshExternalModels);
                                                }
                                            } else if ui.small_button("[RETRY ENGINE]").clicked() {
                                                action = Some(CoachAction::RetryBuiltInSidecar);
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

                            if state.mode == CoachMode::Code {
                                if let Some(diff) = &state.code_diff {
                                    if !diff.prose.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&diff.prose).color(palette.fg),
                                            )
                                            .wrap()
                                            .selectable(true),
                                        );
                                        ui.add_space(6.0);
                                    }
                                    if diff.hunks.is_empty() {
                                        ui.label(
                                            RichText::new("(No lines changed.)")
                                                .color(palette.muted)
                                                .small(),
                                        );
                                    } else {
                                        for (h_idx, hunk) in diff.hunks.iter().enumerate() {
                                            if h_idx > 0 {
                                                ui.add_space(4.0);
                                            }
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&hunk.header)
                                                        .color(palette.muted)
                                                        .monospace()
                                                        .small(),
                                                )
                                                .selectable(true),
                                            );
                                            for line in &hunk.lines {
                                                let (prefix, color, strong, bg) = match line.kind {
                                                    DiffLineKind::Add => {
                                                        ('+', palette.fg, true, Some(palette.surface))
                                                    }
                                                    DiffLineKind::Del => {
                                                        ('-', palette.muted, false, Some(palette.surface))
                                                    }
                                                    DiffLineKind::Context => {
                                                        (' ', palette.muted, false, None)
                                                    }
                                                };
                                                let mut rt = RichText::new(format!(
                                                    "{prefix}{}",
                                                    line.text
                                                ))
                                                .color(color)
                                                .monospace()
                                                .small();
                                                if strong {
                                                    rt = rt.strong();
                                                }
                                                if let Some(fill) = bg {
                                                    rt = rt.background_color(fill);
                                                }
                                                ui.add(
                                                    egui::Label::new(rt).wrap().selectable(true),
                                                );
                                            }
                                        }
                                    }
                                } else if state.streaming || state.verifying_code {
                                    let rationale = format_code_rationale(&state.response_text);
                                    let display = if rationale.is_empty() {
                                        "Generating minimal fix..."
                                    } else {
                                        rationale.as_str()
                                    };
                                    ui.add(
                                        egui::Label::new(RichText::new(display).color(palette.fg))
                                            .wrap()
                                            .selectable(true),
                                    );
                                } else if state.response_text.is_empty() {
                                    ui.label(
                                        RichText::new(
                                            "CODE mode: suggests a minimal fix, shows changed lines, and compiles with rustc before [APPLY] appears.",
                                        )
                                        .color(palette.muted)
                                        .small(),
                                    );
                                } else {
                                    let rationale = format_code_rationale(&state.response_text);
                                    if !rationale.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&rationale).color(palette.fg),
                                            )
                                            .wrap()
                                            .selectable(true),
                                        );
                                    }
                                }
                            } else {
                                let visible_text = if state.mode == CoachMode::Explain {
                                    format_explain_response(&state.response_text, !state.streaming)
                                } else {
                                    state.response_text.clone()
                                };
                                if visible_text.is_empty() && !state.streaming {
                                    let intro = match state.mode {
                                        CoachMode::Hint => {
                                            "HINT mode: short nudge + reference link (no full code).\nClick [EXPLAIN] on any problem below, or ask about your sketch."
                                        }
                                        CoachMode::Explain => {
                                            "EXPLAIN mode: beginner-friendly prose explanation of errors and Hipparchia APIs.\nClick [EXPLAIN] on any problem below, or ask a question."
                                        }
                                        CoachMode::Code => unreachable!(),
                                    };
                                    ui.label(RichText::new(intro).color(palette.muted).small());
                                } else if !visible_text.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&visible_text).color(palette.fg),
                                        )
                                        .wrap()
                                        .selectable(true),
                                    );
                                }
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
                        let ready = state.is_chat_ready();
                        let resp = ui.add_enabled(
                            ready || state.streaming,
                            TextEdit::singleline(&mut state.question_input)
                                .hint_text(if ready {
                                    "Ask about your sketch..."
                                } else {
                                    "Waiting for local engine..."
                                })
                                .desired_width(avail),
                        );
                        let enter_pressed = ready
                            && resp.lost_focus()
                            && ui.input(|i| i.key_pressed(Key::Enter));

                        if state.streaming {
                            if ui.button("[STOP]").clicked() {
                                action = Some(CoachAction::CancelRequest);
                            }
                        } else if ui
                            .add_enabled(ready, egui::Button::new("[ASK]"))
                            .clicked()
                            || enter_pressed
                        {
                            let q = std::mem::take(&mut state.question_input);
                            action = Some(CoachAction::SubmitQuestion(q));
                        }
                    });
                });
        });

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coach_pane_state_tracks_engine_switch_and_readiness() {
        let mut state = CoachPaneState::default();
        // Default dev build without bundled binary: External engine.
        assert!(!state.has_bundled_llama());
        assert_eq!(state.engine, CoachEngine::External);
        assert_eq!(state.active_chat_endpoint(), Some(DEFAULT_COACH_ENDPOINT));
        assert_eq!(state.active_chat_model(), DEFAULT_COACH_MODEL);
        assert!(state.is_chat_ready());

        // Switching to BuiltIn when bundled binary is present:
        state.bundled_llama_path = Some(PathBuf::from("/app/Contents/Resources/llama/llama-server"));
        state.engine = CoachEngine::BuiltIn;
        assert!(state.has_bundled_llama());
        assert_eq!(state.active_chat_endpoint(), None);
        assert!(!state.is_chat_ready());

        // Once sidecar is up on loopback, built-in engine is ready with its own endpoint & model ID.
        state.sidecar_endpoint = Some("http://127.0.0.1:45678/v1".to_string());
        state.sidecar_context_size = Some(4096);
        state.builtin_model_id = "qwen2.5-coder-0.5b".to_string();
        assert_eq!(
            state.active_chat_endpoint(),
            Some("http://127.0.0.1:45678/v1")
        );
        assert_eq!(state.active_chat_model(), "qwen2.5-coder-0.5b");
        assert_eq!(state.active_context_window(), 4096);
        assert!(state.is_chat_ready());
        // If sidecar started with a custom context size, active_context_window tracks it.
        state.sidecar_context_size = Some(8192);
        assert_eq!(state.active_context_window(), 8192);
        state.sidecar_context_size = Some(4096);

        // While downloading or starting, built-in engine is not ready for chat.
        state.sidecar_starting = true;
        assert!(!state.is_chat_ready());
        state.sidecar_starting = false;
        state.downloading_model_id = Some("qwen3.5-2b".to_string());
        assert!(!state.is_chat_ready());

        // Switching back to External immediately restores external endpoint & model.
        state.engine = CoachEngine::External;
        assert_eq!(state.active_chat_endpoint(), Some(DEFAULT_COACH_ENDPOINT));
        assert_eq!(state.active_chat_model(), DEFAULT_COACH_MODEL);
        assert!(state.is_chat_ready());
    }

    #[test]
    fn experimental_models_hidden_by_default_and_require_download_confirmation() {
        let mut state = CoachPaneState::default();
        assert!(!state.experimental_models);
        assert!(state.visible_models().iter().any(|m| m.id == "ministral-3-3b"));
        assert!(!state.visible_models().iter().any(|m| m.id == "codestral-22b"));

        state.experimental_models = true;
        assert!(state.visible_models().iter().any(|m| m.id == "codestral-22b"));

        // Standard model starts download directly.
        assert_eq!(
            state.request_model_download("ministral-3-3b"),
            Some(CoachAction::DownloadBuiltinModel("ministral-3-3b".to_string()))
        );
        assert_eq!(state.pending_download_confirm_model_id, None);

        // Experimental non-production model requires explicit confirmation before download.
        assert_eq!(state.request_model_download("codestral-22b"), None);
        assert_eq!(
            state.pending_download_confirm_model_id.as_deref(),
            Some("codestral-22b")
        );
    }
}
