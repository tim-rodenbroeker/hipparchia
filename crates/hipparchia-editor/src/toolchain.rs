use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Wasm target compiled for all Hipparchia sketches.
pub const WASM_TARGET: &str = "wasm32-unknown-unknown";

/// Optional environment variable pointing to a bundled Rust toolchain root
/// containing `bin/cargo` and `bin/rustc` (used in Phase 3 installers and tests).
pub const TOOLCHAIN_DIR_ENV: &str = "HIPPARCHIA_TOOLCHAIN_DIR";

/// Where the resolved Rust toolchain came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolchainSource {
    /// A self-contained bundled toolchain directory (Phase 3 or `HIPPARCHIA_TOOLCHAIN_DIR`).
    Bundled(PathBuf),
    /// The host machine's installed Rust toolchain (PATH / `~/.cargo/bin`).
    System,
}

/// Verified Rust toolchain capable of compiling sketches to `wasm32-unknown-unknown`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toolchain {
    pub cargo: PathBuf,
    pub rustc: PathBuf,
    pub rustc_version: String,
    pub source: ToolchainSource,
}

impl Toolchain {
    /// Creates a `Command` for invoking `cargo` pinned to this toolchain's `rustc`.
    pub fn cargo_command(&self) -> Command {
        let mut cmd = new_hidden_command(&self.cargo);
        cmd.env("RUSTC", &self.rustc);

        // When using a bundled toolchain, clear host Rust overrides so a user's
        // existing rustup/sccache/cargo environment cannot hijack the bundled compiler.
        if matches!(self.source, ToolchainSource::Bundled(_)) {
            cmd.env_remove("RUSTC_WRAPPER");
            cmd.env_remove("RUSTC_WORKSPACE_WRAPPER");
            cmd.env_remove("CARGO_BUILD_RUSTC");
            cmd.env_remove("CARGO_BUILD_RUSTC_WRAPPER");
            cmd.env_remove("RUSTUP_TOOLCHAIN");
        }

        // Ensure the toolchain's bin dir is first on PATH (important for bundled
        // toolchains and GUI launches on macOS where ~/.cargo/bin may be absent).
        if let Some(bin_dir) = self.cargo.parent() {
            let mut paths = vec![bin_dir.to_path_buf()];
            if let Some(existing) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&existing));
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
        cmd
    }
}

/// Result of inspecting the available Rust toolchain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolchainStatus {
    Ready(Toolchain),
    MissingCargo {
        details: String,
    },
    MissingRustc {
        details: String,
    },
    MissingWasmTarget {
        rustc: PathBuf,
        rustc_version: String,
        install_hint: String,
    },
    Error(String),
}

impl ToolchainStatus {
    pub fn toolchain(&self) -> Option<&Toolchain> {
        match self {
            Self::Ready(tc) => Some(tc),
            _ => None,
        }
    }

    pub fn summary(&self) -> String {
        match self {
            Self::Ready(tc) => match &tc.source {
                ToolchainSource::Bundled(_) => format!("Bundled {}", tc.rustc_version),
                ToolchainSource::System => tc.rustc_version.clone(),
            },
            Self::MissingCargo { .. } => "Rust toolchain missing: cargo not found".to_string(),
            Self::MissingRustc { .. } => "Rust toolchain missing: rustc not found".to_string(),
            Self::MissingWasmTarget { .. } => {
                format!("Missing Rust target `{WASM_TARGET}`")
            }
            Self::Error(msg) => format!("Toolchain error: {msg}"),
        }
    }

    pub fn help_message(&self) -> Option<String> {
        match self {
            Self::Ready(_) => None,
            Self::MissingCargo { details } => Some(format!(
                "{details}\nInstall Rust via https://rustup.rs and add the wasm target with:\n  rustup target add {WASM_TARGET}"
            )),
            Self::MissingRustc { details } => Some(format!(
                "{details}\nInstall Rust via https://rustup.rs and add the wasm target with:\n  rustup target add {WASM_TARGET}"
            )),
            Self::MissingWasmTarget {
                rustc_version,
                install_hint,
                ..
            } => Some(format!(
                "Found {rustc_version}, but the `{WASM_TARGET}` target is not installed.\nRun:\n  {install_hint}"
            )),
            Self::Error(msg) => Some(msg.clone()),
        }
    }
}

