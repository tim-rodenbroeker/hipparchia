//! Monochrome `egui` modal dialog and UI state for the desktop auto-updater.
//!
//! Matches Hipparchia Editor's strict permacomputing monochrome aesthetic in
//! both Dark and Light themes (no rounding, no shadows, 1px rules, bracketed
//! chips).

use crate::coach_models::format_bytes_compact;
use crate::theme::{mono_progress_bar, thin_hrule, MonoPalette};
use crate::updater::{AvailableUpdate, InstallStage, InstallTarget, UpdateError};
use eframe::egui::{self, Margin, RichText, ScrollArea, Vec2};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// User action emitted by the update dialog to [`crate::app::EditorApp`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateAction {
    InstallAndRestart,
    CancelInstall,
    Later,
    SkipVersion(String),
    OpenReleasePage(String),
}

/// State machine for explicit user-triggered update checks from the Help overlay.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ManualCheckState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(String),
    Error(UpdateError),
}

/// UI state for the desktop updater chip and modal dialog.
#[derive(Debug, Default)]
pub struct UpdateUiState {
    pub available: Option<AvailableUpdate>,
    pub dialog_open: bool,
    /// Version string dismissed via `[LATER]` for the current session.
    pub dismissed_version: Option<String>,
    pub manual_check: ManualCheckState,
    pub install_stage: Option<InstallStage>,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub cancel_flag: Option<Arc<AtomicBool>>,
    pub error: Option<UpdateError>,
    pub show_error_details: bool,
}

impl UpdateUiState {
    /// Returns the label for the top-bar chip when an update should be advertised,
    /// or `None` when up to date or dismissed for this session.
    pub fn top_bar_chip_label(&self) -> Option<String> {
        let update = self.available.as_ref()?;
        if self.install_stage.is_none()
            && self.dismissed_version.as_deref() == Some(update.version.as_str())
        {
            return None;
        }
        match self.install_stage {
            Some(InstallStage::Downloading) => {
                if let Some(pct) = self
                    .downloaded_bytes
                    .saturating_mul(100)
                    .checked_div(self.total_bytes)
                {
                    Some(format!("[UPDATING {}%]", pct.min(100)))
                } else {
                    Some("[UPDATING...]".to_string())
                }
            }
            Some(InstallStage::Verifying) => Some("[VERIFYING...]".to_string()),
            Some(InstallStage::Installing) => Some("[INSTALLING...]".to_string()),
            None => Some(format!("[UPDATE v{}]", update.version)),
        }
    }

    /// Returns `true` when an update install is in progress (downloading, verifying, or swapping).
    pub fn is_installing(&self) -> bool {
        self.install_stage.is_some()
    }

    /// Returns `true` when a manual `[CHECK FOR UPDATES]` request is waiting for a result.
    pub fn is_manual_check_in_progress(&self) -> bool {
        matches!(self.manual_check, ManualCheckState::Checking)
    }

    /// Returns `true` when closing the modal via Esc is permitted.
    pub fn can_close_dialog(&self) -> bool {
        !matches!(self.install_stage, Some(InstallStage::Installing))
    }

    /// Marks an explicit user-triggered check as in progress.
    pub fn begin_manual_check(&mut self) {
        self.manual_check = ManualCheckState::Checking;
        self.show_error_details = false;
    }

    /// Opens the dialog for the currently available update (e.g. from the top-bar chip).
    pub fn open_available_dialog(&mut self) {
        if !self.is_manual_check_in_progress() {
            self.manual_check = ManualCheckState::Idle;
        }
        self.dialog_open = true;
    }

    /// Closes the dialog and clears any finished manual-check feedback state.
    pub fn close_dialog(&mut self) {
        self.dialog_open = false;
        if !self.is_manual_check_in_progress() {
            self.manual_check = ManualCheckState::Idle;
            self.show_error_details = false;
        }
    }

    /// Marks the dialog and chip as dismissed for the current version until next start.
    pub fn mark_later(&mut self) {
        self.dialog_open = false;
        self.dismissed_version = self.available.as_ref().map(|u| u.version.clone());
        if !self.is_manual_check_in_progress() {
            self.manual_check = ManualCheckState::Idle;
        }
    }

