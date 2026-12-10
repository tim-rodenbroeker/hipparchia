//! GIF export plugin & monochrome preview overlay with 128 KB budget indicator.

use crate::plugin::{CommandSpec, EditorPlugin, KeybindingSpec, PaneSlot, PaneSpec, PluginRegistry};
use crate::runner::SketchRunner;
use crate::theme::{thin_hrule, MonoPalette};
use eframe::egui::{
    self, ColorImage, Margin, RichText, Stroke, TextureHandle, TextureOptions, Vec2,
};
use image::codecs::gif::GifDecoder;
use image::AnimationDecoder;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Hipparchia's 128 KB GIF file-size budget (131,072 bytes).
pub const GIF_BUDGET_BYTES: usize = 128 * 1024;

/// Default fallback FPS when a sketch does not call `save_gif` / `save_gif_to`.
pub const DEFAULT_EXPORT_FPS: u16 = 15;

/// Default fallback frame count when a sketch sets neither `save_gif` nor `dur`.
pub const DEFAULT_EXPORT_FRAMES: u64 = 60;

const GIF_PREVIEW_TEXTURE_OPTIONS: TextureOptions = TextureOptions::NEAREST;

/// Built-in plugin providing GIF export and the 128 KB budget preview overlay.
pub struct GifExportPlugin;

impl EditorPlugin for GifExportPlugin {
    fn id(&self) -> &'static str {
        "gif-export"
    }

    fn name(&self) -> &'static str {
        "GIF Export & Budget Preview"
    }

    fn register(&self, reg: &mut PluginRegistry) {
        reg.add_pane(PaneSpec {
            id: "gif_preview",
            title: "GIF EXPORT PREVIEW",
            slot: PaneSlot::Overlay,
            plugin_id: self.id(),
        });
        reg.add_command(CommandSpec {
            name: "export-gif",
            aliases: &[],
            usage: "Export animated GIF",
            description: "Export sketch from frame 1 once and preview size against 128 KB budget",
            plugin_id: self.id(),
        });
        reg.add_keybinding(KeybindingSpec {
            keys: "Ctrl/Cmd+E",
            context: "Global",
            description: "Export GIF (save dialog + preview)",
            plugin_id: self.id(),
        });
    }
}

/// Single decoded RGBA frame from an exported GIF.
#[derive(Debug, Clone)]
pub struct DecodedGifFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub delay: Duration,
}

/// Decoded exported GIF ready for reactive frame-timed preview and budget inspection.
pub struct ExportedGifPreview {
    pub path: PathBuf,
    pub file_size: usize,
    pub width: u32,
    pub height: u32,
    pub fps: u16,
    pub frames: Vec<DecodedGifFrame>,
    pub current_frame: usize,
    pub last_advance_secs: Option<f64>,
    pub playing: bool,
    pub texture: Option<TextureHandle>,
}

/// Background export completion message.
pub enum GifExportEvent {
    Succeeded(Box<ExportedGifPreview>),
    Failed(String),
}

/// Returns `true` when `file_size` is within Hipparchia's 128 KB budget.
pub fn is_within_budget(file_size: usize) -> bool {
    file_size <= GIF_BUDGET_BYTES
}

/// Formats a byte count in kilobytes (KiB) with one decimal place.
pub fn format_kb(bytes: usize) -> String {
    format!("{:.1} KB", bytes as f64 / 1024.0)
}

/// Runs `SketchRunner::export_gif` on a fresh runner instance (unaffected by
/// preview loop state), reads the written GIF back from disk, and decodes its
/// frames for preview.
pub fn export_gif_to_file(
    wasm_bytes: &[u8],
    assets_dir: &Path,
    output_path: &Path,
    fps: u16,
    frames: u64,
) -> Result<ExportedGifPreview, String> {
    let fps = fps.max(1);
    let frames = frames.max(1);

    let mut runner = SketchRunner::new(wasm_bytes, assets_dir).map_err(|e| e.to_string())?;
    runner
        .export_gif(output_path, fps, frames)
        .map_err(|e| e.to_string())?;

    let bytes = fs::read(output_path)
        .map_err(|e| format!("Failed to read exported GIF {}: {e}", output_path.display()))?;
    let file_size = bytes.len();
    let (width, height, decoded_frames) = decode_gif_bytes(&bytes)?;

    Ok(ExportedGifPreview {
        path: output_path.to_path_buf(),
        file_size,
        width,
        height,
        fps,
        frames: decoded_frames,
        current_frame: 0,
        last_advance_secs: None,
        playing: true,
        texture: None,
    })
}