/// Resolves the Rust toolchain from either a bundled directory or the system.
#[derive(Debug, Clone, Default)]
pub struct ToolchainResolver {
    bundled_dir: Option<PathBuf>,
}

impl ToolchainResolver {
    /// Creates a resolver checking:
    /// 1. `HIPPARCHIA_TOOLCHAIN_DIR` environment variable, if set
    /// 2. Bundled toolchain next to the executable:
    ///    - `<exe_dir>/toolchain` (Windows zip / Linux portable tarball)
    ///    - `<exe_dir>/../Resources/toolchain` (macOS `.app` bundle)
    ///    - `<exe_dir>/../share/hipparchia-editor/toolchain` (Linux FHS / AppImage)
    /// 3. Host system `PATH` and `~/.cargo/bin`
    pub fn discover() -> Self {
        if let Some(dir) = std::env::var_os(TOOLCHAIN_DIR_ENV) {
            let path = PathBuf::from(dir);
            if !path.as_os_str().is_empty() {
                return Self {
                    bundled_dir: Some(path),
                };
            }
        }

        let roots = bundled_resource_dirs();
        if let Some(candidate) = find_bundled_toolchain_in_roots(&roots) {
            return Self {
                bundled_dir: Some(candidate),
            };
        }

        Self { bundled_dir: None }
    }

    /// Creates a resolver discovering a bundled toolchain relative to an
    /// explicit executable path (without consulting environment variables).
    #[cfg(test)]
    pub(crate) fn discover_from_exe(exe: &Path) -> Self {
        let roots = bundled_resource_dirs_from_exe(exe);
        Self {
            bundled_dir: find_bundled_toolchain_in_roots(&roots),
        }
    }

    /// Creates a resolver pinned to an explicit bundled toolchain directory.
    pub fn from_bundled_dir(dir: PathBuf) -> Self {
        Self {
            bundled_dir: Some(dir),
        }
    }

    /// Probes the configured toolchain and verifies `wasm32-unknown-unknown`.
    pub fn resolve(&self) -> ToolchainStatus {
        let (cargo, rustc, source) = match &self.bundled_dir {
            Some(dir) => {
                let bin = dir.join("bin");
                let cargo = bin.join(exe_name("cargo"));
                let rustc = bin.join(exe_name("rustc"));
                if !cargo.is_file() {
                    return ToolchainStatus::MissingCargo {
                        details: format!(
                            "Bundled cargo executable not found at {}",
                            cargo.display()
                        ),
                    };
                }
                if !rustc.is_file() {
                    return ToolchainStatus::MissingRustc {
                        details: format!(
                            "Bundled rustc executable not found at {}",
                            rustc.display()
                        ),
                    };
                }
                (cargo, rustc, ToolchainSource::Bundled(dir.clone()))
            }
            None => {
                let Some(cargo) = find_system_tool("cargo") else {
                    return ToolchainStatus::MissingCargo {
                        details: "Could not find `cargo` in PATH or ~/.cargo/bin.".to_string(),
                    };
                };
                let Some(rustc) = find_system_tool("rustc") else {
                    return ToolchainStatus::MissingRustc {
                        details: "Could not find `rustc` in PATH or ~/.cargo/bin.".to_string(),
                    };
                };
                (cargo, rustc, ToolchainSource::System)
            }
        };

        let rustc_version = match probe_version(&rustc) {
            Ok(v) => v,
            Err(e) => {
                return ToolchainStatus::Error(format!("Failed to run `{}`: {e}", rustc.display()));
            }
        };

        if let Err(e) = probe_version(&cargo) {
            return ToolchainStatus::Error(format!("Failed to run `{}`: {e}", cargo.display()));
        }

        match has_wasm_target(&rustc) {
            Ok(true) => ToolchainStatus::Ready(Toolchain {
                cargo,
                rustc,
                rustc_version,
                source,
            }),
            Ok(false) => ToolchainStatus::MissingWasmTarget {
                rustc,
                rustc_version,
                install_hint: format!("rustup target add {WASM_TARGET}"),
            },
            Err(e) => ToolchainStatus::Error(format!(
                "Failed to check `{WASM_TARGET}` target support: {e}"
            )),
        }
    }
}