    /// Clears the available update after the user skips this version.
    pub fn mark_skipped(&mut self) {
        self.dialog_open = false;
        self.available = None;
        self.dismissed_version = None;
        if !self.is_manual_check_in_progress() {
            self.manual_check = ManualCheckState::Idle;
        }
        self.error = None;
        self.show_error_details = false;
    }

    /// Applies a completed update check result to the UI state.
    ///
    /// Returns `true` when this result completes an explicit manual check and should
    /// present the update dialog immediately (closing the Help overlay if open).
    pub fn apply_check_result(
        &mut self,
        result: Result<Option<AvailableUpdate>, UpdateError>,
    ) -> bool {
        let was_manual = self.is_manual_check_in_progress();
        match result {
            Ok(Some(avail)) => {
                let is_same_as_shown = self
                    .available
                    .as_ref()
                    .is_some_and(|cur| cur.version == avail.version);
                let is_dismissed_same = self
                    .dismissed_version
                    .as_deref()
                    .is_some_and(|v| v == avail.version);

                if !self.is_installing() {
                    if was_manual {
                        self.dismissed_version = None;
                        self.manual_check = ManualCheckState::Available(avail.version.clone());
                        self.available = Some(avail);
                        self.dialog_open = true;
                        return true;
                    } else if is_same_as_shown {
                        // Already showing this version: do not re-announce or disturb UI state.
                    } else if is_dismissed_same {
                        // Dismissed for this session: keep hidden for the same version.
                        self.available = Some(avail);
                    } else {
                        self.dismissed_version = None;
                        self.available = Some(avail);
                    }
                } else if was_manual {
                    self.manual_check = ManualCheckState::Available(avail.version);
                    self.dialog_open = true;
                    return true;
                }
                false
            }
            Ok(None) => {
                if was_manual {
                    self.manual_check = ManualCheckState::UpToDate;
                    if !self.is_installing() {
                        self.available = None;
                        self.dismissed_version = None;
                    }
                    self.dialog_open = true;
                    return true;
                }
                false
            }
            Err(err) => {
                if was_manual {
                    self.manual_check = ManualCheckState::Error(err);
                    self.show_error_details = false;
                    self.dialog_open = true;
                    return true;
                }
                // Background check errors stay silent.
                false
            }
        }
    }
}

