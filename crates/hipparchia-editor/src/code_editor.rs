//! Terminal-aesthetic monochrome code editor pane with line numbers,
//! vim-style `~` empty-line tildes, and inline gutter error/warning markers.
//!
//! Uses ordinary editing (standard cursor, selection, copy/paste, Cmd/Ctrl
//! shortcuts) with zero desktop-only APIs so it builds cleanly for web.

use crate::autocomplete::{
    lookup_doc_at_cursor, point_anchor_rect, show_completion_popup, show_doc_popup,
    AutocompleteState,
};
use crate::diagnostics::{CompilerDiagnostic, DiagnosticSeverity};
use crate::syntax::{char_index_to_line_col, line_col_to_char_index, RustSyntaxHighlighter};
use crate::theme::{MonoPalette, FONT_SIZE};
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    Align, Align2, FontId, Key, Margin, Modifiers, Pos2, Rect, RichText, ScrollArea, Sense,
    TextEdit, Vec2,
};

const EDITOR_ID_SALT: &str = "hipparchia_code_text_edit";

/// Outcome returned by [`show_code_editor`] for the current frame.
#[derive(Debug, Default)]
pub struct CodeEditorResult {
    /// True if editable sketch text was modified this frame.
    pub changed: bool,
    /// True if a pending jump-to-line request was fulfilled this frame.
    pub jump_applied: bool,
    /// True if the code editor currently has keyboard focus.
    pub has_focus: bool,
    /// Current 1-based `(line, col)` cursor position when available.
    pub cursor_line_col: Option<(usize, usize)>,
}