/// Decodes all animation frames and delays from raw GIF file bytes.
pub fn decode_gif_bytes(bytes: &[u8]) -> Result<(u32, u32, Vec<DecodedGifFrame>), String> {
    let decoder = GifDecoder::new(Cursor::new(bytes))
        .map_err(|e| format!("Failed to decode exported GIF: {e}"))?;
    let raw_frames = decoder
        .into_frames()
        .collect_frames()
        .map_err(|e| format!("Failed to decode GIF frames: {e}"))?;

    if raw_frames.is_empty() {
        return Err("Exported GIF contains 0 frames".to_string());
    }

    let mut width = 0u32;
    let mut height = 0u32;
    let mut frames = Vec::with_capacity(raw_frames.len());
    for frame in raw_frames {
        let (numer, denom) = frame.delay().numer_denom_ms();
        let delay_ms = if denom == 0 {
            66
        } else {
            (u64::from(numer) / u64::from(denom)).max(10)
        };
        let buf = frame.into_buffer();
        width = buf.width();
        height = buf.height();
        frames.push(DecodedGifFrame {
            width,
            height,
            rgba: buf.into_raw(),
            delay: Duration::from_millis(delay_ms),
        });
    }

    Ok((width, height, frames))
}

impl ExportedGifPreview {
    fn tick(&mut self, ctx: &egui::Context, window_active: bool) {
        if self.frames.is_empty() {
            return;
        }
        if self.texture.is_none() {
            self.upload_current_frame(ctx);
        }
        // Permacomputing reactive mode: never repaint when paused or unfocused.
        if !self.playing || !window_active || self.frames.len() <= 1 {
            self.last_advance_secs = None;
            return;
        }
        let now = ctx.input(|i| i.time);
        let last = *self.last_advance_secs.get_or_insert(now);
        let delay = self.frames[self.current_frame].delay.as_secs_f64();
        let elapsed = (now - last).max(0.0);
        if elapsed >= delay {
            self.current_frame = (self.current_frame + 1) % self.frames.len();
            self.last_advance_secs = Some(now);
            self.upload_current_frame(ctx);
        }
        let next_delay = self.frames[self.current_frame].delay.as_secs_f64();
        let next_elapsed = (now - self.last_advance_secs.unwrap_or(now)).max(0.0);
        let remaining = (next_delay - next_elapsed).max(0.01);
        ctx.request_repaint_after(Duration::from_secs_f64(remaining));
    }

    fn upload_current_frame(&mut self, ctx: &egui::Context) {
        let Some(frame) = self.frames.get(self.current_frame) else {
            return;
        };
        let image = ColorImage::from_rgba_unmultiplied(
            [frame.width as usize, frame.height as usize],
            &frame.rgba,
        );
        match &mut self.texture {
            Some(tex) => tex.set(image, GIF_PREVIEW_TEXTURE_OPTIONS),
            None => {
                self.texture = Some(ctx.load_texture(
                    "hipparchia-gif-export-preview",
                    image,
                    GIF_PREVIEW_TEXTURE_OPTIONS,
                ));
            }
        }
    }
}

