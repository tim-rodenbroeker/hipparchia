use crate::code_editor::show_code_editor;
use crate::compiler::{BuildEvent, BuildWorker, CompilerConfig};
use crate::diagnostics::{CompilerDiagnostic, DiagnosticSeverity};
use crate::gif_export::{
    export_gif_to_file, format_kb, is_within_budget, show_gif_preview_window, ExportedGifPreview,
    GifExportEvent, GifExportPlugin, DEFAULT_EXPORT_FPS, DEFAULT_EXPORT_FRAMES,
};
use crate::help::show_help_overlay;
use crate::library::{
    create_sketch_from_template, duplicate_example_to_dir, list_user_sketches,
    materialize_bundled_assets, materialize_example_source, BundledExample, BundledTemplate,
    BUNDLED_TEMPLATES,
};
use crate::output_pane::{show_output_pane, OutputAction, OutputPaneState, OutputPlugin, OutputTab};
use crate::plugin::PluginRegistry;
use crate::runner::{SketchError, SketchRunner};
use crate::settings::EditorSettings;
use crate::sidebar::{
    show_explorer, ActiveSidebarItem, ExplorerPlugin, ExplorerState, SidebarAction,
};
use crate::starter::{ensure_default_sketch_file, DEFAULT_SKETCH_SOURCE};
use crate::syntax::{RustSyntaxHighlighter, SyntaxPlugin};
use crate::theme::{
    apply_theme, install_embedded_font, pane_header, thin_hrule, MonoPalette,
};
use crate::toolchain::{ToolchainResolver, ToolchainStatus};
use crate::watcher::{SketchWatcher, WatchEvent};
use eframe::egui::{
    self, ColorImage, DragValue, Key, KeyboardShortcut, Margin, Modifiers, RichText, Stroke,
    TextureHandle, TextureOptions, Vec2,
};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

const SAVE_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
const OPEN_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const NEW_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::N);
const EXPLORER_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::B);
const OUTPUT_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::J);
const EXPORT_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::E);
const PLAY_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::P);
const RESTART_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::R);
const LOOP_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::L);
const DUP_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::D);
const THEME_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::I);
const HELP_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Slash);
const SYNTAX_SHORTCUT: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::H);
const FOCUS_1_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num1);
const FOCUS_2_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num2);
const FOCUS_3_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num3);
const FOCUS_4_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num4);

const MAX_CONSOLE_LOGS: usize = 200;

/// Optional launch arguments for [`EditorApp`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    /// Initial sketch file to open on startup.
    pub initial_path: Option<PathBuf>,
    /// Optional GIF destination to export automatically once the initial sketch compiles.
    pub auto_export_gif: Option<PathBuf>,
}