/// Renders the monochrome update modal window when `state.dialog_open` is true.
pub fn show_update_dialog(
    ctx: &egui::Context,
    state: &mut UpdateUiState,
    current_version: &str,
    install_target: &InstallTarget,
    has_unsaved_edits: bool,
    palette: MonoPalette,
) -> Option<UpdateAction> {
    if !state.dialog_open {
        return None;
    }

    let frame = egui::Frame::NONE
        .fill(palette.bg)
        .stroke(palette.strong_rule())
        .inner_margin(Margin::same(8));

    if !state.is_installing() {
        match state.manual_check.clone() {
            ManualCheckState::UpToDate => {
                let mut close_clicked = false;
                egui::Window::new("UPDATE_DIALOG")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .frame(frame)
                    .default_width(440.0)
                    .default_pos(ctx.content_rect().center() - Vec2::new(220.0, 90.0))
                    .show(ctx, |ui| {
                        egui::Frame::NONE
                            .fill(palette.fg)
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("[UPDATE CHECK]").color(palette.bg));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("[ESC: CLOSE]")
                                                            .color(palette.bg)
                                                            .small(),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                            {
                                                close_clicked = true;
                                            }
                                        },
                                    );
                                });
                            });

                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!("You are up to date (v{current_version})"))
                                .color(palette.fg),
                        );
                        ui.add_space(10.0);
                        if ui.button("[CLOSE]").clicked() {
                            close_clicked = true;
                        }
                    });
                if close_clicked {
                    state.close_dialog();
                }
                return None;
            }
            ManualCheckState::Error(err) => {
                let mut close_clicked = false;
                egui::Window::new("UPDATE_DIALOG")
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(false)
                    .frame(frame)
                    .default_width(480.0)
                    .default_pos(ctx.content_rect().center() - Vec2::new(240.0, 110.0))
                    .show(ctx, |ui| {
                        egui::Frame::NONE
                            .fill(palette.fg)
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("[UPDATE CHECK]").color(palette.bg));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("[ESC: CLOSE]")
                                                            .color(palette.bg)
                                                            .small(),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                            {
                                                close_clicked = true;
                                            }
                                        },
                                    );
                                });
                            });

                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!("Could not check for updates: {}", err.summary))
                                .color(palette.fg),
                        );
                        if !err.details.trim().is_empty() {
                            ui.add_space(4.0);
                            let toggle_lbl = if state.show_error_details {
                                "[HIDE DETAILS]"
                            } else {
                                "[DETAILS]"
                            };
                            if ui
                                .add(
                                    egui::Button::new(RichText::new(toggle_lbl).small())
                                        .frame(false),
                                )
                                .clicked()
                            {
                                state.show_error_details = !state.show_error_details;
                            }
                            if state.show_error_details {
                                ui.add_space(4.0);
                                ScrollArea::vertical()
                                    .id_salt("manual_update_error_details")
                                    .max_height(90.0)
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(&err.details)
                                                .color(palette.muted)
                                                .small(),
                                        );
                                    });
                            }
                        }
                        ui.add_space(10.0);
                        if ui.button("[CLOSE]").clicked() {
                            close_clicked = true;
                        }
                    });
                if close_clicked {
                    state.close_dialog();
                }
                return None;
            }
            ManualCheckState::Idle | ManualCheckState::Checking | ManualCheckState::Available(_) => {}
        }
    }

    let Some(update) = state.available.clone() else {
        state.close_dialog();
        return None;
    };

    let mut action: Option<UpdateAction> = None;
    let mut close_clicked = false;
    let can_close = state.can_close_dialog();

    egui::Window::new("UPDATE_DIALOG")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(frame)
        .default_width(540.0)
        .default_pos(ctx.content_rect().center() - Vec2::new(270.0, 210.0))
        .show(ctx, |ui| {
            // Inverted monochrome title bar matching [HELP] and [LOCAL AI COACH -- OPT-IN]
            egui::Frame::NONE
                .fill(palette.fg)
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("[UPDATE AVAILABLE -- v{}]", update.version))
                                .color(palette.bg),
                        );
                        if can_close {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("[ESC: CLOSE]")
                                                    .color(palette.bg)
                                                    .small(),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        close_clicked = true;
                                    }
                                },
                            );
                        }
                    });
                });

            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "Current: v{current_version}  ->  New: v{}  ({})",
                    update.version,
                    format_bytes_compact(update.asset.size)
                ))
                .color(palette.fg),
            );
            ui.label(
                RichText::new(format!(
                    "Package: {} (signed + SHA-256 verified; settings, sketches, and models are kept)",
                    update.asset.filename
                ))
                .color(palette.muted)
                .small(),
            );

            ui.add_space(6.0);
            thin_hrule(ui, palette);
            ui.add_space(6.0);

            ui.label(RichText::new("RELEASE NOTES").color(palette.muted).small());
            ui.add_space(2.0);
            let notes = if update.notes.trim().is_empty() {
                "No release notes provided for this version."
            } else {
                update.notes.trim()
            };
            egui::Frame::NONE
                .fill(palette.surface)
                .stroke(palette.rule())
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("update_release_notes")
                        .max_height(200.0)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(RichText::new(notes).color(palette.fg).small());
                        });
                });

            ui.add_space(8.0);

            if let Some(stage) = state.install_stage {
                let stage_text = match stage {
                    InstallStage::Downloading => {
                        if let Some(pct) = state
                            .downloaded_bytes
                            .saturating_mul(100)
                            .checked_div(state.total_bytes)
                        {
                            format!(
                                "Downloading... {}% ({} / {})",
                                pct.min(100),
                                format_bytes_compact(state.downloaded_bytes),
                                format_bytes_compact(state.total_bytes)
                            )
                        } else {
                            format!(
                                "Downloading... ({})",
                                format_bytes_compact(state.downloaded_bytes)
                            )
                        }
                    }
                    InstallStage::Verifying => {
                        "Verifying minisign signature and SHA-256...".to_string()
                    }
                    InstallStage::Installing => {
                        "Installing update and restarting Hipparchia Editor...".to_string()
                    }
                };
                ui.label(RichText::new(stage_text).color(palette.fg));

                if stage == InstallStage::Downloading && state.total_bytes > 0 {
                    let frac = (state.downloaded_bytes as f32 / state.total_bytes as f32)
                        .clamp(0.0, 1.0);
                    mono_progress_bar(ui, frac, palette);
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if stage != InstallStage::Installing
                        && ui.button("[CANCEL]").clicked()
                    {
                        action = Some(UpdateAction::CancelInstall);
                    }
                });
            } else if let Some(err) = state.error.clone() {
                egui::Frame::NONE
                    .fill(palette.surface)
                    .stroke(palette.strong_rule())
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("Update failed: {}", err.summary))
                                .color(palette.fg),
                        );
                        ui.add_space(4.0);
                        let toggle_lbl = if state.show_error_details {
                            "[HIDE DETAILS]"
                        } else {
                            "[DETAILS]"
                        };
                        if ui
                            .add(egui::Button::new(RichText::new(toggle_lbl).small()).frame(false))
                            .clicked()
                        {
                            state.show_error_details = !state.show_error_details;
                        }
                        if state.show_error_details {
                            ui.add_space(4.0);
                            ScrollArea::vertical()
                                .id_salt("update_error_details")
                                .max_height(90.0)
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(&err.details).color(palette.muted).small(),
                                    );
                                });
                        }
                    });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if install_target.can_install_in_place() && ui.button("[RETRY]").clicked() {
                        action = Some(UpdateAction::InstallAndRestart);
                    }
                    if ui.button("[OPEN RELEASE PAGE]").clicked() {
                        action = Some(UpdateAction::OpenReleasePage(update.release_url.clone()));
                    }
                    if ui.button("[LATER]").clicked() {
                        action = Some(UpdateAction::Later);
                    }
                });
            } else {
                if let Some(reason) = install_target.fallback_reason() {
                    ui.label(RichText::new(reason).color(palette.muted).small());
                    ui.add_space(6.0);
                } else if has_unsaved_edits {
                    ui.label(
                        RichText::new(
                            "Note: your current sketch has unsaved edits. Save (Ctrl/Cmd+S) before restarting.",
                        )
                        .color(palette.muted)
                        .small(),
                    );
                    ui.add_space(6.0);
                }

                ui.horizontal_wrapped(|ui| {
                    if install_target.can_install_in_place() {
                        if ui.button("[INSTALL & RESTART]").clicked() {
                            action = Some(UpdateAction::InstallAndRestart);
                        }
                    } else if ui.button("[OPEN RELEASE PAGE]").clicked() {
                        action = Some(UpdateAction::OpenReleasePage(update.release_url.clone()));
                    }
                    if ui.button("[LATER]").clicked() {
                        action = Some(UpdateAction::Later);
                    }
                    if ui.button("[SKIP THIS VERSION]").clicked() {
                        action = Some(UpdateAction::SkipVersion(update.version.clone()));
                    }
                });
            }
        });

    if close_clicked && can_close {
        state.close_dialog();
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updater::PlatformAsset;

    fn sample_update_version(version: &str) -> AvailableUpdate {
        AvailableUpdate {
            version: version.to_string(),
            tag: format!("v{version}"),
            notes: "New features.".to_string(),
            release_url: format!("https://github.com/timrodenbroeker/hipparchia/releases/tag/v{version}"),
            platform_key: "darwin-aarch64".to_string(),
            asset: PlatformAsset {
                url: "https://example.com/app.dmg".to_string(),
                filename: format!("Hipparchia-Editor-{version}-macos-arm64.dmg"),
                kind: "macos-dmg".to_string(),
                size: 100 * 1024 * 1024,
                sha256: "a".repeat(64),
                signature: "sig".to_string(),
            },
        }
    }

    #[test]
    fn chip_label_reflects_available_later_skip_and_progress_states() {
        let mut state = UpdateUiState::default();
        assert_eq!(state.top_bar_chip_label(), None);

        state.available = Some(sample_update_version("0.2.0"));
        assert_eq!(state.top_bar_chip_label().as_deref(), Some("[UPDATE v0.2.0]"));

        // Clicking [LATER] hides the chip for the same version for the rest of the session
        state.mark_later();
        assert_eq!(state.top_bar_chip_label(), None);

        // Progress updates show percentage in the chip
        state.dismissed_version = None;
        state.install_stage = Some(InstallStage::Downloading);
        state.downloaded_bytes = 42;
        state.total_bytes = 100;
        assert_eq!(state.top_bar_chip_label().as_deref(), Some("[UPDATING 42%]"));

        state.install_stage = Some(InstallStage::Installing);
        assert!(!state.can_close_dialog());
        assert_eq!(state.top_bar_chip_label().as_deref(), Some("[INSTALLING...]"));

        state.install_stage = None;
        state.mark_skipped();
        assert_eq!(state.top_bar_chip_label(), None);
    }

    #[test]
    fn background_check_respects_session_dismissal_and_announces_newer_version() {
        let mut state = UpdateUiState::default();

        // First discovery shows chip without opening modal dialog.
        assert!(!state.apply_check_result(Ok(Some(sample_update_version("0.2.0")))));
        assert!(!state.dialog_open);
        assert_eq!(state.top_bar_chip_label().as_deref(), Some("[UPDATE v0.2.0]"));

        // Repeating the same version while already showing does not pop open the dialog.
        assert!(!state.apply_check_result(Ok(Some(sample_update_version("0.2.0")))));
        assert!(!state.dialog_open);
        assert_eq!(state.top_bar_chip_label().as_deref(), Some("[UPDATE v0.2.0]"));

        // Dismissing with [LATER] keeps the same version hidden on subsequent checks.
        state.mark_later();
        assert_eq!(state.top_bar_chip_label(), None);
        assert!(!state.apply_check_result(Ok(Some(sample_update_version("0.2.0")))));
        assert_eq!(state.top_bar_chip_label(), None);
        assert!(!state.dialog_open);

        // A newer release published during the same session appears.
        assert!(!state.apply_check_result(Ok(Some(sample_update_version("0.2.1")))));
        assert_eq!(state.top_bar_chip_label().as_deref(), Some("[UPDATE v0.2.1]"));

        // Background errors stay silent.
        assert!(!state.apply_check_result(Err(UpdateError::new("offline", "dns"))));
        assert!(!state.dialog_open);
        assert_eq!(state.manual_check, ManualCheckState::Idle);
    }

    #[test]
    fn manual_check_state_machine_handles_idle_checking_up_to_date_available_and_error() {
        let mut state = UpdateUiState::default();
        assert_eq!(state.manual_check, ManualCheckState::Idle);
        assert!(!state.is_manual_check_in_progress());

        // Idle -> Checking -> UpToDate -> Idle
        state.begin_manual_check();
        assert_eq!(state.manual_check, ManualCheckState::Checking);
        assert!(state.is_manual_check_in_progress());

        assert!(state.apply_check_result(Ok(None)));
        assert_eq!(state.manual_check, ManualCheckState::UpToDate);
        assert!(state.dialog_open);

        state.close_dialog();
        assert!(!state.dialog_open);
        assert_eq!(state.manual_check, ManualCheckState::Idle);

        // Idle -> Checking -> Available (opens dialog even if previously dismissed)
        state.available = Some(sample_update_version("0.2.0"));
        state.mark_later();
        assert_eq!(state.top_bar_chip_label(), None);

        state.begin_manual_check();
        assert!(state.apply_check_result(Ok(Some(sample_update_version("0.2.0")))));
        assert_eq!(state.manual_check, ManualCheckState::Available("0.2.0".to_string()));
        assert!(state.dialog_open);
        assert_eq!(state.top_bar_chip_label().as_deref(), Some("[UPDATE v0.2.0]"));

        state.close_dialog();
        assert_eq!(state.manual_check, ManualCheckState::Idle);

        // Idle -> Checking -> Error -> Idle
        state.begin_manual_check();
        let err = UpdateError::new("Could not contact update server.", "timeout");
        assert!(state.apply_check_result(Err(err.clone())));
        assert_eq!(state.manual_check, ManualCheckState::Error(err));
        assert!(state.dialog_open);

        state.close_dialog();
        assert!(!state.dialog_open);
        assert_eq!(state.manual_check, ManualCheckState::Idle);
    }
}
