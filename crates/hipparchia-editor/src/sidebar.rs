//! Text-tree file explorer plugin (My Sketches / Templates / Examples).
//!
//! Pure `egui` UI module (no desktop-only OS APIs) — web-buildable.
//! Supports both keyboard navigation (`j`/`k`/Arrows, `Enter`, `d`, `f`, `r`)
//! when focused and optional mouse clicks.

use crate::library::{BundledExample, BundledTemplate, BUNDLED_EXAMPLES, BUNDLED_TEMPLATES};
use crate::plugin::{CommandSpec, EditorPlugin, KeybindingSpec, PaneSlot, PaneSpec, PluginRegistry};
use crate::theme::{pane_header, thin_hrule, MonoPalette};
use eframe::egui::{self, Key, Margin, RichText, ScrollArea, Sense, TextEdit};
use std::path::{Path, PathBuf};

/// Built-in plugin providing the text-tree file explorer pane.
pub struct ExplorerPlugin;

impl EditorPlugin for ExplorerPlugin {
    fn id(&self) -> &'static str {
        "explorer"
    }

    fn name(&self) -> &'static str {
        "File Explorer"
    }

    fn register(&self, reg: &mut PluginRegistry) {
        reg.add_pane(PaneSpec {
            id: "explorer",
            title: "1: EXPLORER",
            slot: PaneSlot::Left,
            plugin_id: self.id(),
        });
        reg.add_command(CommandSpec {
            name: "toggle-explorer",
            aliases: &[],
            usage: "Toggle Explorer pane",
            description: "Show or hide the My Sketches / Templates / Examples tree",
            plugin_id: self.id(),
        });
        reg.add_command(CommandSpec {
            name: "duplicate-example",
            aliases: &[],
            usage: "Duplicate read-only example",
            description: "Copy the selected example and its image assets into My Sketches",
            plugin_id: self.id(),
        });
        reg.add_keybinding(KeybindingSpec {
            keys: "Ctrl/Cmd+B",
            context: "Global",
            description: "Toggle Explorer sidebar",
            plugin_id: self.id(),
        });
        reg.add_keybinding(KeybindingSpec {
            keys: "Ctrl/Cmd+1",
            context: "Global",
            description: "Focus Explorer pane",
            plugin_id: self.id(),
        });
        reg.add_keybinding(KeybindingSpec {
            keys: "j/k or Up/Down, Enter",
            context: "Explorer",
            description: "Navigate tree & open sketch / create from template",
            plugin_id: self.id(),
        });
        reg.add_keybinding(KeybindingSpec {
            keys: "d / f / r",
            context: "Explorer",
            description: "Duplicate example / Pick folder / Refresh sketches",
            plugin_id: self.id(),
        });
    }
}