impl LaunchOptions {
    /// Parses CLI arguments: `[<sketch.rs>] [--export-gif <out.gif>]`.
    pub fn from_args<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<std::ffi::OsString>,
    {
        let mut opts = Self::default();
        let mut iter = args.into_iter().skip(1);
        while let Some(arg) = iter.next() {
            let os: std::ffi::OsString = arg.into();
            if os == "--export-gif" {
                if let Some(out) = iter.next() {
                    opts.auto_export_gif = Some(PathBuf::from(out.into()));
                }
            } else if opts.initial_path.is_none() {
                opts.initial_path = Some(PathBuf::from(os));
            }
        }
        opts
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FocusedPane {
    Explorer,
    Code,
    Render,
    Output,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BuildUiState {
    Idle,
    Building,
    Ready { duration: Duration },
    Failed { summary: String, duration: Duration },
}

#[derive(Debug, Clone)]
enum DocumentSource {
    UserFile(PathBuf),
    ReadOnlyExample(&'static BundledExample),
}

struct ActiveSketch {
    runner: SketchRunner,
    wasm_bytes: Vec<u8>,
    assets_dir: PathBuf,
    texture: Option<TextureHandle>,
    canvas_width: u32,
    canvas_height: u32,
}

impl ActiveSketch {
    fn from_wasm(wasm_bytes: Vec<u8>, assets_dir: PathBuf) -> Result<Self, SketchError> {
        let mut runner = SketchRunner::new(&wasm_bytes, &assets_dir)?;
        runner.setup()?;
        runner.step()?;
        let frame = runner.frame();
        let canvas_width = frame.width;
        let canvas_height = frame.height;
        Ok(Self {
            runner,
            wasm_bytes,
            assets_dir,
            texture: None,
            canvas_width,
            canvas_height,
        })
    }

    fn restart(&mut self) -> Result<(), SketchError> {
        self.runner.reset()?;
        self.runner.setup()?;
        self.runner.step()?;
        let frame = self.runner.frame();
        self.canvas_width = frame.width;
        self.canvas_height = frame.height;
        Ok(())
    }

    fn sync_texture(&mut self, ctx: &egui::Context) {
        let frame = self.runner.frame();
        self.canvas_width = frame.width;
        self.canvas_height = frame.height;

        let expected_len = (frame.width as usize)
            .saturating_mul(frame.height as usize)
            .saturating_mul(4);
        if frame.width == 0 || frame.height == 0 || frame.rgba.len() != expected_len {
            return;
        }

        let image = ColorImage::from_rgba_unmultiplied(
            [frame.width as usize, frame.height as usize],
            frame.rgba,
        );
        match &mut self.texture {
            Some(tex) => tex.set(image, TextureOptions::NEAREST),
            None => {
                self.texture = Some(ctx.load_texture(
                    "hipparchia-live-canvas",
                    image,
                    TextureOptions::NEAREST,
                ));
            }
        }
    }
}

pub struct EditorApp {
    // Theme & plugin registry
    dark_mode: bool,
    palette: MonoPalette,
    plugins: PluginRegistry,
    focused_pane: FocusedPane,
    request_code_focus: bool,
    help_open: bool,

    // Document & library state
    document: Option<DocumentSource>,
    code: String,
    last_disk_contents: String,
    dirty: bool,
    pending_external_contents: Option<String>,
    io_error: Option<String>,
    cursor_line_col: (usize, usize),

    // Explorer & settings
    settings: EditorSettings,
    sidebar_open: bool,
    explorer_state: ExplorerState,
    user_sketches: Vec<PathBuf>,
    bundled_assets_dir: Option<PathBuf>,

    // Code editor syntax & inline diagnostics
    syntax_enabled: bool,
    highlighter: RustSyntaxHighlighter,
    diagnostics: Vec<CompilerDiagnostic>,
    pending_jump: Option<(usize, usize)>,
    highlighted_line: Option<usize>,

    // Toolchain & compiler
    toolchain_status: ToolchainStatus,
    compiler_config: CompilerConfig,
    build_worker: Option<BuildWorker>,
    build_tx: Sender<BuildEvent>,
    build_rx: Receiver<BuildEvent>,
    build_state: BuildUiState,
    compiler_output: String,
    sketch_logs: VecDeque<String>,
    latest_applied_build_id: u64,
    output_state: OutputPaneState,

    // File watcher
    watcher: Option<SketchWatcher>,
    watch_tx: Sender<WatchEvent>,
    watch_rx: Receiver<WatchEvent>,

    // Playback & host runner
    active_sketch: Option<ActiveSketch>,
    runtime_error: Option<String>,
    playing: bool,
    loop_playback: bool,
    paused_at_duration: bool,
    last_step_tick: Option<Instant>,
    accumulator: Duration,
    frame_timestamps: VecDeque<Instant>,

    // GIF export & preview
    export_fps: u16,
    export_frames: u64,
    gif_exporting: bool,
    gif_export_error: Option<String>,
    gif_tx: Sender<GifExportEvent>,
    gif_rx: Receiver<GifExportEvent>,
    gif_preview: Option<ExportedGifPreview>,
    gif_preview_open: bool,
    pending_auto_export_gif: Option<PathBuf>,
}

impl EditorApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_path: Option<PathBuf>) -> Self {
        Self::with_options(
            cc,
            LaunchOptions {
                initial_path,
                auto_export_gif: None,
            },
        )
    }

    pub fn with_options(cc: &eframe::CreationContext<'_>, options: LaunchOptions) -> Self {
        install_embedded_font(&cc.egui_ctx);

        let settings = EditorSettings::load();
        let dark_mode = settings
            .dark_mode
            .unwrap_or_else(|| cc.egui_ctx.global_style().visuals.dark_mode);
        let palette = apply_theme(&cc.egui_ctx, dark_mode);

        let mut plugins = PluginRegistry::default();
        plugins.register_plugin(&SyntaxPlugin);
        plugins.register_plugin(&ExplorerPlugin);
        plugins.register_plugin(&OutputPlugin);
        plugins.register_plugin(&GifExportPlugin);

        let (build_tx, build_rx) = mpsc::channel();
        let (watch_tx, watch_rx) = mpsc::channel();
        let (gif_tx, gif_rx) = mpsc::channel();

        let toolchain_status = ToolchainResolver::discover().resolve();
        let compiler_config = CompilerConfig::default();
        let bundled_assets_dir = materialize_bundled_assets(&compiler_config.cache_root).ok();

        let user_sketches = settings
            .my_sketches_dir
            .as_deref()
            .map(list_user_sketches)
            .unwrap_or_default();

        let build_worker = toolchain_status.toolchain().cloned().map(|tc| {
            let ctx_clone = cc.egui_ctx.clone();
            BuildWorker::spawn(tc, compiler_config.clone(), build_tx.clone(), move || {
                ctx_clone.request_repaint();
            })
        });

        let mut app = Self {
            dark_mode,
            palette,
            plugins,
            focused_pane: FocusedPane::Code,
            request_code_focus: false,
            help_open: false,
            document: None,
            code: DEFAULT_SKETCH_SOURCE.to_string(),
            last_disk_contents: DEFAULT_SKETCH_SOURCE.to_string(),
            dirty: false,
            pending_external_contents: None,
            io_error: None,
            cursor_line_col: (1, 1),
            settings,
            sidebar_open: true,
            explorer_state: ExplorerState::default(),
            user_sketches,
            bundled_assets_dir,
            syntax_enabled: true,
            highlighter: RustSyntaxHighlighter::default(),
            diagnostics: Vec::new(),
            pending_jump: None,
            highlighted_line: None,
            toolchain_status,
            compiler_config,
            build_worker,
            build_tx,
            build_rx,
            build_state: BuildUiState::Idle,
            compiler_output: String::new(),
            sketch_logs: VecDeque::new(),
            latest_applied_build_id: 0,
            output_state: OutputPaneState::default(),
            watcher: None,
            watch_tx,
            watch_rx,
            active_sketch: None,
            runtime_error: None,
            playing: true,
            loop_playback: true,
            paused_at_duration: false,
            last_step_tick: None,
            accumulator: Duration::ZERO,
            frame_timestamps: VecDeque::new(),
            export_fps: DEFAULT_EXPORT_FPS,
            export_frames: DEFAULT_EXPORT_FRAMES,
            gif_exporting: false,
            gif_export_error: None,
            gif_tx,
            gif_rx,
            gif_preview: None,
            gif_preview_open: false,
            pending_auto_export_gif: options.auto_export_gif,
        };

        let target_path = options
            .initial_path
            .or_else(|| ensure_default_sketch_file().ok());
        if let Some(path) = target_path {
            app.open_file(path, &cc.egui_ctx);
        }

        app
    }

    fn is_read_only(&self) -> bool {
        matches!(self.document, Some(DocumentSource::ReadOnlyExample(_)))
    }

    fn active_user_path(&self) -> Option<&Path> {
        match &self.document {
            Some(DocumentSource::UserFile(p)) => Some(p.as_path()),
            _ => None,
        }
    }

    fn active_example(&self) -> Option<&'static BundledExample> {
        match self.document {
            Some(DocumentSource::ReadOnlyExample(ex)) => Some(ex),
            _ => None,
        }
    }

    fn current_sketch_stem(&self) -> String {
        match &self.document {
            Some(DocumentSource::UserFile(p)) => p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "sketch".to_string()),
            Some(DocumentSource::ReadOnlyExample(ex)) => ex.id.to_string(),
            None => "sketch".to_string(),
        }
    }

    fn invert_theme(&mut self, ctx: &egui::Context) {
        self.dark_mode = !self.dark_mode;
        self.palette = apply_theme(ctx, self.dark_mode);
        self.settings.dark_mode = Some(self.dark_mode);
        let _ = self.settings.save();
    }

    fn recheck_toolchain(&mut self, ctx: &egui::Context) {
        self.toolchain_status = ToolchainResolver::discover().resolve();
        self.build_worker = self.toolchain_status.toolchain().cloned().map(|tc| {
            let ctx_clone = ctx.clone();
            BuildWorker::spawn(
                tc,
                self.compiler_config.clone(),
                self.build_tx.clone(),
                move || {
                    ctx_clone.request_repaint();
                },
            )
        });
        if self.build_worker.is_some() {
            self.trigger_current_build();
        }
    }

    fn open_file(&mut self, path: PathBuf, ctx: &egui::Context) {
        match fs::read_to_string(&path) {
            Ok(raw_contents) => {
                let contents = raw_contents.replace("\r\n", "\n");
                self.io_error = None;
                self.code = contents.clone();
                self.last_disk_contents = contents;
                self.dirty = false;
                self.pending_external_contents = None;
                self.diagnostics.clear();
                self.pending_jump = None;
                self.highlighted_line = None;
                self.cursor_line_col = (1, 1);
                self.document = Some(DocumentSource::UserFile(path.clone()));
                self.install_watcher(path, ctx);
                self.trigger_current_build();
            }
            Err(e) => {
                self.io_error = Some(format!("Could not open {}: {e}", path.display()));
            }
        }
    }

    fn open_example(&mut self, example: &'static BundledExample) {
        let normalized = example.source.replace("\r\n", "\n");
        self.io_error = None;
        self.code = normalized.clone();
        self.last_disk_contents = normalized;
        self.dirty = false;
        self.pending_external_contents = None;
        self.watcher = None;
        self.diagnostics.clear();
        self.pending_jump = None;
        self.highlighted_line = None;
        self.cursor_line_col = (1, 1);
        self.document = Some(DocumentSource::ReadOnlyExample(example));
        self.trigger_current_build();
    }

