//! Monochrome `egui` modal dialog and UI state for the desktop auto-updater.
//!
//! Matches Hipparchia Editor's strict permacomputing monochrome aesthetic in
//! both Dark and Light themes (no rounding, no shadows, 1px rules, bracketed
//! chips).

use crate::coach_models::format_bytes_compact;
use crate::theme::{thin_hrule, MonoPalette};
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

/// UI state for the desktop updater chip and modal dialog.
#[derive(Debug, Default)]
pub struct UpdateUiState {
    pub available: Option<AvailableUpdate>,
    pub dialog_open: bool,
    pub later_dismissed: bool,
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
        if self.later_dismissed && self.install_stage.is_none() {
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

    /// Returns `true` when closing the modal via Esc is permitted.
    pub fn can_close_dialog(&self) -> bool {
        !matches!(self.install_stage, Some(InstallStage::Installing))
    }

    /// Marks the dialog and chip as dismissed for the remainder of the current session.
    pub fn mark_later(&mut self) {
        self.dialog_open = false;
        self.later_dismissed = true;
    }

    /// Clears the available update after the user skips this version.
    pub fn mark_skipped(&mut self) {
        self.dialog_open = false;
        self.available = None;
        self.error = None;
        self.show_error_details = false;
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
    let Some(update) = state.available.clone() else {
        state.dialog_open = false;
        return None;
    };

    let mut action: Option<UpdateAction> = None;
    let mut close_clicked = false;
    let can_close = state.can_close_dialog();

    let frame = egui::Frame::NONE
        .fill(palette.bg)
        .stroke(palette.strong_rule())
        .inner_margin(Margin::same(8));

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
                    render_mono_progress_bar(ui, frac, palette);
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
        state.dialog_open = false;
    }

    action
}

fn render_mono_progress_bar(ui: &mut egui::Ui, fraction: f32, palette: MonoPalette) {
    let width = ui.available_width().max(80.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 10.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, palette.bg);
    painter.rect_stroke(rect, 0.0, palette.rule(), egui::StrokeKind::Inside);
    let inner = rect.shrink(2.0);
    let fill_w = (inner.width() * fraction).max(0.0);
    if fill_w > 0.0 {
        let fill_rect = egui::Rect::from_min_size(inner.min, Vec2::new(fill_w, inner.height()));
        painter.rect_filled(fill_rect, 0.0, palette.fg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updater::PlatformAsset;

    fn sample_update() -> AvailableUpdate {
        AvailableUpdate {
            version: "0.2.0".to_string(),
            tag: "v0.2.0".to_string(),
            notes: "New features.".to_string(),
            release_url: "https://github.com/timrodenbroeker/hipparchia/releases/tag/v0.2.0"
                .to_string(),
            platform_key: "darwin-aarch64".to_string(),
            asset: PlatformAsset {
                url: "https://example.com/app.dmg".to_string(),
                filename: "Hipparchia-Editor-0.2.0-macos-arm64.dmg".to_string(),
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

        state.available = Some(sample_update());
        assert_eq!(state.top_bar_chip_label().as_deref(), Some("[UPDATE v0.2.0]"));

        // Clicking [LATER] hides the chip for the rest of the session
        state.mark_later();
        assert_eq!(state.top_bar_chip_label(), None);

        // Progress updates show percentage in the chip
        state.later_dismissed = false;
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
}