/// Candidate resource directories relative to the running executable where
/// Phase 3 installers place bundled assets (`toolchain/`, `crates/hipparchia-sketch/`).
pub(crate) fn bundled_resource_dirs() -> Vec<PathBuf> {
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };

    let mut roots = bundled_resource_dirs_from_exe(&exe);
    if let Ok(canonical) = fs::canonicalize(&exe) {
        if canonical != exe {
            for dir in bundled_resource_dirs_from_exe(&canonical) {
                if !roots.contains(&dir) {
                    roots.push(dir);
                }
            }
        }
    }
    roots
}

/// Candidate resource directories derived from a specific executable path:
/// 1. `<exe_dir>` (portable Windows zip / Linux tarball)
/// 2. `<exe_dir>/../Resources` (macOS `.app/Contents/MacOS/<exe>`)
/// 3. `<exe_dir>/../share/hipparchia-editor` (Linux FHS / AppImage `usr/bin/<exe>`)
pub(crate) fn bundled_resource_dirs_from_exe(exe: &Path) -> Vec<PathBuf> {
    let Some(exe_dir) = exe.parent() else {
        return Vec::new();
    };

    let mut roots = vec![exe_dir.to_path_buf()];
    if let Some(parent) = exe_dir.parent() {
        roots.push(parent.join("Resources"));
        roots.push(parent.join("share").join("hipparchia-editor"));
    }
    roots
}