/// Actions emitted by the Explorer pane back to the editor host.
#[derive(Debug, Clone)]
pub enum SidebarAction {
    FocusExplorer,
    PickMySketchesFolder,
    RefreshMySketches,
    OpenUserSketch(PathBuf),
    CreateFromTemplate(&'static BundledTemplate),
    OpenExample(&'static BundledExample),
    DuplicateExample(&'static BundledExample),
}

/// Active document identity used to mark the open file in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveSidebarItem<'a> {
    UserFile(&'a Path),
    Example(&'static str),
    None,
}

/// Persistent UI state for the text-tree explorer.
#[derive(Debug, Clone)]
pub struct ExplorerState {
    pub filter: String,
    pub my_open: bool,
    pub templates_open: bool,
    pub examples_open: bool,
    pub cursor: usize,
}

impl Default for ExplorerState {
    fn default() -> Self {
        Self {
            filter: String::new(),
            my_open: true,
            templates_open: true,
            examples_open: true,
            cursor: 0,
        }
    }
}

#[derive(Clone)]
enum TreeRow {
    SectionHeader {
        section: SectionKind,
        label: String,
        expanded: bool,
    },
    PickFolderAction,
    UserFile {
        path: PathBuf,
        name: String,
        is_last: bool,
    },
    Template {
        tpl: &'static BundledTemplate,
        is_last: bool,
    },
    Example {
        ex: &'static BundledExample,
        is_last: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SectionKind {
    MySketches,
    Templates,
    Examples,
}

/// Renders the monochrome text-tree Explorer pane with keyboard and mouse support.
#[allow(clippy::too_many_arguments)]
pub fn show_explorer(
    ui: &mut egui::Ui,
    state: &mut ExplorerState,
    my_sketches_dir: Option<&Path>,
    user_sketches: &[PathBuf],
    active: ActiveSidebarItem<'_>,
    focused: bool,
    palette: MonoPalette,
) -> Option<SidebarAction> {
    let mut action: Option<SidebarAction> = None;

    let query = state.filter.trim().to_ascii_lowercase();
    let rows = build_tree_rows(state, my_sketches_dir, user_sketches, &query);
    if !rows.is_empty() && state.cursor >= rows.len() {
        state.cursor = rows.len() - 1;
    }

    let filter_id = ui.make_persistent_id("hipparchia_explorer_filter");
    let filter_has_focus = ui.ctx().memory(|m| m.has_focus(filter_id));

    // Handle keyboard navigation when Explorer is focused (and filter input is not).
    let mut scroll_to_cursor = false;
    if focused && !filter_has_focus {
        ui.input_mut(|i| {
            let no_mods = !i.modifiers.command && !i.modifiers.ctrl && !i.modifiers.alt;
            if no_mods && (i.consume_key(egui::Modifiers::NONE, Key::J)
                || i.consume_key(egui::Modifiers::NONE, Key::ArrowDown))
                && !rows.is_empty()
            {
                state.cursor = (state.cursor + 1).min(rows.len() - 1);
                scroll_to_cursor = true;
            }
            if no_mods && (i.consume_key(egui::Modifiers::NONE, Key::K)
                || i.consume_key(egui::Modifiers::NONE, Key::ArrowUp))
                && !rows.is_empty()
            {
                state.cursor = state.cursor.saturating_sub(1);
                scroll_to_cursor = true;
            }
            if no_mods && i.consume_key(egui::Modifiers::NONE, Key::Enter) {
                if let Some(row) = rows.get(state.cursor) {
                    match row {
                        TreeRow::SectionHeader { section, .. } => toggle_section(state, *section),
                        TreeRow::PickFolderAction => {
                            action = Some(SidebarAction::PickMySketchesFolder);
                        }
                        TreeRow::UserFile { path, .. } => {
                            action = Some(SidebarAction::OpenUserSketch(path.clone()));
                        }
                        TreeRow::Template { tpl, .. } => {
                            action = Some(SidebarAction::CreateFromTemplate(tpl));
                        }
                        TreeRow::Example { ex, .. } => {
                            action = Some(SidebarAction::OpenExample(ex));
                        }
                    }
                }
            }
            if no_mods && i.consume_key(egui::Modifiers::NONE, Key::D) {
                if let Some(TreeRow::Example { ex, .. }) = rows.get(state.cursor) {
                    action = Some(SidebarAction::DuplicateExample(ex));
                }
            }
            if no_mods && i.consume_key(egui::Modifiers::NONE, Key::F) {
                action = Some(SidebarAction::PickMySketchesFolder);
            }
            if no_mods && i.consume_key(egui::Modifiers::NONE, Key::R) {
                action = Some(SidebarAction::RefreshMySketches);
            }
            if no_mods && i.consume_key(egui::Modifiers::NONE, Key::Slash) {
                ui.ctx().memory_mut(|m| m.request_focus(filter_id));
            }
        });
    } else if filter_has_focus
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
    {
        state.filter.clear();
        ui.ctx().memory_mut(|m| m.surrender_focus(filter_id));
    }

    let panel_frame = egui::Frame::NONE
        .fill(palette.bg)
        .inner_margin(Margin::ZERO);

    egui::Panel::left("library_sidebar")
        .resizable(true)
        .default_size(255.0)
        .min_size(200.0)
        .max_size(380.0)
        .frame(panel_frame)
        .show(ui, |ui| {
            // Paint crisp 1px right rule
            let panel_rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    egui::pos2(panel_rect.right() - 0.5, panel_rect.top()),
                    egui::pos2(panel_rect.right() - 0.5, panel_rect.bottom()),
                ],
                palette.rule(),
            );

            let hdr_resp = pane_header(ui, palette, "[1: EXPLORER]", focused, |ui, fg| {
                ui.label(RichText::new("j/k Enter d").color(fg).small());
            });
            if hdr_resp.clicked() && action.is_none() {
                action = Some(SidebarAction::FocusExplorer);
            }

            // Compact plain filter row
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(6, 3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("/").color(palette.muted));
                        let resp = ui.add(
                            TextEdit::singleline(&mut state.filter)
                                .id(filter_id)
                                .hint_text("filter...")
                                .frame(egui::Frame::NONE)
                                .desired_width(f32::INFINITY),
                        );
                        if resp.gained_focus() && action.is_none() {
                            action = Some(SidebarAction::FocusExplorer);
                        }
                    });
                });
            thin_hrule(ui, palette);

            // Folder metadata line when a My Sketches folder is set
            if let Some(dir) = my_sketches_dir {
                egui::Frame::NONE
                    .inner_margin(Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let dir_label = dir
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| dir.display().to_string());
                            ui.label(RichText::new(format!("dir: {dir_label}")).color(palette.muted).small())
                                .on_hover_text(dir.display().to_string());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(egui::Button::new(RichText::new("[f]").small()).frame(false))
                                        .on_hover_text("Change My Sketches folder (f)")
                                        .clicked()
                                    {
                                        action = Some(SidebarAction::PickMySketchesFolder);
                                    }
                                    if ui
                                        .add(egui::Button::new(RichText::new("[r]").small()).frame(false))
                                        .on_hover_text("Refresh folder (r)")
                                        .clicked()
                                    {
                                        action = Some(SidebarAction::RefreshMySketches);
                                    }
                                },
                            );
                        });
                    });
                thin_hrule(ui, palette);
            }

            ScrollArea::vertical()
                .id_salt("hipparchia_explorer_tree")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Frame::NONE
                        .inner_margin(Margin::symmetric(4, 4))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;

                            for (idx, row) in rows.iter().enumerate() {
                                let is_cursor = focused && idx == state.cursor;
                                let is_active = match row {
                                    TreeRow::UserFile { path, .. } => matches!(
                                        active,
                                        ActiveSidebarItem::UserFile(cur) if cur == path.as_path()
                                    ),
                                    TreeRow::Example { ex, .. } => matches!(
                                        active,
                                        ActiveSidebarItem::Example(id) if id == ex.id
                                    ),
                                    _ => false,
                                };

                                let (row_bg, row_fg) = if is_cursor {
                                    (palette.fg, palette.bg)
                                } else if is_active {
                                    (palette.surface, palette.fg)
                                } else {
                                    (palette.bg, palette.fg)
                                };

                                let frame_resp = egui::Frame::NONE
                                    .fill(row_bg)
                                    .inner_margin(Margin::symmetric(4, 1))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            match row {
                                                TreeRow::SectionHeader {
                                                    section,
                                                    label,
                                                    expanded,
                                                } => {
                                                    let marker = if *expanded { "[-]" } else { "[+]" };
                                                    let text = format!("{marker} {label}");
                                                    let resp = ui.add(
                                                        egui::Label::new(
                                                            RichText::new(text).color(row_fg),
                                                        )
                                                        .sense(Sense::click()),
                                                    );
                                                    if resp.clicked() {
                                                        state.cursor = idx;
                                                        toggle_section(state, *section);
                                                        if action.is_none() {
                                                            action = Some(SidebarAction::FocusExplorer);
                                                        }
                                                    }
                                                }
                                                TreeRow::PickFolderAction => {
                                                    let resp = ui.add(
                                                        egui::Label::new(
                                                            RichText::new("└─ [Choose Folder...]")
                                                                .color(if is_cursor {
                                                                    row_fg
                                                                } else {
                                                                    palette.muted
                                                                }),
                                                        )
                                                        .sense(Sense::click()),
                                                    );
                                                    if resp.clicked() {
                                                        state.cursor = idx;
                                                        action = Some(
                                                            SidebarAction::PickMySketchesFolder,
                                                        );
                                                    }
                                                }
                                                TreeRow::UserFile {
                                                    path,
                                                    name,
                                                    is_last,
                                                } => {
                                                    let branch = if *is_last { "└─" } else { "├─" };
                                                    let mark = if is_active { "*" } else { " " };
                                                    let resp = ui
                                                        .add(
                                                            egui::Label::new(
                                                                RichText::new(format!(
                                                                    "{branch}{mark}{name}"
                                                                ))
                                                                .color(row_fg),
                                                            )
                                                            .sense(Sense::click()),
                                                        )
                                                        .on_hover_text(path.display().to_string());
                                                    if resp.clicked() {
                                                        state.cursor = idx;
                                                        action = Some(
                                                            SidebarAction::OpenUserSketch(
                                                                path.clone(),
                                                            ),
                                                        );
                                                    }
                                                }
                                                TreeRow::Template { tpl, is_last } => {
                                                    let branch = if *is_last { "└─" } else { "├─" };
                                                    let resp = ui
                                                        .add(
                                                            egui::Label::new(
                                                                RichText::new(format!(
                                                                    "{branch} {}",
                                                                    tpl.title
                                                                ))
                                                                .color(row_fg),
                                                            )
                                                            .sense(Sense::click()),
                                                        )
                                                        .on_hover_text(tpl.description);
                                                    if resp.clicked() {
                                                        state.cursor = idx;
                                                        action = Some(
                                                            SidebarAction::CreateFromTemplate(tpl),
                                                        );
                                                    }
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if ui
                                                                .add(
                                                                    egui::Button::new(
                                                                        RichText::new("[new]")
                                                                            .color(if is_cursor {
                                                                                row_fg
                                                                            } else {
                                                                                palette.muted
                                                                            })
                                                                            .small(),
                                                                    )
                                                                    .frame(false),
                                                                )
                                                                .clicked()
                                                            {
                                                                state.cursor = idx;
                                                                action = Some(
                                                                    SidebarAction::CreateFromTemplate(
                                                                        tpl,
                                                                    ),
                                                                );
                                                            }
                                                        },
                                                    );
                                                }
                                                TreeRow::Example { ex, is_last } => {
                                                    let branch = if *is_last { "└─" } else { "├─" };
                                                    let mark = if is_active { "*" } else { " " };
                                                    let img_tag = if ex.assets.is_empty() {
                                                        ""
                                                    } else {
                                                        " [img]"
                                                    };
                                                    let resp = ui.add(
                                                        egui::Label::new(
                                                            RichText::new(format!(
                                                                "{branch}{mark}{}{img_tag}",
                                                                ex.id
                                                            ))
                                                            .color(row_fg),
                                                        )
                                                        .sense(Sense::click()),
                                                    );
                                                    if resp.clicked() {
                                                        state.cursor = idx;
                                                        action =
                                                            Some(SidebarAction::OpenExample(ex));
                                                    }
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if ui
                                                                .add(
                                                                    egui::Button::new(
                                                                        RichText::new("[dup]")
                                                                            .color(if is_cursor {
                                                                                row_fg
                                                                            } else {
                                                                                palette.muted
                                                                            })
                                                                            .small(),
                                                                    )
                                                                    .frame(false),
                                                                )
                                                                .on_hover_text(
                                                                    "Duplicate into My Sketches (d)",
                                                                )
                                                                .clicked()
                                                            {
                                                                state.cursor = idx;
                                                                action = Some(
                                                                    SidebarAction::DuplicateExample(
                                                                        ex,
                                                                    ),
                                                                );
                                                            }
                                                        },
                                                    );
                                                }
                                            }
                                        });
                                    });

                                if scroll_to_cursor && is_cursor {
                                    frame_resp.response.scroll_to_me(Some(egui::Align::Center));
                                }
                            }
                        });
                });
        });

    action
}