/// Renders the sharp monochrome GIF export preview overlay showing the real
/// exported GIF pixels and its file size against the 128 KB budget (green under, red over).
pub fn show_gif_preview_window(
    ctx: &egui::Context,
    preview: &mut ExportedGifPreview,
    open: &mut bool,
    window_active: bool,
    palette: MonoPalette,
) {
    if !*open {
        return;
    }
    preview.tick(ctx, window_active);

    let under_budget = is_within_budget(preview.file_size);
    let budget_color = MonoPalette::gif_budget_color(under_budget, palette.dark_mode);
    let ratio = (preview.file_size as f32) / (GIF_BUDGET_BYTES as f32);
    let pct = ratio * 100.0;

    let frame = egui::Frame::NONE
        .fill(palette.bg)
        .stroke(palette.strong_rule())
        .inner_margin(Margin::same(8));

    let mut close_clicked = false;
    egui::Window::new("GIF EXPORT PREVIEW")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(frame)
        .default_width(380.0)
        .default_pos(ctx.content_rect().center() - Vec2::new(190.0, 210.0))
        .show(ctx, |ui| {
            // Sharp inverted monochrome header bar
            egui::Frame::NONE
                .fill(palette.fg)
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("[GIF EXPORT PREVIEW]").color(palette.bg));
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

            // File size vs 128 KB budget (green under, red over)
            ui.horizontal(|ui| {
                ui.label(RichText::new("SIZE:").color(palette.muted));
                let status = if under_budget { "OK" } else { "OVER BUDGET" };
                ui.colored_label(
                    budget_color,
                    RichText::new(format!(
                        "{} / 128.0 KB ({:.0}%) [{status}]",
                        format_kb(preview.file_size),
                        pct
                    )),
                );
            });

            // Flat 1px-bordered monochrome/budget bar (zero rounding)
            let (bar_rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width().max(120.0), 8.0),
                egui::Sense::hover(),
            );
            let painter = ui.painter();
            painter.rect_filled(bar_rect, 0.0, palette.surface);
            let fill_w = bar_rect.width() * ratio.clamp(0.0, 1.0);
            let fill_rect =
                egui::Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height()));
            painter.rect_filled(fill_rect, 0.0, budget_color);
            painter.rect_stroke(bar_rect, 0.0, palette.rule(), egui::StrokeKind::Inside);

            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "{}x{} | {} frames | {} fps | {} bytes",
                    preview.width,
                    preview.height,
                    preview.frames.len(),
                    preview.fps,
                    preview.file_size
                ))
                .color(palette.muted)
                .small(),
            );
            ui.label(
                RichText::new(preview.path.display().to_string())
                    .color(palette.muted)
                    .small(),
            );

            ui.add_space(4.0);
            thin_hrule(ui, palette);
            ui.add_space(6.0);

            // Real-pixel exported GIF preview framed with a 1px rule
            ui.vertical_centered(|ui| {
                if let Some(tex) = &preview.texture {
                    let scale = if preview.width > 0 && preview.height > 0 {
                        (256.0 / preview.width.max(preview.height) as f32).clamp(1.0, 4.0)
                    } else {
                        2.0
                    };
                    let size = Vec2::new(preview.width as f32 * scale, preview.height as f32 * scale);
                    egui::Frame::NONE
                        .stroke(Stroke::new(1.0, palette.fg))
                        .show(ui, |ui| {
                            ui.add(egui::Image::new((tex.id(), size)));
                        });
                }
            });

            ui.add_space(6.0);
            thin_hrule(ui, palette);
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                let toggle_label = if preview.playing { "[PAUSE]" } else { "[PLAY]" };
                if ui.button(toggle_label).clicked() {
                    preview.playing = !preview.playing;
                    preview.last_advance_secs = None;
                }
                if ui.button("[RESTART]").clicked() {
                    preview.current_frame = 0;
                    preview.last_advance_secs = None;
                    preview.upload_current_frame(ctx);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "FRAME {}/{}",
                            preview.current_frame + 1,
                            preview.frames.len()
                        ))
                        .color(palette.muted),
                    );
                });
            });
        });

    if close_clicked {
        *open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::{compile_sketch, CompilerConfig};
    use crate::library::find_bundled_example;
    use crate::toolchain::{ToolchainResolver, ToolchainStatus};

    #[test]
    fn budget_helpers_classify_128kb_boundary() {
        assert!(is_within_budget(0));
        assert!(is_within_budget(128 * 1024));
        assert!(!is_within_budget(128 * 1024 + 1));
        assert_eq!(format_kb(64 * 1024), "64.0 KB");
        assert_eq!(format_kb(128 * 1024), "128.0 KB");
    }

    #[test]
    fn export_gif_to_file_records_exact_frames_and_decodes_preview() {
        let toolchain = match ToolchainResolver::default().resolve() {
            ToolchainStatus::Ready(tc) => tc,
            other => panic!("expected wasm32 toolchain ready, got {other:?}"),
        };

        let temp = tempfile::tempdir().expect("tempdir");
        let ref_dur = find_bundled_example("ref_dur").expect("ref_dur example");
        let sketch_path = temp.path().join("ref_dur.rs");
        fs::write(&sketch_path, ref_dur.source).expect("write sketch");

        let config = CompilerConfig {
            cache_root: temp.path().join("cache"),
            ..CompilerConfig::default()
        };
        let compiled = compile_sketch(&toolchain, &config, &sketch_path).expect("compile ref_dur");

        let gif_path = temp.path().join("ref_dur.gif");
        // ref_dur calls dur(20) and save_gif(15, 100, EveryFrame) -> must stop at 20 frames.
        let preview =
            export_gif_to_file(&compiled.wasm_bytes, temp.path(), &gif_path, 15, 100)
                .expect("export gif");

        assert!(gif_path.is_file());
        assert_eq!(preview.width, 128);
        assert_eq!(preview.height, 128);
        assert_eq!(preview.frames.len(), 20);
        assert!(preview.file_size > 0);
        assert!(is_within_budget(preview.file_size));
    }

    #[test]
    fn gif_preview_texture_options_use_nearest_filtering() {
        assert_eq!(
            GIF_PREVIEW_TEXTURE_OPTIONS.magnification,
            egui::TextureFilter::Nearest
        );
        assert_eq!(
            GIF_PREVIEW_TEXTURE_OPTIONS.minification,
            egui::TextureFilter::Nearest
        );
        assert_eq!(GIF_PREVIEW_TEXTURE_OPTIONS.mipmap_mode, None);
    }
}