fn find_bundled_toolchain_in_roots(roots: &[PathBuf]) -> Option<PathBuf> {
    for root in roots {
        let candidate = root.join("toolchain");
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

fn find_system_tool(name: &str) -> Option<PathBuf> {
    let filename = exe_name(name);

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(&filename);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // Fallback for GUI launches where shell rc files did not add ~/.cargo/bin.
    if let Some(home) = dirs::home_dir() {
        let candidate = home.join(".cargo").join("bin").join(&filename);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}

fn probe_version(exe: &Path) -> Result<String, String> {
    let output = new_hidden_command(exe)
        .arg("--version")
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("exited with {}: {}", output.status, stderr.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn has_wasm_target(rustc: &Path) -> Result<bool, String> {
    let output = new_hidden_command(rustc)
        .args(["--print", "target-libdir", "--target", WASM_TARGET])
        .output()
        .map_err(|e| e.to_string())?;

    if !output.status.success() {
        return Ok(false);
    }

    let libdir_str = String::from_utf8_lossy(&output.stdout);
    let libdir = PathBuf::from(libdir_str.trim());
    if !libdir.is_dir() {
        return Ok(false);
    }

    let entries = fs::read_dir(&libdir).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        if entry.path().extension().and_then(|ext| ext.to_str()) == Some("rlib") {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn new_hidden_command<S: Into<OsString>>(program: S) -> Command {
    let mut cmd = Command::new(program.into());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = &mut cmd;
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_bundled_dir_reports_missing_cargo() {
        let temp = tempfile::tempdir().expect("tempdir");
        let resolver = ToolchainResolver::from_bundled_dir(temp.path().to_path_buf());
        match resolver.resolve() {
            ToolchainStatus::MissingCargo { details } => {
                assert!(details.contains("Bundled cargo"));
            }
            other => panic!("expected MissingCargo, got {other:?}"),
        }
    }

    #[test]
    fn system_toolchain_probes_cleanly() {
        let status = ToolchainResolver::default().resolve();
        // On developer/CI machines with rustc + cargo installed, this should not
        // return MissingCargo or MissingRustc.
        assert!(
            !matches!(
                status,
                ToolchainStatus::MissingCargo { .. } | ToolchainStatus::MissingRustc { .. }
            ),
            "expected system rustc/cargo to be found, got {status:?}"
        );
    }

    #[test]
    fn bundled_resource_dirs_cover_portable_macos_and_linux_layouts() {
        let mac_exe = Path::new("/Applications/Hipparchia Editor.app/Contents/MacOS/hipparchia-editor");
        let mac_roots = bundled_resource_dirs_from_exe(mac_exe);
        assert_eq!(
            mac_roots,
            vec![
                PathBuf::from("/Applications/Hipparchia Editor.app/Contents/MacOS"),
                PathBuf::from("/Applications/Hipparchia Editor.app/Contents/Resources"),
                PathBuf::from("/Applications/Hipparchia Editor.app/Contents/share/hipparchia-editor"),
            ]
        );

        let linux_exe = Path::new("/opt/hipparchia/usr/bin/hipparchia-editor");
        let linux_roots = bundled_resource_dirs_from_exe(linux_exe);
        assert!(linux_roots.contains(&PathBuf::from("/opt/hipparchia/usr/bin")));
        assert!(linux_roots.contains(&PathBuf::from("/opt/hipparchia/usr/share/hipparchia-editor")));
    }

    #[test]
    fn discover_from_exe_prefers_macos_resources_bundled_toolchain() {
        let temp = tempfile::tempdir().expect("tempdir");
        let macos_dir = temp.path().join("Hipparchia Editor.app/Contents/MacOS");
        let resources_tc = temp
            .path()
            .join("Hipparchia Editor.app/Contents/Resources/toolchain");
        fs::create_dir_all(&macos_dir).expect("create MacOS dir");
        fs::create_dir_all(&resources_tc).expect("create Resources/toolchain");

        let fake_exe = macos_dir.join("hipparchia-editor");
        let resolver = ToolchainResolver::discover_from_exe(&fake_exe);
        assert_eq!(resolver.bundled_dir, Some(resources_tc));
    }

    #[test]
    fn discover_from_exe_prefers_exe_dir_over_resources_when_both_exist() {
        let temp = tempfile::tempdir().expect("tempdir");
        let macos_dir = temp.path().join("App/Contents/MacOS");
        let direct_tc = macos_dir.join("toolchain");
        let resources_tc = temp.path().join("App/Contents/Resources/toolchain");
        fs::create_dir_all(&direct_tc).expect("create direct toolchain");
        fs::create_dir_all(&resources_tc).expect("create resources toolchain");

        let fake_exe = macos_dir.join("hipparchia-editor");
        let resolver = ToolchainResolver::discover_from_exe(&fake_exe);
        assert_eq!(resolver.bundled_dir, Some(direct_tc));
    }

    #[test]
    fn bundled_cargo_command_pins_rustc_and_prepends_bin_dir() {
        let tc = Toolchain {
            cargo: PathBuf::from("/opt/hipparchia/toolchain/bin/cargo"),
            rustc: PathBuf::from("/opt/hipparchia/toolchain/bin/rustc"),
            rustc_version: "rustc 1.100.1".to_string(),
            source: ToolchainSource::Bundled(PathBuf::from("/opt/hipparchia/toolchain")),
        };
        let cmd = tc.cargo_command();
        let envs: Vec<_> = cmd.get_envs().collect();
        assert!(
            envs.iter().any(|(k, v)| *k == "RUSTC"
                && *v == Some(std::ffi::OsStr::new("/opt/hipparchia/toolchain/bin/rustc"))),
            "RUSTC must point to bundled rustc"
        );
        assert!(
            envs.iter()
                .any(|(k, v)| *k == "RUSTC_WRAPPER" && v.is_none()),
            "RUSTC_WRAPPER must be cleared for bundled toolchains"
        );
        let path_val = envs
            .iter()
            .find_map(|(k, v)| (*k == "PATH").then_some(*v))
            .flatten()
            .expect("PATH must be set");
        let first_entry = std::env::split_paths(path_val).next().expect("first PATH entry");
        assert_eq!(first_entry, PathBuf::from("/opt/hipparchia/toolchain/bin"));
    }
}