    fn pick_my_sketches_folder(&mut self) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new().set_title("Choose My Sketches Folder");
        if let Some(current) = &self.settings.my_sketches_dir {
            if current.is_dir() {
                dialog = dialog.set_directory(current);
            }
        }
        let picked = dialog.pick_folder()?;
        self.settings.my_sketches_dir = Some(picked.clone());
        if let Err(e) = self.settings.save() {
            self.io_error = Some(format!("Could not save settings: {e}"));
        }
        self.refresh_user_sketches();
        Some(picked)
    }

    fn ensure_my_sketches_dir(&mut self) -> Option<PathBuf> {
        if let Some(dir) = &self.settings.my_sketches_dir {
            if dir.is_dir() {
                return Some(dir.clone());
            }
        }
        self.pick_my_sketches_folder()
    }

    fn refresh_user_sketches(&mut self) {
        self.user_sketches = self
            .settings
            .my_sketches_dir
            .as_deref()
            .map(list_user_sketches)
            .unwrap_or_default();
    }

    fn duplicate_example_to_my_sketches(
        &mut self,
        example: &'static BundledExample,
        ctx: &egui::Context,
    ) {
        let Some(dest_dir) = self.ensure_my_sketches_dir() else {
            return;
        };
        match duplicate_example_to_dir(example, &dest_dir, None) {
            Ok(path) => {
                self.refresh_user_sketches();
                self.open_file(path, ctx);
                self.focused_pane = FocusedPane::Code;
                self.request_code_focus = true;
            }
            Err(e) => {
                self.io_error = Some(format!("Failed to duplicate '{}': {e}", example.id));
            }
        }
    }

    fn create_from_template(
        &mut self,
        template: &'static BundledTemplate,
        ctx: &egui::Context,
    ) {
        let Some(dest_dir) = self.ensure_my_sketches_dir() else {
            return;
        };
        match create_sketch_from_template(template, &dest_dir, None) {
            Ok(path) => {
                self.refresh_user_sketches();
                self.open_file(path, ctx);
                self.focused_pane = FocusedPane::Code;
                self.request_code_focus = true;
            }
            Err(e) => {
                self.io_error = Some(format!(
                    "Failed to create sketch from '{}': {e}",
                    template.title
                ));
            }
        }
    }

    fn install_watcher(&mut self, path: PathBuf, ctx: &egui::Context) {
        let ctx_clone = ctx.clone();
        match SketchWatcher::start(path, self.watch_tx.clone(), move || {
            ctx_clone.request_repaint();
        }) {
            Ok(w) => self.watcher = Some(w),
            Err(e) => {
                self.watcher = None;
                self.io_error = Some(format!("File watcher unavailable: {e}"));
            }
        }
    }

    fn save_current_file(&mut self, ctx: &egui::Context) {
        if self.is_read_only() {
            return;
        }
        let path = match self.active_user_path() {
            Some(p) => p.to_path_buf(),
            None => match rfd::FileDialog::new()
                .add_filter("Rust sketch", &["rs"])
                .set_file_name("sketch.rs")
                .save_file()
            {
                Some(p) => {
                    self.document = Some(DocumentSource::UserFile(p.clone()));
                    self.install_watcher(p.clone(), ctx);
                    p
                }
                None => return,
            },
        };

        match fs::write(&path, &self.code) {
            Ok(()) => {
                self.io_error = None;
                self.last_disk_contents = self.code.clone();
                self.dirty = false;
                self.pending_external_contents = None;
                self.refresh_user_sketches();
                self.trigger_current_build();
            }
            Err(e) => {
                self.io_error = Some(format!("Failed to save {}: {e}", path.display()));
            }
        }
    }

    fn open_file_dialog(&mut self, ctx: &egui::Context) {
        let mut dialog = rfd::FileDialog::new().add_filter("Rust sketch", &["rs"]);
        if let Some(dir) = &self.settings.my_sketches_dir {
            if dir.is_dir() {
                dialog = dialog.set_directory(dir);
            }
        }
        if let Some(path) = dialog.pick_file() {
            self.open_file(path, ctx);
        }
    }

    fn new_sketch_action(&mut self, ctx: &egui::Context) {
        if let Some(minimal) = BUNDLED_TEMPLATES.first() {
            if self.settings.my_sketches_dir.as_ref().is_some_and(|d| d.is_dir()) {
                self.create_from_template(minimal, ctx);
                return;
            }
        }
        let mut dialog = rfd::FileDialog::new()
            .add_filter("Rust sketch", &["rs"])
            .set_file_name("my_sketch.rs");
        if let Some(dir) = &self.settings.my_sketches_dir {
            if dir.is_dir() {
                dialog = dialog.set_directory(dir);
            }
        }
        if let Some(path) = dialog.save_file() {
            if let Err(e) = fs::write(&path, DEFAULT_SKETCH_SOURCE) {
                self.io_error = Some(format!("Failed to create {}: {e}", path.display()));
                return;
            }
            self.refresh_user_sketches();
            self.open_file(path, ctx);
        }
    }

    fn trigger_current_build(&mut self) {
        let Some(worker) = &self.build_worker else {
            return;
        };
        let Some(doc) = &self.document else {
            return;
        };

        match doc {
            DocumentSource::UserFile(path) => {
                let assets_dir = path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."))
                    .to_path_buf();
                worker.trigger_build(path.clone(), assets_dir);
            }
            DocumentSource::ReadOnlyExample(example) => {
                let sketch_path =
                    match materialize_example_source(&self.compiler_config.cache_root, example) {
                        Ok(p) => p,
                        Err(e) => {
                            self.io_error = Some(format!(
                                "Failed to prepare bundled example '{}': {e}",
                                example.id
                            ));
                            return;
                        }
                    };
                let assets_dir = match &self.bundled_assets_dir {
                    Some(dir) => dir.clone(),
                    None => match materialize_bundled_assets(&self.compiler_config.cache_root) {
                        Ok(dir) => {
                            self.bundled_assets_dir = Some(dir.clone());
                            dir
                        }
                        Err(_) => self.compiler_config.cache_root.clone(),
                    },
                };
                worker.trigger_build(sketch_path, assets_dir);
            }
        }
    }

    fn trigger_gif_export(&mut self, ctx: &egui::Context) {
        if self.gif_exporting || self.active_sketch.is_none() {
            return;
        }

        let default_name = format!("{}.gif", self.current_sketch_stem());
        let mut dialog = rfd::FileDialog::new()
            .add_filter("GIF animation", &["gif"])
            .set_file_name(default_name);
        if let Some(user_path) = self.active_user_path() {
            if let Some(parent) = user_path.parent() {
                if parent.is_dir() {
                    dialog = dialog.set_directory(parent);
                }
            }
        } else if let Some(dir) = &self.settings.my_sketches_dir {
            if dir.is_dir() {
                dialog = dialog.set_directory(dir);
            }
        }

        let Some(save_path) = dialog.save_file() else {
            return;
        };

        self.start_gif_export_to_path(save_path, ctx);
    }

    fn start_gif_export_to_path(&mut self, save_path: PathBuf, ctx: &egui::Context) {
        if self.gif_exporting {
            return;
        }
        let Some(sketch) = &self.active_sketch else {
            return;
        };

        let (fps, frames) = match sketch.runner.gif_config() {
            Some(cfg) => (cfg.fps.max(1), cfg.frames.max(1)),
            None => (self.export_fps.max(1), self.export_frames.max(1)),
        };

        self.gif_exporting = true;
        self.gif_export_error = None;
        let wasm_bytes = sketch.wasm_bytes.clone();
        let assets_dir = sketch.assets_dir.clone();
        let tx = self.gif_tx.clone();
        let ctx_clone = ctx.clone();

        thread::Builder::new()
            .name("hipparchia-gif-export".into())
            .spawn(move || {
                let ev = match export_gif_to_file(&wasm_bytes, &assets_dir, &save_path, fps, frames)
                {
                    Ok(preview) => GifExportEvent::Succeeded(Box::new(preview)),
                    Err(err) => GifExportEvent::Failed(err),
                };
                let _ = tx.send(ev);
                ctx_clone.request_repaint();
            })
            .expect("failed to spawn GIF export thread");
    }

    fn jump_diagnostic(&mut self, forward: bool) {
        if self.diagnostics.is_empty() {
            return;
        }
        let len = self.diagnostics.len();
        self.output_state.selected_idx = if forward {
            (self.output_state.selected_idx + 1) % len
        } else {
            (self.output_state.selected_idx + len - 1) % len
        };
        if let Some(d) = self.diagnostics.get(self.output_state.selected_idx) {
            self.pending_jump = Some((d.line_start, d.column_start));
            self.highlighted_line = Some(d.line_start);
            self.focused_pane = FocusedPane::Code;
        }
    }

    fn toggle_play(&mut self, ctx: &egui::Context) {
        if self.active_sketch.is_none() {
            return;
        }
        let finished = self
            .active_sketch
            .as_ref()
            .is_some_and(|s| s.runner.should_exit());
        if !self.playing && (self.runtime_error.is_some() || finished) {
            self.restart_sketch(ctx);
            if self.runtime_error.is_none() && !self.paused_at_duration {
                self.playing = true;
            }
        } else {
            self.playing = !self.playing;
            self.paused_at_duration = false;
            if self.playing {
                self.last_step_tick = Some(Instant::now());
            } else {
                self.last_step_tick = None;
            }
        }
    }

    fn toggle_loop(&mut self) {
        self.loop_playback = !self.loop_playback;
        if self.loop_playback && self.paused_at_duration {
            self.paused_at_duration = false;
            self.playing = true;
            self.last_step_tick = Some(Instant::now());
        }
    }

    fn poll_gif_events(&mut self) {
        while let Ok(ev) = self.gif_rx.try_recv() {
            self.gif_exporting = false;
            match ev {
                GifExportEvent::Succeeded(preview) => {
                    self.gif_export_error = None;
                    self.gif_preview = Some(*preview);
                    self.gif_preview_open = true;
                }
                GifExportEvent::Failed(err) => {
                    self.gif_export_error = Some(err);
                    self.output_state.open = true;
                }
            }
        }
    }

    fn poll_watch_events(&mut self) {
        while let Ok(ev) = self.watch_rx.try_recv() {
            if self.active_user_path() != Some(ev.path.as_path()) {
                continue;
            }
            let normalized = ev.contents.replace("\r\n", "\n");
            if normalized == self.last_disk_contents {
                continue;
            }

            if !self.dirty {
                self.code = normalized.clone();
                self.last_disk_contents = normalized;
                self.pending_external_contents = None;
                self.trigger_current_build();
            } else {
                self.pending_external_contents = Some(normalized);
                self.trigger_current_build();
            }
        }
    }

    fn poll_build_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.build_rx.try_recv() {
            match ev {
                BuildEvent::Started { .. } => {
                    self.build_state = BuildUiState::Building;
                }
                BuildEvent::Succeeded {
                    request_id,
                    assets_dir,
                    wasm_bytes,
                    output,
                    diagnostics,
                    duration,
                    ..
                } => {
                    if request_id < self.latest_applied_build_id {
                        continue;
                    }
                    self.latest_applied_build_id = request_id;
                    self.compiler_output = output;
                    self.diagnostics = diagnostics;
                    self.highlighted_line = None;
                    self.build_state = BuildUiState::Ready { duration };

                    match ActiveSketch::from_wasm(wasm_bytes, assets_dir) {
                        Ok(mut sketch) => {
                            sketch.sync_texture(ctx);
                            self.drain_sketch_logs(&mut sketch.runner);
                            let finished_on_first = sketch.runner.should_exit();
                            if sketch.runner.gif_config().is_none() {
                                self.export_frames = sketch
                                    .runner
                                    .duration()
                                    .unwrap_or(DEFAULT_EXPORT_FRAMES)
                                    .max(1);
                            }
                            self.active_sketch = Some(sketch);
                            self.runtime_error = None;
                            if self.paused_at_duration {
                                self.playing = true;
                                self.paused_at_duration = false;
                            }
                            if finished_on_first && !self.loop_playback {
                                self.playing = false;
                                self.paused_at_duration = true;
                            }
                            self.accumulator = Duration::ZERO;
                            self.last_step_tick = Some(Instant::now());
                            self.frame_timestamps.clear();
                            if let Some(auto_path) = self.pending_auto_export_gif.take() {
                                self.start_gif_export_to_path(auto_path, ctx);
                            }
                        }
                        Err(err) => {
                            self.runtime_error = Some(err.to_string());
                            self.output_state.open = true;
                            self.output_state.tab = OutputTab::RawOutput;
                        }
                    }
                }
                BuildEvent::Failed {
                    request_id,
                    summary,
                    output,
                    diagnostics,
                    duration,
                    ..
                } => {
                    if request_id < self.latest_applied_build_id {
                        continue;
                    }
                    self.compiler_output = output;
                    self.diagnostics = diagnostics;
                    self.output_state.selected_idx = 0;
                    self.build_state = BuildUiState::Failed { summary, duration };
                    self.output_state.open = true;
                    self.output_state.tab = if self.diagnostics.is_empty() {
                        OutputTab::RawOutput
                    } else {
                        OutputTab::Problems
                    };
                    // Intentionally keep `self.active_sketch` running uninterrupted.
                }
            }
        }
    }

    fn drain_sketch_logs(&mut self, runner: &mut SketchRunner) {
        for line in runner.take_logs() {
            if self.sketch_logs.len() >= MAX_CONSOLE_LOGS {
                self.sketch_logs.pop_front();
            }
            self.sketch_logs.push_back(line);
        }
    }

    /// Drives the live preview strictly at the sketch's own FPS, and never
    /// schedules repaints when paused, unfocused, minimized, or idle.
    fn tick_playback(&mut self, ctx: &egui::Context, window_active: bool) {
        if !self.playing || !window_active || self.runtime_error.is_some() {
            self.last_step_tick = None;
            return;
        }

        let Some(sketch) = self.active_sketch.as_mut() else {
            return;
        };

        let target_fps = sketch.runner.target_fps().max(1);
        let frame_interval = Duration::from_secs_f64(1.0 / f64::from(target_fps));
        let now = Instant::now();

        let dt = match self.last_step_tick {
            Some(prev) => now.saturating_duration_since(prev).min(frame_interval * 4),
            None => frame_interval,
        };
        self.last_step_tick = Some(now);
        self.accumulator += dt;

        let mut new_logs: Vec<String> = Vec::new();
        if self.accumulator >= frame_interval {
            self.accumulator = self.accumulator.saturating_sub(frame_interval);
            if self.accumulator > frame_interval {
                self.accumulator = Duration::ZERO;
            }

            if sketch.runner.should_exit() {
                if self.loop_playback {
                    if let Err(err) = sketch.restart() {
                        self.runtime_error = Some(err.to_string());
                        self.playing = false;
                        self.output_state.open = true;
                    } else {
                        sketch.sync_texture(ctx);
                        new_logs = sketch.runner.take_logs();
                        self.record_frame_timestamp(now);
                    }
                } else {
                    self.playing = false;
                    self.paused_at_duration = true;
                }
            } else if let Err(err) = sketch.runner.step() {
                self.runtime_error = Some(err.to_string());
                self.playing = false;
                self.output_state.open = true;
            } else {
                sketch.sync_texture(ctx);
                new_logs = sketch.runner.take_logs();
                let finished = sketch.runner.should_exit();
                self.record_frame_timestamp(now);
                if finished && !self.loop_playback {
                    self.playing = false;
                    self.paused_at_duration = true;
                }
            }
        }

        for line in new_logs {
            if self.sketch_logs.len() >= MAX_CONSOLE_LOGS {
                self.sketch_logs.pop_front();
            }
            self.sketch_logs.push_back(line);
        }

        if self.playing && window_active {
            let remaining = frame_interval.saturating_sub(self.accumulator);
            ctx.request_repaint_after(remaining.max(Duration::from_millis(1)));
        }
    }

    fn step_once(&mut self, ctx: &egui::Context) {
        let Some(sketch) = self.active_sketch.as_mut() else {
            return;
        };
        let step_result = if sketch.runner.should_exit() && self.loop_playback {
            sketch.restart()
        } else {
            sketch.runner.step()
        };
        match step_result {
            Ok(()) => {
                sketch.sync_texture(ctx);
                let logs = sketch.runner.take_logs();
                for line in logs {
                    if self.sketch_logs.len() >= MAX_CONSOLE_LOGS {
                        self.sketch_logs.pop_front();
                    }
                    self.sketch_logs.push_back(line);
                }
                self.runtime_error = None;
                self.record_frame_timestamp(Instant::now());
            }
            Err(err) => {
                self.runtime_error = Some(err.to_string());
                self.playing = false;
                self.output_state.open = true;
            }
        }
    }

    fn restart_sketch(&mut self, ctx: &egui::Context) {
        let Some(sketch) = self.active_sketch.as_mut() else {
            return;
        };
        match sketch.restart() {
            Ok(()) => {
                sketch.sync_texture(ctx);
                let logs = sketch.runner.take_logs();
                self.sketch_logs.clear();
                for line in logs {
                    self.sketch_logs.push_back(line);
                }
                self.runtime_error = None;
                let finished_on_first = sketch.runner.should_exit();
                self.paused_at_duration = finished_on_first && !self.loop_playback;
                if self.paused_at_duration {
                    self.playing = false;
                }
                self.accumulator = Duration::ZERO;
                self.last_step_tick = Some(Instant::now());
                self.frame_timestamps.clear();
            }
            Err(err) => {
                self.runtime_error = Some(err.to_string());
                self.playing = false;
                self.output_state.open = true;
            }
        }
    }

    fn record_frame_timestamp(&mut self, now: Instant) {
        self.frame_timestamps.push_back(now);
        let cutoff = now.checked_sub(Duration::from_secs(1)).unwrap_or(now);
        while self.frame_timestamps.front().is_some_and(|&ts| ts < cutoff) {
            self.frame_timestamps.pop_front();
        }
    }

    fn measured_fps(&self) -> f32 {
        let len = self.frame_timestamps.len();
        if len < 2 {
            return 0.0;
        }
        let oldest = self.frame_timestamps.front().unwrap();
        let newest = self.frame_timestamps.back().unwrap();
        let span = newest.saturating_duration_since(*oldest).as_secs_f32();
        if span <= f32::EPSILON {
            0.0
        } else {
            (len - 1) as f32 / span
        }
    }

    fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
        if (self.help_open || self.gif_preview_open)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            if self.help_open {
                self.help_open = false;
            } else {
                self.gif_preview_open = false;
            }
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F1))
            || ctx.input_mut(|i| i.consume_shortcut(&HELP_SHORTCUT))
        {
            self.help_open = !self.help_open;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&SAVE_SHORTCUT)) {
            self.save_current_file(ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&OPEN_SHORTCUT)) {
            self.open_file_dialog(ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&NEW_SHORTCUT)) {
            self.new_sketch_action(ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&EXPLORER_SHORTCUT)) {
            self.sidebar_open = !self.sidebar_open;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&OUTPUT_SHORTCUT)) {
            self.output_state.open = !self.output_state.open;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&EXPORT_SHORTCUT)) {
            self.trigger_gif_export(ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&PLAY_SHORTCUT))
            || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5))
        {
            self.toggle_play(ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&RESTART_SHORTCUT)) {
            self.restart_sketch(ctx);
        }
        if !self.playing && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F6)) {
            self.step_once(ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&LOOP_SHORTCUT)) {
            self.toggle_loop();
        }
        if self.active_example().is_some() && ctx.input_mut(|i| i.consume_shortcut(&DUP_SHORTCUT)) {
            if let Some(ex) = self.active_example() {
                self.duplicate_example_to_my_sketches(ex, ctx);
            }
        }
        if ctx.input_mut(|i| i.consume_shortcut(&THEME_SHORTCUT)) {
            self.invert_theme(ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&SYNTAX_SHORTCUT)) {
            self.syntax_enabled = !self.syntax_enabled;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F8)) {
            self.jump_diagnostic(false);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F8)) {
            self.jump_diagnostic(true);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&FOCUS_1_SHORTCUT)) {
            self.sidebar_open = true;
            self.focused_pane = FocusedPane::Explorer;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&FOCUS_2_SHORTCUT)) {
            self.focused_pane = FocusedPane::Code;
            self.request_code_focus = true;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&FOCUS_3_SHORTCUT)) {
            self.focused_pane = FocusedPane::Render;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&FOCUS_4_SHORTCUT)) {
            self.output_state.open = true;
            self.focused_pane = FocusedPane::Output;
        }
    }

    fn render_top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = self.palette;

        let bar_frame = egui::Frame::NONE
            .fill(p.bg)
            .inner_margin(Margin::symmetric(6, 3));

        egui::Panel::top("top_toolbar")
            .frame(bar_frame)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let exp_lbl = if self.sidebar_open {
                        "[EXPLORER*]"
                    } else {
                        "[EXPLORER]"
                    };
                    if ui.add(egui::Button::new(exp_lbl).frame(false)).clicked() {
                        self.sidebar_open = !self.sidebar_open;
                    }
                    if ui.add(egui::Button::new("[OPEN]").frame(false)).clicked() {
                        self.open_file_dialog(&ctx);
                    }
                    if ui.add(egui::Button::new("[NEW]").frame(false)).clicked() {
                        self.new_sketch_action(&ctx);
                    }
                    let save_lbl = if self.dirty { "[SAVE*]" } else { "[SAVE]" };
                    if ui
                        .add_enabled(!self.is_read_only(), egui::Button::new(save_lbl).frame(false))
                        .clicked()
                    {
                        self.save_current_file(&ctx);
                    }
                    if let Some(ex) = self.active_example() {
                        if ui.add(egui::Button::new("[DUP]").frame(false)).clicked() {
                            self.duplicate_example_to_my_sketches(ex, &ctx);
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let help_lbl = if self.help_open {
                            "[HELP*]"
                        } else {
                            "[HELP:F1]"
                        };
                        if ui.add(egui::Button::new(help_lbl).frame(false)).clicked() {
                            self.help_open = !self.help_open;
                        }
                        let theme_lbl = if self.dark_mode {
                            "[THEME:DARK]"
                        } else {
                            "[THEME:LIGHT]"
                        };
                        if ui.add(egui::Button::new(theme_lbl).frame(false)).clicked() {
                            self.invert_theme(&ctx);
                        }
                        let out_lbl = if self.output_state.open {
                            "[OUTPUT*]"
                        } else {
                            "[OUTPUT]"
                        };
                        if ui.add(egui::Button::new(out_lbl).frame(false)).clicked() {
                            self.output_state.open = !self.output_state.open;
                        }
                    });
                });
                let r = ui.max_rect();
                ui.painter().line_segment(
                    [
                        egui::pos2(r.left() - 6.0, r.bottom() + 3.0),
                        egui::pos2(r.right() + 6.0, r.bottom() + 3.0),
                    ],
                    p.rule(),
                );
            });

        if let Some(help) = self.toolchain_status.help_message() {
            egui::Panel::top("toolchain_banner")
                .frame(egui::Frame::NONE.fill(p.surface).inner_margin(Margin::symmetric(8, 4)))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "[TOOLCHAIN] {}",
                                self.toolchain_status.summary()
                            ))
                            .color(p.fg),
                        );
                        if ui.button("[RECHECK]").clicked() {
                            self.recheck_toolchain(&ctx);
                        }
                    });
                    ui.label(RichText::new(help).color(p.muted).small());
                    thin_hrule(ui, p);
                });
        }

        if let Some(err) = self.io_error.clone() {
            egui::Panel::top("io_error_banner")
                .frame(egui::Frame::NONE.fill(p.surface).inner_margin(Margin::symmetric(8, 3)))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("[IO] {err}")).color(p.fg));
                        if ui.button("[DISMISS]").clicked() {
                            self.io_error = None;
                        }
                    });
                    thin_hrule(ui, p);
                });
        }
    }

    fn render_status_line(&mut self, ui: &mut egui::Ui, window_active: bool) {
        let p = self.palette;
        let frame = egui::Frame::NONE
            .fill(p.fg)
            .inner_margin(Margin::symmetric(8, 2));

        egui::Panel::bottom("vim_status_line")
            .frame(frame)
            .show(ui, |ui| {
                ui.visuals_mut().override_text_color = Some(p.bg);
                ui.horizontal(|ui| {
                    let doc_label = match &self.document {
                        Some(DocumentSource::UserFile(path)) => {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| "untitled.rs".to_string());
                            if self.dirty {
                                format!("{name} [+]")
                            } else {
                                name
                            }
                        }
                        Some(DocumentSource::ReadOnlyExample(ex)) => {
                            format!("{}.rs [RO]", ex.id)
                        }
                        None => "untitled.rs".to_string(),
                    };

                    let build_text = if self.toolchain_status.toolchain().is_none() {
                        "NO TOOLCHAIN".to_string()
                    } else if self.runtime_error.is_some() {
                        "RUNTIME ERR".to_string()
                    } else if self.gif_exporting {
                        "EXPORTING GIF...".to_string()
                    } else {
                        match &self.build_state {
                            BuildUiState::Idle => "IDLE".to_string(),
                            BuildUiState::Building => "BUILDING...".to_string(),
                            BuildUiState::Ready { duration } => {
                                format!("READY {:.2}s", duration.as_secs_f32())
                            }
                            BuildUiState::Failed { duration, .. } => {
                                if self.active_sketch.is_some() {
                                    format!("ERR {:.2}s (PREV RUNNING)", duration.as_secs_f32())
                                } else {
                                    format!("ERR {:.2}s", duration.as_secs_f32())
                                }
                            }
                        }
                    };

                    let playback_text = if let Some(sketch) = &self.active_sketch {
                        let fc = sketch.runner.frame_count();
                        let tfps = sketch.runner.target_fps();
                        let frame_part = match sketch.runner.duration() {
                            Some(dur) => format!("F:{fc}/{dur}"),
                            None => format!("F:{fc}"),
                        };
                        let state_tag = if !self.playing {
                            "PAUSED"
                        } else if !window_active {
                            "IDLE"
                        } else {
                            "PLAY"
                        };
                        let fps_part = if self.playing && window_active {
                            format!("{:.1}/{tfps}fps", self.measured_fps())
                        } else {
                            format!("0.0/{tfps}fps")
                        };
                        format!(
                            "{state_tag} {frame_part} {fps_part} {}x{}@{:.1}x",
                            sketch.canvas_width,
                            sketch.canvas_height,
                            sketch.runner.zoom()
                        )
                    } else {
                        "NO SKETCH".to_string()
                    };

                    let loop_text = if self.loop_playback {
                        "LOOP:ON"
                    } else {
                        "LOOP:OFF"
                    };

                    let left = format!("HIPPARCHIA | {doc_label} | {build_text}");
                    ui.label(RichText::new(left).color(p.bg));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (ln, col) = self.cursor_line_col;
                        let right = format!("{playback_text} | {loop_text} | Ln {ln}, Col {col} | F1:HELP");
                        ui.label(RichText::new(right).color(p.bg));
                    });
                });
            });
    }

    fn render_sidebar(&mut self, ui: &mut egui::Ui) {
        if !self.sidebar_open {
            return;
        }
        let ctx = ui.ctx().clone();
        let active = match &self.document {
            Some(DocumentSource::UserFile(p)) => ActiveSidebarItem::UserFile(p.as_path()),
            Some(DocumentSource::ReadOnlyExample(ex)) => ActiveSidebarItem::Example(ex.id),
            None => ActiveSidebarItem::None,
        };
        let my_dir = self.settings.my_sketches_dir.as_deref();
        let focused = self.focused_pane == FocusedPane::Explorer;
        let action = show_explorer(
            ui,
            &mut self.explorer_state,
            my_dir,
            &self.user_sketches,
            active,
            focused,
            self.palette,
        );

        if let Some(action) = action {
            match action {
                SidebarAction::FocusExplorer => {
                    self.focused_pane = FocusedPane::Explorer;
                }
                SidebarAction::PickMySketchesFolder => {
                    self.pick_my_sketches_folder();
                }
                SidebarAction::RefreshMySketches => {
                    self.refresh_user_sketches();
                }
                SidebarAction::OpenUserSketch(path) => {
                    self.open_file(path, &ctx);
                }
                SidebarAction::CreateFromTemplate(tpl) => {
                    self.create_from_template(tpl, &ctx);
                }
                SidebarAction::OpenExample(ex) => {
                    self.open_example(ex);
                }
                SidebarAction::DuplicateExample(ex) => {
                    self.duplicate_example_to_my_sketches(ex, &ctx);
                }
            }
        }
    }

    fn render_bottom_panel(&mut self, ui: &mut egui::Ui) {
        let build_status_text = match &self.build_state {
            BuildUiState::Building => "Compiling sketch to wasm32-unknown-unknown...",
            BuildUiState::Ready { .. } => "No errors or warnings.",
            BuildUiState::Failed { summary, .. } => summary.as_str(),
            BuildUiState::Idle => "Save the sketch (Ctrl/Cmd+S) to compile.",
        };
        let toolchain_summary = self.toolchain_status.summary();
        let focused = self.focused_pane == FocusedPane::Output;

        let action = show_output_pane(
            ui,
            &mut self.output_state,
            &self.diagnostics,
            &self.compiler_output,
            self.runtime_error.as_deref(),
            self.gif_export_error.as_deref(),
            &self.sketch_logs,
            &toolchain_summary,
            build_status_text,
            focused,
            self.palette,
        );

        if let Some(action) = action {
            match action {
                OutputAction::FocusOutput => {
                    self.focused_pane = FocusedPane::Output;
                }
                OutputAction::JumpTo(line, col) => {
                    self.pending_jump = Some((line, col));
                    self.highlighted_line = Some(line);
                    self.focused_pane = FocusedPane::Code;
                }
            }
        }
    }

    fn render_code_pane(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = self.palette;
        let viewport_width = ctx.content_rect().width();
        let sidebar_reserve = if self.sidebar_open { 255.0 } else { 0.0 };
        let remaining = (viewport_width - sidebar_reserve).max(480.0);
        let default_width = remaining * 0.52;

        let read_only = self.is_read_only();
        let active_example = self.active_example();
        let focused = self.focused_pane == FocusedPane::Code;

        let error_count = self
            .diagnostics
            .iter()
            .filter(|d| d.severity == DiagnosticSeverity::Error)
            .count();
        let warning_count = self
            .diagnostics
            .iter()
            .filter(|d| d.severity == DiagnosticSeverity::Warning)
            .count();

        let title = match &self.document {
            Some(DocumentSource::UserFile(path)) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "untitled.rs".to_string());
                format!("[2: CODE -- {name}]")
            }
            Some(DocumentSource::ReadOnlyExample(ex)) => {
                format!("[2: CODE -- {}.rs (RO)]", ex.id)
            }
            None => "[2: CODE]".to_string(),
        };

        let mut duplicate_clicked = false;
        let panel_frame = egui::Frame::NONE.fill(p.bg).inner_margin(Margin::ZERO);

        egui::Panel::left("code_editor_panel")
            .resizable(true)
            .default_size(default_width)
            .min_size(260.0)
            .frame(panel_frame)
            .show(ui, |ui| {
                // Crisp 1px right vertical rule separating Code from Render
                let rect = ui.max_rect();
                ui.painter().line_segment(
                    [
                        egui::pos2(rect.right() - 0.5, rect.top()),
                        egui::pos2(rect.right() - 0.5, rect.bottom()),
                    ],
                    p.rule(),
                );

                let hdr_resp = pane_header(ui, p, &title, focused, |ui, fg| {
                    if read_only {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("[DUPLICATE: Ctrl+D]").color(fg).small(),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            duplicate_clicked = true;
                        }
                    } else {
                        let save_hint = if cfg!(target_os = "macos") {
                            "Cmd+S"
                        } else {
                            "Ctrl+S"
                        };
                        ui.label(RichText::new(save_hint).color(fg).small());
                    }
                    if warning_count > 0 {
                        ui.label(RichText::new(format!("W:{warning_count}")).color(fg).small());
                    }
                    if error_count > 0 {
                        ui.label(RichText::new(format!("E:{error_count}")).color(fg).small());
                    }
                });
                if hdr_resp.clicked() {
                    self.focused_pane = FocusedPane::Code;
                    self.request_code_focus = true;
                }

                if let Some(external) = self.pending_external_contents.clone() {
                    egui::Frame::NONE
                        .fill(p.surface)
                        .inner_margin(Margin::symmetric(6, 3))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label("File changed on disk while buffer has unsaved edits.");
                                if ui.button("[RELOAD]").clicked() {
                                    self.code = external.clone();
                                    self.last_disk_contents = external;
                                    self.dirty = false;
                                    self.pending_external_contents = None;
                                }
                                if ui.button("[KEEP]").clicked() {
                                    self.pending_external_contents = None;
                                }
                            });
                        });
                    thin_hrule(ui, p);
                }

                let req_focus = std::mem::take(&mut self.request_code_focus);
                let editor_result = show_code_editor(
                    ui,
                    &mut self.code,
                    read_only,
                    self.syntax_enabled,
                    &self.diagnostics,
                    &mut self.highlighter,
                    p,
                    self.pending_jump,
                    self.highlighted_line,
                    req_focus,
                );
                if editor_result.has_focus {
                    self.focused_pane = FocusedPane::Code;
                }
                if editor_result.changed {
                    self.dirty = self.code != self.last_disk_contents;
                    self.highlighted_line = None;
                }
                if editor_result.jump_applied {
                    self.pending_jump = None;
                }
                if let Some(lc) = editor_result.cursor_line_col {
                    self.cursor_line_col = lc;
                }
            });

        if duplicate_clicked {
            if let Some(ex) = active_example {
                self.duplicate_example_to_my_sketches(ex, &ctx);
            }
        }
    }

    fn render_preview_pane(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = self.palette;
        let focused = self.focused_pane == FocusedPane::Render;
        let central_frame = egui::Frame::NONE.fill(p.bg).inner_margin(Margin::ZERO);

        egui::CentralPanel::default()
            .frame(central_frame)
            .show(ui, |ui| {
                let hdr_resp = pane_header(ui, p, "[3: RENDER]", focused, |ui, fg| {
                    if let Some(sketch) = &self.active_sketch {
                        ui.label(
                            RichText::new(format!(
                                "{}x{} @{:.1}x",
                                sketch.canvas_width,
                                sketch.canvas_height,
                                sketch.runner.zoom()
                            ))
                            .color(fg)
                            .small(),
                        );
                    }
                });
                if hdr_resp.clicked() {
                    self.focused_pane = FocusedPane::Render;
                }

                // Plain text transport + Loop + GIF export toolbar
                let mut export_clicked = false;
                egui::Frame::NONE
                    .inner_margin(Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let has_sketch = self.active_sketch.is_some();

                            let play_lbl = if self.playing { "[PAUSE]" } else { "[PLAY]" };
                            if ui
                                .add_enabled(has_sketch, egui::Button::new(play_lbl).frame(false))
                                .on_hover_text("Play / Pause (F5 or Ctrl/Cmd+P)")
                                .clicked()
                            {
                                self.toggle_play(&ctx);
                            }

                            if ui
                                .add_enabled(has_sketch, egui::Button::new("[RESTART]").frame(false))
                                .on_hover_text("Restart from frame 1 (Ctrl/Cmd+R)")
                                .clicked()
                            {
                                self.restart_sketch(&ctx);
                            }

                            if ui
                                .add_enabled(
                                    has_sketch && !self.playing,
                                    egui::Button::new("[STEP]").frame(false),
                                )
                                .on_hover_text("Step one frame while paused (F6)")
                                .clicked()
                            {
                                self.step_once(&ctx);
                            }

                            let loop_lbl = if self.loop_playback {
                                "[LOOP:ON]"
                            } else {
                                "[LOOP:OFF]"
                            };
                            if ui
                                .add(egui::Button::new(loop_lbl).frame(false))
                                .on_hover_text("Loop playback on sketch end (Ctrl/Cmd+L)")
                                .clicked()
                            {
                                self.toggle_loop();
                            }

                            ui.label(RichText::new("|").color(p.muted));

                            if self.gif_exporting {
                                ui.label(RichText::new("EXPORTING...").color(p.fg));
                            } else {
                                if ui
                                    .add_enabled(
                                        has_sketch,
                                        egui::Button::new("[EXPORT GIF]").frame(false),
                                    )
                                    .on_hover_text("Export GIF (Ctrl/Cmd+E)")
                                    .clicked()
                                {
                                    export_clicked = true;
                                }

                                if let Some(sketch) = &self.active_sketch {
                                    if let Some(cfg) = sketch.runner.gif_config() {
                                        let eff = match sketch.runner.duration() {
                                            Some(d) if d < cfg.frames => d,
                                            _ => cfg.frames,
                                        };
                                        ui.label(
                                            RichText::new(format!("{}fps/{}f", cfg.fps, eff))
                                                .color(p.muted)
                                                .small(),
                                        );
                                    } else {
                                        ui.label(RichText::new("fps:").color(p.muted).small());
                                        ui.add(
                                            DragValue::new(&mut self.export_fps)
                                                .range(1..=60)
                                                .speed(0.5),
                                        );
                                        ui.label(RichText::new("f:").color(p.muted).small());
                                        ui.add(
                                            DragValue::new(&mut self.export_frames)
                                                .range(1..=1000)
                                                .speed(1.0),
                                        );
                                    }
                                }
                            }

                            if let Some(preview) = &self.gif_preview {
                                let under = is_within_budget(preview.file_size);
                                let color = MonoPalette::gif_budget_color(under, p.dark_mode);
                                let pill = format!("[GIF {}/128KB]", format_kb(preview.file_size));
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new(pill).color(color).small())
                                            .frame(false),
                                    )
                                    .on_hover_text("Open GIF export preview")
                                    .clicked()
                                {
                                    self.gif_preview_open = true;
                                }
                            }
                        });
                    });

                if export_clicked {
                    self.trigger_gif_export(&ctx);
                }

                thin_hrule(ui, p);

                // Live real-pixel canvas centered inside a crisp 1px monochrome frame
                let available = ui.available_size();
                let mut mouse_update: Option<(f32, f32, bool)> = None;
                ui.allocate_ui_with_layout(
                    available,
                    egui::Layout::centered_and_justified(egui::Direction::TopDown),
                    |ui| {
                        if let Some(sketch) = &self.active_sketch {
                            if let Some(tex) = &sketch.texture {
                                let zoom = sketch.runner.zoom().max(0.25);
                                let desired = Vec2::new(
                                    sketch.canvas_width as f32 * zoom,
                                    sketch.canvas_height as f32 * zoom,
                                );
                                let display_size =
                                    fit_preserving_aspect(desired, available - Vec2::splat(20.0));

                                egui::Frame::NONE
                                    .stroke(Stroke::new(1.0, p.fg))
                                    .show(ui, |ui| {
                                        let response = ui.add(
                                            egui::Image::new((tex.id(), display_size))
                                                .sense(egui::Sense::click_and_drag()),
                                        );
                                        if response.clicked() {
                                            self.focused_pane = FocusedPane::Render;
                                        }
                                        if let Some(pos) = response.hover_pos() {
                                            let rect = response.rect;
                                            if rect.width() > 0.0 && rect.height() > 0.0 {
                                                let nx = ((pos.x - rect.left()) / rect.width())
                                                    .clamp(0.0, 1.0)
                                                    * sketch.canvas_width as f32;
                                                let ny = ((pos.y - rect.top()) / rect.height())
                                                    .clamp(0.0, 1.0)
                                                    * sketch.canvas_height as f32;
                                                let pressed =
                                                    ui.input(|i| i.pointer.primary_down());
                                                mouse_update = Some((nx, ny, pressed));
                                            }
                                        }
                                    });
                            } else {
                                ui.label(RichText::new("WAITING FOR FRAME 1...").color(p.muted));
                            }
                        } else {
                            let msg = match &self.build_state {
                                BuildUiState::Building => "COMPILING SKETCH...",
                                _ => "SAVE SKETCH OR SELECT AN EXAMPLE.",
                            };
                            ui.label(RichText::new(msg).color(p.muted));
                        }
                    },
                );
                if let (Some(sketch), Some((mx, my, pressed))) =
                    (self.active_sketch.as_mut(), mouse_update)
                {
                    sketch.runner.set_mouse(mx, my, pressed);
                }
            });
    }
}

