//! Minimal plugin architecture for the Hipparchia Editor.
//!
//! # Plugin Interface
//!
//! Built-in editor subsystems — syntax highlighting, file explorer, output /
//! compiler diagnostics, and GIF export — are organized as independent modules
//! implementing [`EditorPlugin`]. Each plugin registers the panes, commands,
//! and keyboard bindings it owns into a [`PluginRegistry`].
//!
//! Currently all plugins are compiled in statically (no dynamic loading).
//! Keeping plugin UI modules free of desktop-only OS APIs (`std::fs`, `rfd`,
//! `notify`, threads) ensures the same plugin layer compiles cleanly for both
//! desktop and future WebAssembly targets, and establishes a stable seam for
//! third-party plugins later.

/// Layout slot where a plugin's pane lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneSlot {
    Left,
    Center,
    Right,
    Bottom,
    Overlay,
}

/// Declaration of a UI pane contributed by a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub slot: PaneSlot,
    pub plugin_id: &'static str,
}

/// Declaration of a command contributed by a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub usage: &'static str,
    pub description: &'static str,
    pub plugin_id: &'static str,
}

/// Declaration of a keybinding contributed by a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeybindingSpec {
    pub keys: &'static str,
    pub context: &'static str,
    pub description: &'static str,
    pub plugin_id: &'static str,
}

/// Registry populated by [`EditorPlugin::register`].
///
/// The editor uses this registry to populate the `F1` help overlay and inspect
/// active built-in modules, panes, commands, and shortcuts.
#[derive(Debug, Clone, Default)]
pub struct PluginRegistry {
    plugins: Vec<(&'static str, &'static str)>,
    panes: Vec<PaneSpec>,
    commands: Vec<CommandSpec>,
    keybindings: Vec<KeybindingSpec>,
}

impl PluginRegistry {
    pub fn register_plugin(&mut self, plugin: &dyn EditorPlugin) {
        let id = plugin.id();
        let name = plugin.name();
        if !self.plugins.iter().any(|(existing, _)| *existing == id) {
            self.plugins.push((id, name));
            plugin.register(self);
        }
    }

    pub fn add_pane(&mut self, spec: PaneSpec) {
        self.panes.push(spec);
    }

    pub fn add_command(&mut self, spec: CommandSpec) {
        self.commands.push(spec);
    }

    pub fn add_keybinding(&mut self, spec: KeybindingSpec) {
        self.keybindings.push(spec);
    }

    pub fn plugins(&self) -> &[(&'static str, &'static str)] {
        &self.plugins
    }

    pub fn panes(&self) -> &[PaneSpec] {
        &self.panes
    }

    pub fn commands(&self) -> &[CommandSpec] {
        &self.commands
    }

    pub fn keybindings(&self) -> &[KeybindingSpec] {
        &self.keybindings
    }
}

/// Small static plugin trait implemented by each built-in editor module.
///
/// Implementors register their panes, commands, and keybindings via
/// [`EditorPlugin::register`].
pub trait EditorPlugin {
    /// Stable lowercase identifier (e.g. `"syntax"`, `"explorer"`, `"output"`, `"gif-export"`).
    fn id(&self) -> &'static str;

    /// Short display name shown in the help overlay.
    fn name(&self) -> &'static str;

    /// Register panes, commands, and keybindings owned by this plugin.
    fn register(&self, reg: &mut PluginRegistry);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummyPlugin;
    impl EditorPlugin for DummyPlugin {
        fn id(&self) -> &'static str {
            "dummy"
        }
        fn name(&self) -> &'static str {
            "Dummy"
        }
        fn register(&self, reg: &mut PluginRegistry) {
            reg.add_pane(PaneSpec {
                id: "dummy_pane",
                title: "DUMMY",
                slot: PaneSlot::Overlay,
                plugin_id: self.id(),
            });
            reg.add_command(CommandSpec {
                name: "dummy",
                aliases: &["dm"],
                usage: "Run dummy command",
                description: "Run dummy command",
                plugin_id: self.id(),
            });
            reg.add_keybinding(KeybindingSpec {
                keys: "Ctrl+D",
                context: "Global",
                description: "Trigger dummy",
                plugin_id: self.id(),
            });
        }
    }

    #[test]
    fn registry_registers_plugin_once() {
        let mut reg = PluginRegistry::default();
        reg.register_plugin(&DummyPlugin);
        reg.register_plugin(&DummyPlugin);
        assert_eq!(reg.plugins().len(), 1);
        assert_eq!(reg.panes().len(), 1);
        assert_eq!(reg.commands().len(), 1);
        assert_eq!(reg.keybindings().len(), 1);
    }
}