/// Renders the monochrome terminal-style code editor with:
/// - Line-number gutter and `[E]` / `[W]` text markers (hover for full diagnostic)
/// - Vim-style `~` markers on empty lines below end-of-buffer
/// - Crisp 1px vertical separator rule
/// - Nine-color or grayscale Rust syntax highlighting (dark & light themes) and inline span underlines
/// - Jump-to-line cursor placement & centering
#[allow(clippy::too_many_arguments)]
pub fn show_code_editor(
    ui: &mut egui::Ui,
    code: &mut String,
    read_only: bool,
    syntax_enabled: bool,
    diagnostics: &[CompilerDiagnostic],
    highlighter: &mut RustSyntaxHighlighter,
    autocomplete: &mut AutocompleteState,
    palette: MonoPalette,
    pending_jump: Option<(usize, usize)>,
    highlighted_line: Option<usize>,
    request_focus: bool,
) -> CodeEditorResult {
    let mut result = CodeEditorResult::default();
    let line_count = code.lines().count().max(1);
    let digits = line_count.to_string().len().max(2);
    // Reserve space for "[E]"/"[W]" text tag + right-aligned line number + padding.
    let gutter_width = (26.0 + digits as f32 * 8.0 + 10.0).max(58.0);
    let min_editor_height = ui.available_height().max(160.0);

    ScrollArea::vertical()
        .id_salt("hipparchia_code_scroll_v")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let outer_top = ui.cursor().top();
            let outer_left = ui.cursor().left();

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                // Reserve gutter width; painted after TextEdit so row Y matches galley exactly.
                let (gutter_placeholder, _) =
                    ui.allocate_exact_size(Vec2::new(gutter_width, 1.0), Sense::hover());

                let mut layouter =
                    |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap_width: f32| {
                        let job = highlighter.layout_job(
                            buf.as_str(),
                            diagnostics,
                            palette,
                            syntax_enabled,
                            highlighted_line,
                            FONT_SIZE,
                        );
                        ui.fonts_mut(|f| f.layout_job(job))
                    };

                let editor_id = ui.make_persistent_id(EDITOR_ID_SALT);
                if request_focus {
                    ui.ctx().memory_mut(|m| m.request_focus(editor_id));
                }

                // Intercept completion / doc-lookup keys BEFORE TextEdit consumes them.
                // Never intercept Tab/Enter when the completion popup is closed.
                let mut accepted_this_frame = false;
                let editor_currently_focused = ui.ctx().memory(|m| m.has_focus(editor_id));
                let saved_cursor_char: Option<usize> = TextEdit::load_state(ui.ctx(), editor_id)
                    .and_then(|s| s.cursor.char_range())
                    .map(|r| r.primary.index.into());

                if editor_currently_focused {
                    // F2: toggle doc lookup at cursor (works even in read-only examples)
                    if ui
                        .ctx()
                        .input_mut(|i| i.consume_key(Modifiers::NONE, Key::F2))
                    {
                        if let Some(cur) = saved_cursor_char {
                            autocomplete.toggle_doc_popup(code, cur);
                        }
                    }

                    if !read_only {
                        // Ctrl+Space: manual trigger (avoid Cmd+Space Spotlight on macOS)
                        let ctrl_space = ui.ctx().input_mut(|i| {
                            if i.modifiers.ctrl && !i.modifiers.mac_cmd && !i.modifiers.alt {
                                i.consume_key(Modifiers::CTRL, Key::Space)
                            } else {
                                false
                            }
                        });
                        if ctrl_space {
                            if let Some(cur) = saved_cursor_char {
                                autocomplete.trigger_manual(code, cur);
                            }
                        }

                        if autocomplete.is_open() {
                            if ui
                                .ctx()
                                .input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown))
                            {
                                autocomplete.select_next();
                            }
                            if ui
                                .ctx()
                                .input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp))
                            {
                                autocomplete.select_prev();
                            }
                            let accept_key = ui.ctx().input_mut(|i| {
                                let no_mods =
                                    !i.modifiers.command && !i.modifiers.ctrl && !i.modifiers.alt;
                                no_mods
                                    && (i.consume_key(Modifiers::NONE, Key::Tab)
                                        || i.consume_key(Modifiers::NONE, Key::Enter))
                            });
                            if accept_key {
                                if let Some(new_cursor) = autocomplete.accept(code, None) {
                                    accepted_this_frame = true;
                                    result.changed = true;
                                    if let Some(mut st) = TextEdit::load_state(ui.ctx(), editor_id)
                                    {
                                        st.cursor.set_char_range(Some(CCursorRange::one(
                                            CCursor::new(new_cursor),
                                        )));
                                        st.store(ui.ctx(), editor_id);
                                    }
                                }
                            } else if ui
                                .ctx()
                                .input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
                            {
                                autocomplete.close();
                            }
                        } else if autocomplete.doc_popup.is_some()
                            && ui
                                .ctx()
                                .input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
                        {
                            autocomplete.close_doc_popup();
                        }
                    } else if autocomplete.doc_popup.is_some()
                        && ui
                            .ctx()
                            .input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
                    {
                        autocomplete.close_doc_popup();
                    }
                }

                let text_output = ScrollArea::horizontal()
                    .id_salt("hipparchia_code_scroll_h")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let available_w = ui.available_width().max(200.0);
                        if read_only {
                            let mut read_only_view = code.as_str();
                            TextEdit::multiline(&mut read_only_view)
                                .id(editor_id)
                                .font(FontId::monospace(FONT_SIZE))
                                .desired_width(f32::INFINITY)
                                .min_size(Vec2::new(available_w, min_editor_height))
                                .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(8, 4)))
                                .layouter(&mut layouter)
                                .show(ui)
                        } else {
                            TextEdit::multiline(code)
                                .id(editor_id)
                                .font(FontId::monospace(FONT_SIZE))
                                .desired_width(f32::INFINITY)
                                .min_size(Vec2::new(available_w, min_editor_height))
                                .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(8, 4)))
                                .lock_focus(true)
                                .layouter(&mut layouter)
                                .show(ui)
                        }
                    })
                    .inner;

                result.has_focus = text_output.response.has_focus();
                if !read_only && text_output.response.changed() {
                    result.changed = true;
                }
                if let Some(range) = text_output.cursor_range {
                    let cur_char: usize = range.primary.index.into();
                    result.cursor_line_col = Some(char_index_to_line_col(code, cur_char));
                    if !read_only && !accepted_this_frame {
                        if text_output.response.changed() {
                            autocomplete.update_on_edit(code, cur_char);
                        } else {
                            autocomplete.sync_cursor_moved(cur_char);
                        }
                    } else if read_only {
                        autocomplete.close();
                        autocomplete.sync_cursor_moved(cur_char);
                    }
                }

                // Render monochrome completion popup anchored to the caret
                if autocomplete.is_open() {
                    let anchor = text_output
                        .cursor_range
                        .map(|r| {
                            text_output
                                .galley
                                .pos_from_cursor(r.primary)
                                .translate(text_output.galley_pos.to_vec2())
                        })
                        .unwrap_or_else(|| {
                            Rect::from_min_size(text_output.galley_pos, Vec2::new(1.0, 16.0))
                        });
                    let popup_id = ui.make_persistent_id("hipparchia_completion_popup");
                    if let Some(clicked) =
                        show_completion_popup(ui.ctx(), popup_id, autocomplete, anchor, palette)
                    {
                        if let Some(new_cursor) = autocomplete.accept(code, Some(clicked)) {
                            result.changed = true;
                            let mut st = text_output.state.clone();
                            st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(
                                new_cursor,
                            ))));
                            st.store(ui.ctx(), editor_id);
                            ui.ctx().memory_mut(|m| m.request_focus(editor_id));
                            result.cursor_line_col =
                                Some(char_index_to_line_col(code, new_cursor));
                        }
                    } else if !text_output.response.has_focus() && !editor_currently_focused {
                        autocomplete.close();
                    }
                } else if let Some((doc_item, _)) = autocomplete.doc_popup.clone() {
                    let anchor = text_output
                        .cursor_range
                        .map(|r| {
                            text_output
                                .galley
                                .pos_from_cursor(r.primary)
                                .translate(text_output.galley_pos.to_vec2())
                        })
                        .unwrap_or_else(|| {
                            Rect::from_min_size(text_output.galley_pos, Vec2::new(1.0, 16.0))
                        });
                    let doc_id = ui.make_persistent_id("hipparchia_f2_doc_popup");
                    show_doc_popup(ui.ctx(), doc_id, &doc_item, anchor, palette);
                } else if text_output.response.hovered() {
                    // Hover doc lookup from the Phase 1 catalogue
                    if let Some(hover_pos) = ui.ctx().input(|i| i.pointer.hover_pos()) {
                        let rel = hover_pos - text_output.galley_pos;
                        let hover_cursor = text_output.galley.cursor_from_pos(rel);
                        let hover_idx: usize = hover_cursor.index.into();
                        if let Some(item) = lookup_doc_at_cursor(code, hover_idx) {
                            let hover_id = ui.make_persistent_id("hipparchia_hover_doc_popup");
                            show_doc_popup(
                                ui.ctx(),
                                hover_id,
                                &item,
                                point_anchor_rect(hover_pos),
                                palette,
                            );
                        }
                    }
                }

                let gutter_bottom = text_output
                    .response
                    .rect
                    .bottom()
                    .max(outer_top + min_editor_height);
                let gutter_rect = Rect::from_min_max(
                    Pos2::new(outer_left.min(gutter_placeholder.left()), outer_top),
                    Pos2::new(outer_left + gutter_width, gutter_bottom),
                );

                let painter = ui.painter();
                painter.rect_filled(gutter_rect, 0.0, palette.bg);
                painter.line_segment(
                    [
                        Pos2::new(gutter_rect.right() - 0.5, gutter_rect.top()),
                        Pos2::new(gutter_rect.right() - 0.5, gutter_rect.bottom()),
                    ],
                    palette.rule(),
                );

                let mut clicked_line: Option<usize> = None;
                let clip_rect = ui.clip_rect();
                let num_font = FontId::monospace(FONT_SIZE);
                let mut last_row_bottom = text_output.galley_pos.y;
                let mut row_height = ui.text_style_height(&egui::TextStyle::Monospace).max(16.0);

                for (row_idx, placed_row) in text_output.galley.rows.iter().enumerate() {
                    let line_no = row_idx + 1;
                    let row_rect = placed_row.rect();
                    let min_y = text_output.galley_pos.y + row_rect.min.y;
                    let max_y = text_output.galley_pos.y + row_rect.max.y;
                    row_height = (max_y - min_y).max(14.0);
                    last_row_bottom = max_y;

                    if max_y < clip_rect.top() - 40.0 || min_y > clip_rect.bottom() + 40.0 {
                        continue;
                    }

                    let row_gutter_rect = Rect::from_min_max(
                        Pos2::new(gutter_rect.left(), min_y),
                        Pos2::new(gutter_rect.right() - 1.0, max_y),
                    );

                    let line_diags: Vec<&CompilerDiagnostic> = diagnostics
                        .iter()
                        .filter(|d| line_no >= d.line_start && line_no <= d.line_end)
                        .collect();
                    let worst_sev = line_diags.iter().map(|d| d.severity).min();

                    // Invert gutter cell on errors, surface tint on warnings / jump target.
                    let (row_bg, num_fg, tag_text) = match worst_sev {
                        Some(DiagnosticSeverity::Error) => (palette.fg, palette.bg, Some("E")),
                        Some(DiagnosticSeverity::Warning) => {
                            (palette.surface, palette.fg, Some("W"))
                        }
                        _ if highlighted_line == Some(line_no) => {
                            (palette.surface, palette.fg, None)
                        }
                        _ => (palette.bg, palette.muted, None),
                    };

                    if row_bg != palette.bg {
                        painter.rect_filled(row_gutter_rect, 0.0, row_bg);
                    }

                    if let Some(tag) = tag_text {
                        painter.text(
                            Pos2::new(row_gutter_rect.left() + 5.0, row_gutter_rect.center().y),
                            Align2::LEFT_CENTER,
                            tag,
                            num_font.clone(),
                            num_fg,
                        );
                    }

                    painter.text(
                        Pos2::new(row_gutter_rect.right() - 6.0, row_gutter_rect.center().y),
                        Align2::RIGHT_CENTER,
                        line_no.to_string(),
                        num_font.clone(),
                        num_fg,
                    );

                    let row_resp = ui.interact(
                        row_gutter_rect,
                        ui.make_persistent_id(("hipparchia_gutter_line", line_no)),
                        Sense::hover().union(Sense::click()),
                    );
                    if row_resp.clicked() {
                        clicked_line = Some(line_no);
                    }
                    if !line_diags.is_empty() {
                        row_resp.on_hover_ui(|ui| {
                            ui.set_max_width(480.0);
                            for (i, diag) in line_diags.iter().enumerate() {
                                if i > 0 {
                                    crate::theme::thin_hrule(ui, palette);
                                }
                                let prefix = match diag.severity {
                                    DiagnosticSeverity::Error => "[ERR]",
                                    DiagnosticSeverity::Warning => "[WRN]",
                                    DiagnosticSeverity::Note => "[NOTE]",
                                    DiagnosticSeverity::Help => "[HELP]",
                                };
                                ui.label(
                                    RichText::new(format!(
                                        "{prefix} {}",
                                        diag.display_headline()
                                    ))
                                    .color(palette.fg),
                                );
                                if let Some(label) = &diag.label {
                                    if !label.is_empty() && label != &diag.message {
                                        ui.label(RichText::new(label).color(palette.fg));
                                    }
                                }
                                for note in &diag.notes {
                                    ui.label(RichText::new(note).color(palette.muted));
                                }
                            }
                        });
                    }
                }

                // Classic vim-style '~' tildes on empty terminal rows below end-of-buffer.
                let mut tilde_y = last_row_bottom;
                let max_tilde_y = gutter_rect.bottom().min(clip_rect.bottom() + row_height);
                while tilde_y + row_height * 0.5 < max_tilde_y {
                    if tilde_y + row_height >= clip_rect.top() {
                        painter.text(
                            Pos2::new(gutter_rect.right() - 6.0, tilde_y + row_height * 0.5),
                            Align2::RIGHT_CENTER,
                            "~",
                            num_font.clone(),
                            palette.muted,
                        );
                    }
                    tilde_y += row_height;
                }

                let jump_target = pending_jump.or_else(|| clicked_line.map(|line| (line, 1)));
                if let Some((target_line, target_col)) = jump_target {
                    let char_idx = line_col_to_char_index(code, target_line, target_col);
                    let mut state = text_output.state.clone();
                    state
                        .cursor
                        .set_char_range(Some(CCursorRange::one(CCursor::new(char_idx))));
                    state.store(ui.ctx(), text_output.response.id);
                    ui.ctx()
                        .memory_mut(|m| m.request_focus(text_output.response.id));

                    let row_idx = target_line
                        .saturating_sub(1)
                        .min(text_output.galley.rows.len().saturating_sub(1));
                    if let Some(row) = text_output.galley.rows.get(row_idx) {
                        let r = row.rect();
                        let target_rect = Rect::from_min_max(
                            Pos2::new(gutter_rect.left(), text_output.galley_pos.y + r.min.y),
                            Pos2::new(gutter_rect.right(), text_output.galley_pos.y + r.max.y),
                        );
                        ui.scroll_to_rect(target_rect, Some(Align::Center));
                    }
                    result.cursor_line_col = Some((target_line, target_col));
                    if pending_jump.is_some() {
                        result.jump_applied = true;
                    }
                }
            });
        });

    result
}