impl eframe::App for EditorApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Reactive check: pause live animation ticks when unfocused or minimized.
        let window_active = ctx.input(|i| {
            i.focused && !i.viewport().minimized.unwrap_or(false)
        });

        self.handle_global_shortcuts(&ctx);
        self.poll_watch_events();
        self.poll_build_events(&ctx);
        self.poll_gif_events();
        self.tick_playback(&ctx, window_active);

        // Fixed terminal-grid layout: top bar, bottom status line, output pane,
        // left explorer tree, center code pane, right live pixel render pane.
        self.render_top_bar(ui);
        self.render_status_line(ui, window_active);
        self.render_bottom_panel(ui);
        self.render_sidebar(ui);
        self.render_code_pane(ui);
        self.render_preview_pane(ui);

        if let Some(preview) = &mut self.gif_preview {
            show_gif_preview_window(
                &ctx,
                preview,
                &mut self.gif_preview_open,
                window_active,
                self.palette,
            );
        }

        show_help_overlay(&ctx, &mut self.help_open, &self.plugins, self.palette);
    }
}

/// Keeps exact `desired` size when it fits inside `bounds`; otherwise scales
/// uniformly down so the full canvas remains visible without clipping.
fn fit_preserving_aspect(desired: Vec2, bounds: Vec2) -> Vec2 {
    if desired.x <= 0.0 || desired.y <= 0.0 || bounds.x <= 0.0 || bounds.y <= 0.0 {
        return desired.max(Vec2::splat(1.0));
    }
    let scale = (bounds.x / desired.x).min(bounds.y / desired.y).min(1.0);
    desired * scale
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_preserving_aspect_keeps_exact_zoom_when_it_fits() {
        let size = fit_preserving_aspect(Vec2::new(512.0, 512.0), Vec2::new(700.0, 600.0));
        assert_eq!(size, Vec2::new(512.0, 512.0));
    }

    #[test]
    fn fit_preserving_aspect_scales_down_proportionally_when_constrained() {
        let size = fit_preserving_aspect(Vec2::new(512.0, 256.0), Vec2::new(256.0, 500.0));
        assert_eq!(size, Vec2::new(256.0, 128.0));
    }

    #[test]
    fn launch_options_parses_path_and_export_gif_flag() {
        let opts = LaunchOptions::from_args([
            "hipparchia-editor",
            "examples/dither.rs",
            "--export-gif",
            "/tmp/out.gif",
        ]);
        assert_eq!(opts.initial_path, Some(PathBuf::from("examples/dither.rs")));
        assert_eq!(opts.auto_export_gif, Some(PathBuf::from("/tmp/out.gif")));
    }

    #[test]
    fn all_four_builtin_plugins_register_panes_commands_and_keybindings() {
        let mut reg = PluginRegistry::default();
        reg.register_plugin(&SyntaxPlugin);
        reg.register_plugin(&ExplorerPlugin);
        reg.register_plugin(&OutputPlugin);
        reg.register_plugin(&GifExportPlugin);

        let ids: Vec<&str> = reg.plugins().iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, vec!["syntax", "explorer", "output", "gif-export"]);
        assert!(reg.panes().len() >= 3);
        assert!(reg.commands().len() >= 6);
        assert!(reg.keybindings().len() >= 8);
    }
}