fn toggle_section(state: &mut ExplorerState, section: SectionKind) {
    match section {
        SectionKind::MySketches => state.my_open = !state.my_open,
        SectionKind::Templates => state.templates_open = !state.templates_open,
        SectionKind::Examples => state.examples_open = !state.examples_open,
    }
}

fn build_tree_rows(
    state: &ExplorerState,
    my_sketches_dir: Option<&Path>,
    user_sketches: &[PathBuf],
    query: &str,
) -> Vec<TreeRow> {
    let mut rows = Vec::new();

    // 1. My Sketches
    let filtered_user: Vec<&PathBuf> = user_sketches
        .iter()
        .filter(|p| {
            query.is_empty()
                || p.file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                    .is_some_and(|n| n.contains(query))
        })
        .collect();
    rows.push(TreeRow::SectionHeader {
        section: SectionKind::MySketches,
        label: match my_sketches_dir {
            Some(_) => format!("MY SKETCHES ({})", filtered_user.len()),
            None => "MY SKETCHES".to_string(),
        },
        expanded: state.my_open,
    });
    if state.my_open {
        if my_sketches_dir.is_none() {
            rows.push(TreeRow::PickFolderAction);
        } else {
            let count = filtered_user.len();
            for (idx, path) in filtered_user.into_iter().enumerate() {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                rows.push(TreeRow::UserFile {
                    path: path.clone(),
                    name,
                    is_last: idx + 1 == count,
                });
            }
        }
    }

    // 2. Templates (5 boilerplates)
    let matching_tpls: Vec<&'static BundledTemplate> = BUNDLED_TEMPLATES
        .iter()
        .filter(|t| {
            query.is_empty()
                || t.title.to_ascii_lowercase().contains(query)
                || t.id.contains(query)
                || t.description.to_ascii_lowercase().contains(query)
        })
        .collect();
    rows.push(TreeRow::SectionHeader {
        section: SectionKind::Templates,
        label: format!("TEMPLATES ({})", matching_tpls.len()),
        expanded: state.templates_open,
    });
    if state.templates_open {
        let count = matching_tpls.len();
        for (idx, tpl) in matching_tpls.into_iter().enumerate() {
            rows.push(TreeRow::Template {
                tpl,
                is_last: idx + 1 == count,
            });
        }
    }

    // 3. Examples (bundled framework examples, read-only)
    let matching_examples: Vec<&'static BundledExample> = BUNDLED_EXAMPLES
        .iter()
        .filter(|ex| query.is_empty() || ex.id.to_ascii_lowercase().contains(query))
        .collect();
    rows.push(TreeRow::SectionHeader {
        section: SectionKind::Examples,
        label: format!("EXAMPLES ({})", matching_examples.len()),
        expanded: state.examples_open,
    });
    if state.examples_open {
        let count = matching_examples.len();
        for (idx, ex) in matching_examples.into_iter().enumerate() {
            rows.push(TreeRow::Example {
                ex,
                is_last: idx + 1 == count,
            });
        }
    }

    rows
}
