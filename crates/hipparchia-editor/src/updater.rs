//! Signed in-place auto-updater for the Hipparchia Desktop Editor.
//!
//! Design overview:
//! - Background update checks query the GitHub Releases API for
//!   `timrodenbroeker/hipparchia`'s latest published stable release (ignoring drafts
//!   and prereleases) on every app start, when the window regains focus/visibility
//!   (with a 10-minute minimum gap), and once every 24 hours while open (persisting
//!   `update_last_check` in `settings.txt`), plus on demand from the Help overlay.
//! - Each signed release publishes `latest.json` and `latest.json.minisig`, along
//!   with per-platform installers and their `.minisig` signatures.
//! - The editor embeds a single minisign public key (`UPDATE_PUBLIC_KEY`) and
//!   verifies both `latest.json` and the downloaded platform asset (minisign
//!   signature + SHA-256 digest) before installing. There is no unsigned fallback.
//! - Platform installs replace the bundled Rust toolchain and `llama/` directories
//!   alongside the editor binary while leaving user data (`settings.txt`, sketches,
//!   and downloaded Coach models) completely untouched.

use crate::coach_models::{available_disk_space, format_bytes_compact};
use crate::settings::EditorSettings;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Embedded production Ed25519 minisign public key (key ID `B3E05F5858B27799`)
/// used to verify `latest.json` and release assets.
///
/// Signature verification fails closed if the configured key is empty or
/// unparsable, and no unsigned fallback is permitted.
/// See `crates/hipparchia-editor/packaging/UPDATE_SIGNING.md` for key generation
/// and rotation instructions.
pub const UPDATE_PUBLIC_KEY: &str = "RWSZd7JYWF/gs+shZYfB3NGAsXP0muVUpnviSa5Vqu/us+jZCshTIwKz";

/// GitHub repository slug queried for published desktop releases.
pub const GITHUB_REPO: &str = "timrodenbroeker/hipparchia";

/// GitHub Releases API endpoint returning the latest published non-draft, non-prerelease release.
pub const GITHUB_RELEASES_API_URL: &str =
    "https://api.github.com/repos/timrodenbroeker/hipparchia/releases/latest";

/// Fallback GitHub Releases web page opened when manual updates are required.
pub const GITHUB_RELEASES_PAGE_URL: &str =
    "https://github.com/timrodenbroeker/hipparchia/releases/latest";

/// Interval between periodic background update checks while open (24 hours).
pub const UPDATE_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// Minimum gap between focus/visibility-triggered background update checks (10 minutes).
pub const UPDATE_FOCUS_CHECK_MIN_GAP_SECS: u64 = 10 * 60;

/// Compile-time editor version compared against published releases.
pub const CURRENT_APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Debug-only environment variable overrides used for local end-to-end testing
/// against a loopback HTTP server and an ephemeral test keypair.
/// Never active in release builds (`cfg!(not(debug_assertions))`).
#[cfg(debug_assertions)]
pub const ENV_OVERRIDE_RELEASE_API_URL: &str = "HIPPARCHIA_UPDATE_RELEASE_API_URL";
#[cfg(debug_assertions)]
pub const ENV_OVERRIDE_MANIFEST_URL: &str = "HIPPARCHIA_UPDATE_MANIFEST_URL";
#[cfg(debug_assertions)]
pub const ENV_OVERRIDE_PUBKEY: &str = "HIPPARCHIA_UPDATE_PUBKEY";
#[cfg(debug_assertions)]
pub const ENV_OVERRIDE_CURRENT_VERSION: &str = "HIPPARCHIA_UPDATE_CURRENT_VERSION";
#[cfg(debug_assertions)]
pub const ENV_OVERRIDE_INSTALL_TARGET: &str = "HIPPARCHIA_UPDATE_INSTALL_TARGET";

/// Plain user-facing summary paired with full technical details for `[DETAILS]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateError {
    pub summary: String,
    pub details: String,
}

impl UpdateError {
    pub fn new(summary: impl Into<String>, details: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            details: details.into(),
        }
    }
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.summary, self.details)
    }
}

impl std::error::Error for UpdateError {}

/// Single platform installer/archive entry inside `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformAsset {
    pub url: String,
    pub filename: String,
    pub kind: String,
    pub size: u64,
    pub sha256: String,
    pub signature: String,
}

/// Signed release manifest (`latest.json`) published alongside each release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    pub tag: String,
    #[serde(default)]
    pub pub_date: Option<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub release_url: Option<String>,
    pub platforms: BTreeMap<String, PlatformAsset>,
}

/// Verified update available for the running platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: String,
    pub tag: String,
    pub notes: String,
    pub release_url: String,
    pub platform_key: String,
    pub asset: PlatformAsset,
}

/// Detected installation layout for the running editor binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallTarget {
    /// macOS `.app` bundle (`.../Hipparchia Editor.app`).
    MacOsAppBundle { app_dir: PathBuf, writable: bool },
    /// Windows per-user Inno Setup installation (`%LOCALAPPDATA%\Programs\Hipparchia Editor`).
    WindowsInstaller { install_dir: PathBuf },
    /// Windows portable `.zip` directory containing `hipparchia-editor.exe` + `toolchain/`/`llama/`.
    WindowsPortable { install_dir: PathBuf, writable: bool },
    /// Linux extracted or user-local installed directory (`~/.local/opt/hipparchia-editor`).
    LinuxInstallDir { install_dir: PathBuf, writable: bool },
    /// Development build (`cargo run`) or unsupported layout.
    NotInstallable { reason: String },
}

impl InstallTarget {
    /// Returns `true` if in-place install & restart is supported for this installation.
    pub fn can_install_in_place(&self) -> bool {
        match self {
            Self::MacOsAppBundle { writable, .. } => *writable,
            Self::WindowsInstaller { .. } => true,
            Self::WindowsPortable { writable, .. } => *writable,
            Self::LinuxInstallDir { writable, .. } => *writable,
            Self::NotInstallable { .. } => false,
        }
    }

    /// Returns a clear explanation when in-place install is not possible and the user
    /// should open the release page instead.
    pub fn fallback_reason(&self) -> Option<String> {
        match self {
            Self::MacOsAppBundle { app_dir, writable } if !writable => Some(format!(
                "Cannot write to the folder containing {}. Open the release page to install manually.",
                app_dir.display()
            )),
            Self::WindowsPortable {
                install_dir,
                writable,
            } if !writable => Some(format!(
                "Installation folder {} is not writable. Open the release page to update manually.",
                install_dir.display()
            )),
            Self::LinuxInstallDir {
                install_dir,
                writable,
            } if !writable => Some(format!(
                "Installed in a read-only directory ({}). Open the release page to update manually.",
                install_dir.display()
            )),
            Self::NotInstallable { reason } => Some(reason.clone()),
            _ => None,
        }
    }

    /// Directory whose sibling `.update-backup` should be cleaned up on launch.
    pub fn swappable_dir(&self) -> Option<&Path> {
        match self {
            Self::MacOsAppBundle { app_dir, .. } => Some(app_dir.as_path()),
            Self::WindowsPortable { install_dir, .. } => Some(install_dir.as_path()),
            Self::LinuxInstallDir { install_dir, .. } => Some(install_dir.as_path()),
            Self::WindowsInstaller { .. } | Self::NotInstallable { .. } => None,
        }
    }
}

/// Active phase of an in-progress update installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallStage {
    Downloading,
    Verifying,
    Installing,
}

/// What initiated a background or manual update check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateCheckTrigger {
    /// Initial check on application launch (always runs unless disabled or in flight).
    Start,
    /// Window regained focus or visibility after being unfocused, minimized, or hidden.
    FocusRegained,
    /// Periodic check while the application stays open.
    Periodic,
    /// Explicit user click on `[CHECK FOR UPDATES]` (bypasses background off-switches
    /// and rate limits, while still preventing parallel checks).
    Manual,
}

/// Events emitted from background update threads to the UI thread.
#[derive(Debug, Clone)]
pub enum UpdateEvent {
    CheckFinished {
        result: Result<Option<Box<AvailableUpdate>>, UpdateError>,
        checked_at: Option<u64>,
    },
    StageChanged(InstallStage),
    DownloadProgress {
        downloaded_bytes: u64,
        total_bytes: u64,
    },
    InstallCancelled,
    InstallReadyToExit {
        message: String,
    },
    InstallFailed(UpdateError),
}

/// Runtime configuration controlling update source URLs, public key, and target.
#[derive(Debug, Clone)]
pub struct UpdateConfig {
    pub current_version: String,
    pub release_api_url: String,
    pub direct_manifest_url: Option<String>,
    pub public_key_b64: String,
    pub allow_local_http: bool,
    pub install_target: InstallTarget,
    pub updates_dir: PathBuf,
    pub cache_path: PathBuf,
}

impl UpdateConfig {
    /// Builds the active runtime configuration, applying debug-only env var
    /// overrides only when compiled with `debug_assertions`.
    pub fn runtime() -> Self {
        let updates_dir = default_updates_dir();
        let cache_path = updates_dir.join("update-cache.json");
        let mut cfg = Self {
            current_version: CURRENT_APP_VERSION.to_string(),
            release_api_url: GITHUB_RELEASES_API_URL.to_string(),
            direct_manifest_url: None,
            public_key_b64: UPDATE_PUBLIC_KEY.to_string(),
            allow_local_http: false,
            install_target: detect_current_install_target(),
            updates_dir,
            cache_path,
        };

        #[cfg(debug_assertions)]
        {
            if let Ok(val) = std::env::var(ENV_OVERRIDE_RELEASE_API_URL) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    cfg.release_api_url = trimmed.to_string();
                    cfg.allow_local_http = true;
                }
            }
            if let Ok(val) = std::env::var(ENV_OVERRIDE_MANIFEST_URL) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    cfg.direct_manifest_url = Some(trimmed.to_string());
                    cfg.allow_local_http = true;
                }
            }
            if let Ok(val) = std::env::var(ENV_OVERRIDE_PUBKEY) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    cfg.public_key_b64 = trimmed.to_string();
                }
            }
            if let Ok(val) = std::env::var(ENV_OVERRIDE_CURRENT_VERSION) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    cfg.current_version = trimmed.to_string();
                }
            }
            if let Ok(val) = std::env::var(ENV_OVERRIDE_INSTALL_TARGET) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    let target_path = PathBuf::from(trimmed);
                    cfg.install_target = install_target_from_override_path(&target_path);
                }
            }
        }

        cfg
    }

    /// Returns `true` when debug-only test overrides are active.
    pub fn has_debug_override(&self) -> bool {
        #[cfg(debug_assertions)]
        {
            self.direct_manifest_url.is_some()
                || self.release_api_url != GITHUB_RELEASES_API_URL
                || self.public_key_b64 != UPDATE_PUBLIC_KEY
        }
        #[cfg(not(debug_assertions))]
        {
            false
        }
    }
}

/// Default local app data directory for staged update downloads & signed cache:
/// `<data_local_dir>/hipparchia-editor/updates`.
pub fn default_updates_dir() -> PathBuf {
    dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("hipparchia-editor")
        .join("updates")
}

/// Returns the current Unix epoch time in seconds.
pub fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Parses a stable semver version (accepting an optional leading `v`/`V`).
/// Returns `None` for invalid strings or prerelease versions (`-alpha`, `-rc.1`, etc.).
pub fn parse_stable_version(raw: &str) -> Option<Version> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    let parsed = Version::parse(cleaned).ok()?;
    if !parsed.pre.is_empty() {
        return None;
    }
    Some(parsed)
}

/// Returns `true` when `candidate_raw` is a valid stable semver version strictly
/// greater than `current_raw`.
pub fn is_newer_version(current_raw: &str, candidate_raw: &str) -> bool {
    let Some(current) = Version::parse(current_raw.trim().trim_start_matches(['v', 'V'])).ok()
    else {
        return false;
    };
    let Some(candidate) = parse_stable_version(candidate_raw) else {
        return false;
    };
    candidate > current
}

/// Pure decision function for whether an update check should start right now.
///
/// - Never starts a second check while one is already `in_flight`.
/// - When `disabled` is `true` (`--no-update-check` or `update_check=off`), all
///   background triggers (`Start`, `FocusRegained`, `Periodic`) are skipped; an
///   explicit `Manual` click still runs.
/// - `Start` ignores `last_check` and `last_focus_check`.
/// - `FocusRegained` enforces a minimum gap of [`UPDATE_FOCUS_CHECK_MIN_GAP_SECS`]
///   (10 minutes) since `last_focus_check`.
/// - `Periodic` enforces [`UPDATE_CHECK_INTERVAL_SECS`] (24 hours) since `last_check`.
pub fn should_start_update_check(
    trigger: UpdateCheckTrigger,
    disabled: bool,
    now_epoch: u64,
    last_check: Option<u64>,
    last_focus_check: Option<u64>,
    in_flight: bool,
) -> bool {
    if in_flight {
        return false;
    }
    if disabled && trigger != UpdateCheckTrigger::Manual {
        return false;
    }
    match trigger {
        UpdateCheckTrigger::Start | UpdateCheckTrigger::Manual => true,
        UpdateCheckTrigger::FocusRegained => match last_focus_check {
            Some(last) => now_epoch.saturating_sub(last) >= UPDATE_FOCUS_CHECK_MIN_GAP_SECS,
            None => true,
        },
        UpdateCheckTrigger::Periodic => match last_check {
            Some(last) => now_epoch.saturating_sub(last) >= UPDATE_CHECK_INTERVAL_SECS,
            None => true,
        },
    }
}

/// Returns `true` if `candidate_version` matches the user's persisted skipped version.
pub fn is_version_skipped(settings: &EditorSettings, candidate_version: &str) -> bool {
    let Some(skipped) = settings.update_skipped_version.as_deref() else {
        return false;
    };
    let a = skipped.trim().trim_start_matches(['v', 'V']);
    let b = candidate_version.trim().trim_start_matches(['v', 'V']);
    !a.is_empty() && a == b
}

/// Parses a minisign public key from its base64 string (`RW...`).
/// Fails closed if the key is empty, still set to the placeholder, or malformed.
pub fn parse_public_key(pubkey_b64: &str) -> Result<PublicKey, UpdateError> {
    let trimmed = pubkey_b64.trim();
    if trimmed.is_empty() || trimmed == "REPLACE_WITH_PRODUCTION_MINISIGN_PUBLIC_KEY" {
        return Err(UpdateError::new(
            "Update verification key is not configured.",
            "UPDATE_PUBLIC_KEY is unset or still uses the repository placeholder.",
        ));
    }
    PublicKey::from_base64(trimmed).map_err(|e| {
        UpdateError::new(
            "Update verification key is invalid.",
            format!("Failed to decode embedded minisign public key: {e}"),
        )
    })
}

/// Verifies `data` against a minisign signature string using `pubkey`.
pub fn verify_bytes_minisign(
    data: &[u8],
    signature_text: &str,
    pubkey: &PublicKey,
) -> Result<(), UpdateError> {
    let sig_trimmed = signature_text.trim();
    if sig_trimmed.is_empty() {
        return Err(UpdateError::new(
            "Update signature is missing.",
            "Expected a minisign signature, but the signature string was empty.",
        ));
    }
    let sig = Signature::decode(sig_trimmed).map_err(|e| {
        UpdateError::new(
            "Update signature is malformed.",
            format!("Failed to decode minisign signature: {e}"),
        )
    })?;
    pubkey.verify(data, &sig, true).map_err(|e| {
        UpdateError::new(
            "Update signature verification failed.",
            format!("Minisign signature did not verify against the embedded public key: {e}"),
        )
    })
}

/// Verifies a file on disk against a minisign signature using constant-memory
/// streaming verification for pre-hashed signatures (with legacy fallback).
pub fn verify_file_minisign(
    path: &Path,
    signature_text: &str,
    pubkey: &PublicKey,
) -> Result<(), UpdateError> {
    let sig_trimmed = signature_text.trim();
    if sig_trimmed.is_empty() {
        return Err(UpdateError::new(
            "Update asset signature is missing.",
            "The release manifest did not provide a minisign signature for this asset.",
        ));
    }
    let sig = Signature::decode(sig_trimmed).map_err(|e| {
        UpdateError::new(
            "Update asset signature is malformed.",
            format!("Failed to decode asset minisign signature: {e}"),
        )
    })?;

    match pubkey.verify_stream(&sig) {
        Ok(mut verifier) => {
            let mut file = File::open(path).map_err(|e| {
                UpdateError::new(
                    "Could not open downloaded update for verification.",
                    format!("Failed to open {}: {e}", path.display()),
                )
            })?;
            let mut buf = vec![0u8; 256 * 1024];
            loop {
                let n = file.read(&mut buf).map_err(|e| {
                    UpdateError::new(
                        "Could not read downloaded update for verification.",
                        format!("Failed reading {}: {e}", path.display()),
                    )
                })?;
                if n == 0 {
                    break;
                }
                verifier.update(&buf[..n]);
            }
            verifier.finalize().map_err(|e| {
                UpdateError::new(
                    "Update signature verification failed.",
                    format!(
                        "Asset {} failed minisign verification: {e}",
                        path.display()
                    ),
                )
            })
        }
        Err(minisign_verify::Error::UnsupportedLegacyMode) => {
            let bytes = fs::read(path).map_err(|e| {
                UpdateError::new(
                    "Could not read downloaded update for verification.",
                    format!("Failed to read {}: {e}", path.display()),
                )
            })?;
            pubkey.verify(&bytes, &sig, true).map_err(|e| {
                UpdateError::new(
                    "Update signature verification failed.",
                    format!(
                        "Asset {} failed legacy minisign verification: {e}",
                        path.display()
                    ),
                )
            })
        }
        Err(e) => Err(UpdateError::new(
            "Update signature verification failed.",
            format!("Failed initializing minisign verifier: {e}"),
        )),
    }
}

/// Verifies `manifest_bytes` with `manifest_sig_text` and parses `UpdateManifest`.
/// Refuses any unsigned, tampered, wrong-key, or malformed manifest.
pub fn verify_manifest_and_parse(
    manifest_bytes: &[u8],
    manifest_sig_text: &str,
    pubkey: &PublicKey,
) -> Result<UpdateManifest, UpdateError> {
    verify_bytes_minisign(manifest_bytes, manifest_sig_text, pubkey)?;
    let manifest: UpdateManifest = serde_json::from_slice(manifest_bytes).map_err(|e| {
        UpdateError::new(
            "Update manifest is invalid.",
            format!("Failed to parse verified latest.json: {e}"),
        )
    })?;
    if parse_stable_version(&manifest.version).is_none() {
        return Err(UpdateError::new(
            "Update manifest version is invalid.",
            format!(
                "Manifest version '{}' is not a valid stable semver version.",
                manifest.version
            ),
        ));
    }
    Ok(manifest)
}

/// Validates that an update download URL uses HTTPS (allowing loopback HTTP only
/// when `allow_local_http` is set in tests or debug-only local simulation).
pub fn validate_update_url(url: &str, allow_local_http: bool) -> Result<(), UpdateError> {
    let trimmed = url.trim();
    if trimmed.starts_with("https://") {
        return Ok(());
    }
    if allow_local_http
        && (trimmed.starts_with("http://127.0.0.1:")
            || trimmed.starts_with("http://localhost:")
            || trimmed.starts_with("http://[::1]:"))
    {
        return Ok(());
    }
    Err(UpdateError::new(
        "Update download URL is not secure.",
        format!("Refusing non-HTTPS update URL: {trimmed}"),
    ))
}

/// Validates that a SHA-256 hex digest is exactly 64 hex characters.
pub fn is_valid_sha256_hex(hex: &str) -> bool {
    let s = hex.trim();
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Returns candidate platform keys in `latest.json` for a given OS, arch, and install mode.
pub fn candidate_platform_keys_for(
    os: &str,
    arch: &str,
    is_windows_portable: bool,
) -> Vec<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => vec!["darwin-aarch64"],
        ("macos", "x86_64") => vec!["darwin-x86_64"],
        ("windows", "x86_64") => {
            if is_windows_portable {
                vec!["windows-x86_64-portable", "windows-x86_64"]
            } else {
                vec!["windows-x86_64"]
            }
        }
        ("linux", "x86_64") => vec!["linux-x86_64"],
        _ => Vec::new(),
    }
}

/// Selects and validates the platform asset from a verified `UpdateManifest`.
pub fn select_platform_asset(
    manifest: &UpdateManifest,
    os: &str,
    arch: &str,
    is_windows_portable: bool,
    allow_local_http: bool,
) -> Result<(String, PlatformAsset), UpdateError> {
    let keys = candidate_platform_keys_for(os, arch, is_windows_portable);
    for key in &keys {
        if let Some(asset) = manifest.platforms.get(*key) {
            validate_update_url(&asset.url, allow_local_http)?;
            if asset.filename.trim().is_empty()
                || asset.filename.contains('/')
                || asset.filename.contains('\\')
                || asset.filename.contains("..")
            {
                return Err(UpdateError::new(
                    "Update manifest asset filename is invalid.",
                    format!("Invalid asset filename '{}' for platform '{key}'.", asset.filename),
                ));
            }
            if asset.size == 0 {
                return Err(UpdateError::new(
                    "Update manifest asset size is invalid.",
                    format!("Asset '{}' reported size 0.", asset.filename),
                ));
            }
            if !is_valid_sha256_hex(&asset.sha256) {
                return Err(UpdateError::new(
                    "Update manifest SHA-256 is invalid.",
                    format!("Asset '{}' has invalid sha256 '{}'.", asset.filename, asset.sha256),
                ));
            }
            if asset.signature.trim().is_empty() {
                return Err(UpdateError::new(
                    "Update asset signature is missing.",
                    format!("Asset '{}' has no minisign signature in manifest.", asset.filename),
                ));
            }
            return Ok(((*key).to_string(), asset.clone()));
        }
    }
    Err(UpdateError::new(
        "No update package available for this platform.",
        format!(
            "Manifest v{} has no matching platform entry for {os}/{arch} (tried {:?}).",
            manifest.version, keys
        ),
    ))
}

/// Detects the installation layout for the currently running executable.
pub fn detect_current_install_target() -> InstallTarget {
    let Ok(exe) = std::env::current_exe() else {
        return InstallTarget::NotInstallable {
            reason: "Could not determine the running executable path.".to_string(),
        };
    };
    detect_install_target_from_exe(&exe, std::env::consts::OS)
}

/// Detects the installation layout from an explicit executable path and OS name.
pub fn detect_install_target_from_exe(exe_path: &Path, os: &str) -> InstallTarget {
    match os {
        "macos" => {
            if let Some(app_dir) = find_enclosing_macos_app(exe_path) {
                let writable = app_dir.parent().is_some_and(is_dir_writable);
                InstallTarget::MacOsAppBundle { app_dir, writable }
            } else {
                InstallTarget::NotInstallable {
                    reason: "Running outside a macOS .app bundle (source build). Download the new release from GitHub or rebuild from source.".to_string(),
                }
            }
        }
        "windows" => {
            let Some(exe_dir) = exe_path.parent() else {
                return InstallTarget::NotInstallable {
                    reason: "Could not locate the editor installation folder.".to_string(),
                };
            };
            if is_inno_setup_install_dir(exe_dir) {
                InstallTarget::WindowsInstaller {
                    install_dir: exe_dir.to_path_buf(),
                }
            } else if has_bundled_runtime_dirs(exe_dir) {
                let writable =
                    is_dir_writable(exe_dir) && exe_dir.parent().is_some_and(is_dir_writable);
                InstallTarget::WindowsPortable {
                    install_dir: exe_dir.to_path_buf(),
                    writable,
                }
            } else {
                InstallTarget::NotInstallable {
                    reason: "Running from a source/development build. Download the Windows installer from GitHub to enable in-app updates.".to_string(),
                }
            }
        }
        "linux" => {
            let resolved = fs::canonicalize(exe_path).unwrap_or_else(|_| exe_path.to_path_buf());
            let Some(exe_dir) = resolved.parent() else {
                return InstallTarget::NotInstallable {
                    reason: "Could not locate the editor installation directory.".to_string(),
                };
            };
            if has_bundled_runtime_dirs(exe_dir) {
                let writable =
                    is_dir_writable(exe_dir) && exe_dir.parent().is_some_and(is_dir_writable);
                InstallTarget::LinuxInstallDir {
                    install_dir: exe_dir.to_path_buf(),
                    writable,
                }
            } else {
                InstallTarget::NotInstallable {
                    reason: "Running from a source/development build. Download the Linux release archive from GitHub or rebuild from source.".to_string(),
                }
            }
        }
        other => InstallTarget::NotInstallable {
            reason: format!("Automatic installation is not supported on '{other}'."),
        },
    }
}

#[cfg(debug_assertions)]
fn install_target_from_override_path(path: &Path) -> InstallTarget {
    if cfg!(target_os = "macos")
        && path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    {
        let writable = path.parent().is_some_and(is_dir_writable);
        InstallTarget::MacOsAppBundle {
            app_dir: path.to_path_buf(),
            writable,
        }
    } else if cfg!(target_os = "windows") {
        if is_inno_setup_install_dir(path) {
            InstallTarget::WindowsInstaller {
                install_dir: path.to_path_buf(),
            }
        } else {
            let writable = is_dir_writable(path) && path.parent().is_some_and(is_dir_writable);
            InstallTarget::WindowsPortable {
                install_dir: path.to_path_buf(),
                writable,
            }
        }
    } else {
        let writable = is_dir_writable(path) && path.parent().is_some_and(is_dir_writable);
        InstallTarget::LinuxInstallDir {
            install_dir: path.to_path_buf(),
            writable,
        }
    }
}

fn find_enclosing_macos_app(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    if macos_dir.file_name().and_then(|n| n.to_str()) != Some("MacOS") {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name().and_then(|n| n.to_str()) != Some("Contents") {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    let ext = app_dir.extension().and_then(|e| e.to_str())?;
    if ext.eq_ignore_ascii_case("app") {
        Some(app_dir.to_path_buf())
    } else {
        None
    }
}

fn is_inno_setup_install_dir(dir: &Path) -> bool {
    dir.join("unins000.exe").is_file() || dir.join("unins001.exe").is_file()
}

fn has_bundled_runtime_dirs(dir: &Path) -> bool {
    dir.join("toolchain").is_dir() || dir.join("llama").is_dir()
}

/// Probes whether `dir` is writable by the current user without leaving stray files.
pub fn is_dir_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe = dir.join(format!(
        ".hipparchia-write-probe-{}-{}",
        std::process::id(),
        unix_now_secs()
    ));
    match File::create(&probe) {
        Ok(f) => {
            drop(f);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Computes the sibling backup path used during atomic directory replacement.
pub fn backup_path_for(target_dir: &Path) -> Option<PathBuf> {
    let parent = target_dir.parent()?;
    let name = target_dir.file_name()?.to_string_lossy();
    Some(parent.join(format!(".{name}.update-backup")))
}

/// Atomically replaces `current_dir` with `staged_new_dir` (which must live on the
/// same filesystem, ideally in `current_dir.parent()`), leaving a backup at
/// `backup_path_for(current_dir)` until the updated application launches cleanly.
pub fn swap_directory_atomic(
    current_dir: &Path,
    staged_new_dir: &Path,
) -> Result<PathBuf, UpdateError> {
    if !current_dir.is_dir() {
        return Err(UpdateError::new(
            "Current installation directory not found.",
            format!("Expected directory at {}", current_dir.display()),
        ));
    }
    if !staged_new_dir.is_dir() {
        return Err(UpdateError::new(
            "Staged update directory not found.",
            format!("Expected staged directory at {}", staged_new_dir.display()),
        ));
    }
    let backup_dir = backup_path_for(current_dir).ok_or_else(|| {
        UpdateError::new(
            "Cannot determine backup path for installation.",
            format!("Invalid target directory path: {}", current_dir.display()),
        )
    })?;

    if backup_dir.exists() {
        fs::remove_dir_all(&backup_dir).map_err(|e| {
            UpdateError::new(
                "Could not clear previous update backup.",
                format!("Failed removing {}: {e}", backup_dir.display()),
            )
        })?;
    }

    fs::rename(current_dir, &backup_dir).map_err(|e| {
        UpdateError::new(
            "Could not move current installation out of the way.",
            format!(
                "Failed renaming {} -> {}: {e}",
                current_dir.display(),
                backup_dir.display()
            ),
        )
    })?;

    if let Err(e) = fs::rename(staged_new_dir, current_dir) {
        // Attempt rollback immediately so the existing installation stays intact.
        let rollback_note = match fs::rename(&backup_dir, current_dir) {
            Ok(()) => "Rolled back to previous installation.".to_string(),
            Err(rb_err) => format!(
                "Rollback also failed ({rb_err}); backup remains at {}.",
                backup_dir.display()
            ),
        };
        return Err(UpdateError::new(
            "Could not move updated application into place.",
            format!(
                "Failed renaming {} -> {}: {e}. {rollback_note}",
                staged_new_dir.display(),
                current_dir.display()
            ),
        ));
    }

    Ok(backup_dir)
}

/// Removes the leftover `.update-backup` sibling directory after the updated
/// application has launched successfully.
pub fn cleanup_update_backup(target_dir: &Path) -> bool {
    let Some(backup_dir) = backup_path_for(target_dir) else {
        return false;
    };
    if backup_dir.exists() {
        if let Err(err) = fs::remove_dir_all(&backup_dir) {
            eprintln!(
                "hipparchia-editor updater: failed to clean up backup {}: {err}",
                backup_dir.display()
            );
            return false;
        }
        return true;
    }
    false
}

/// Spawns a background thread on startup to clean up any leftover `.update-backup`
/// directory from a completed in-place update.
pub fn spawn_cleanup_stale_backup_on_launch() {
    let target = detect_current_install_target();
    if let Some(dir) = target.swappable_dir().map(Path::to_path_buf) {
        let _ = thread::Builder::new()
            .name("hipparchia-update-cleanup".to_string())
            .spawn(move || {
                cleanup_update_backup(&dir);
            });
    }
}

/// GitHub Releases API JSON response (subset of fields we inspect).
#[derive(Debug, Deserialize)]
struct GithubReleaseResponse {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    assets: Vec<GithubReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubReleaseAsset {
    name: String,
    browser_download_url: String,
}

/// Local signed cache stored in `update-cache.json` so reopening within 24 hours
/// does not re-query GitHub yet still cryptographically verifies the manifest.
#[derive(Debug, Serialize, Deserialize)]
struct SignedUpdateCache {
    manifest_json: String,
    manifest_sig: String,
    release_notes_override: Option<String>,
    release_url_override: Option<String>,
}

fn build_http_agent(recv_body_timeout: Option<Duration>) -> ureq::Agent {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(recv_body_timeout)
        .build()
        .into()
}

fn fetch_url_bytes(agent: &ureq::Agent, url: &str, max_bytes: usize) -> Result<Vec<u8>, UpdateError> {
    let resp = agent
        .get(url)
        .header("User-Agent", &format!("hipparchia-editor/{CURRENT_APP_VERSION}"))
        .header("Accept", "application/vnd.github+json, application/octet-stream, */*")
        .call()
        .map_err(|e| {
            UpdateError::new(
                "Could not contact update server.",
                format!("HTTP GET {url} failed: {e}"),
            )
        })?;

    let mut out = Vec::new();
    let mut reader = resp.into_body().into_reader().take((max_bytes + 1) as u64);
    reader.read_to_end(&mut out).map_err(|e| {
        UpdateError::new(
            "Failed reading update response.",
            format!("Error reading body from {url}: {e}"),
        )
    })?;
    if out.len() > max_bytes {
        return Err(UpdateError::new(
            "Update metadata response was unexpectedly large.",
            format!("Response from {url} exceeded {max_bytes} bytes."),
        ));
    }
    Ok(out)
}

/// Loads and cryptographically re-verifies any locally cached signed update.
pub fn load_cached_update(
    config: &UpdateConfig,
    settings: &EditorSettings,
) -> Option<AvailableUpdate> {
    let raw = fs::read_to_string(&config.cache_path).ok()?;
    let cached: SignedUpdateCache = serde_json::from_str(&raw).ok()?;
    let pubkey = parse_public_key(&config.public_key_b64).ok()?;
    let manifest =
        verify_manifest_and_parse(cached.manifest_json.as_bytes(), &cached.manifest_sig, &pubkey)
            .ok()?;
    available_update_from_manifest(
        manifest,
        cached.release_notes_override,
        cached.release_url_override,
        config,
        settings,
    )
    .ok()
    .flatten()
}

fn save_signed_cache(
    cache_path: &Path,
    manifest_bytes: &[u8],
    manifest_sig: &str,
    release_notes_override: Option<String>,
    release_url_override: Option<String>,
) {
    let Ok(manifest_json) = String::from_utf8(manifest_bytes.to_vec()) else {
        return;
    };
    let entry = SignedUpdateCache {
        manifest_json,
        manifest_sig: manifest_sig.to_string(),
        release_notes_override,
        release_url_override,
    };
    if let Some(parent) = cache_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&entry) {
        let _ = fs::write(cache_path, text);
    }
}

fn available_update_from_manifest(
    manifest: UpdateManifest,
    release_notes_override: Option<String>,
    release_url_override: Option<String>,
    config: &UpdateConfig,
    settings: &EditorSettings,
) -> Result<Option<AvailableUpdate>, UpdateError> {
    if !is_newer_version(&config.current_version, &manifest.version) {
        return Ok(None);
    }
    if is_version_skipped(settings, &manifest.version) {
        return Ok(None);
    }
    let is_win_portable = matches!(config.install_target, InstallTarget::WindowsPortable { .. });
    let (platform_key, asset) = select_platform_asset(
        &manifest,
        std::env::consts::OS,
        std::env::consts::ARCH,
        is_win_portable,
        config.allow_local_http,
    )?;

    let notes = release_notes_override
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| manifest.notes.clone());
    let release_url = release_url_override
        .or(manifest.release_url)
        .unwrap_or_else(|| GITHUB_RELEASES_PAGE_URL.to_string());

    Ok(Some(AvailableUpdate {
        version: manifest.version.trim_start_matches(['v', 'V']).to_string(),
        tag: manifest.tag,
        notes,
        release_url,
        platform_key,
        asset,
    }))
}

/// Checks for a signed, verified update synchronously.
///
/// Returns `Ok(Some(update))` when a newer, non-skipped, validly signed release exists
/// for this platform, `Ok(None)` when up to date or skipped, or `Err` on network/verification error.
pub fn check_for_update_now(
    config: &UpdateConfig,
    settings: &EditorSettings,
) -> Result<Option<AvailableUpdate>, UpdateError> {
    let pubkey = parse_public_key(&config.public_key_b64)?;
    let agent = build_http_agent(Some(Duration::from_secs(30)));

    let (manifest_bytes, manifest_sig_text, release_notes_override, release_url_override, expected_tag) =
        if let Some(manifest_url) = config.direct_manifest_url.as_deref() {
            validate_update_url(manifest_url, config.allow_local_http)?;
            let sig_url = format!("{manifest_url}.minisig");
            validate_update_url(&sig_url, config.allow_local_http)?;
            let manifest_bytes = fetch_url_bytes(&agent, manifest_url, 2 * 1024 * 1024)?;
            let sig_bytes = fetch_url_bytes(&agent, &sig_url, 16 * 1024)?;
            let sig_text = String::from_utf8(sig_bytes).map_err(|e| {
                UpdateError::new(
                    "Manifest signature is not valid UTF-8.",
                    format!("Failed decoding {sig_url}: {e}"),
                )
            })?;
            (manifest_bytes, sig_text, None, None, None)
        } else {
            validate_update_url(&config.release_api_url, config.allow_local_http)?;
            let api_bytes = fetch_url_bytes(&agent, &config.release_api_url, 2 * 1024 * 1024)?;
            let release: GithubReleaseResponse =
                serde_json::from_slice(&api_bytes).map_err(|e| {
                    UpdateError::new(
                        "Invalid response from GitHub Releases API.",
                        format!("Failed to parse releases JSON: {e}"),
                    )
                })?;

            if release.draft || release.prerelease {
                return Ok(None);
            }
            if !is_newer_version(&config.current_version, &release.tag_name) {
                let _ = fs::remove_file(&config.cache_path);
                return Ok(None);
            }
            if is_version_skipped(settings, &release.tag_name) {
                return Ok(None);
            }

            let manifest_asset = release
                .assets
                .iter()
                .find(|a| a.name == "latest.json")
                .ok_or_else(|| {
                    UpdateError::new(
                        "Release is missing update manifest.",
                        format!(
                            "Release {} does not contain latest.json (unsigned release).",
                            release.tag_name
                        ),
                    )
                })?;
            let sig_asset = release
                .assets
                .iter()
                .find(|a| a.name == "latest.json.minisig")
                .ok_or_else(|| {
                    UpdateError::new(
                        "Release is missing update manifest signature.",
                        format!(
                            "Release {} does not contain latest.json.minisig (unsigned release).",
                            release.tag_name
                        ),
                    )
                })?;

            validate_update_url(&manifest_asset.browser_download_url, config.allow_local_http)?;
            validate_update_url(&sig_asset.browser_download_url, config.allow_local_http)?;

            let manifest_bytes =
                fetch_url_bytes(&agent, &manifest_asset.browser_download_url, 2 * 1024 * 1024)?;
            let sig_bytes =
                fetch_url_bytes(&agent, &sig_asset.browser_download_url, 16 * 1024)?;
            let sig_text = String::from_utf8(sig_bytes).map_err(|e| {
                UpdateError::new(
                    "Manifest signature is not valid UTF-8.",
                    format!("Failed decoding latest.json.minisig: {e}"),
                )
            })?;

            (
                manifest_bytes,
                sig_text,
                release.body,
                release.html_url,
                Some(release.tag_name),
            )
        };

    let manifest = verify_manifest_and_parse(&manifest_bytes, &manifest_sig_text, &pubkey)?;

    if let Some(tag) = expected_tag {
        let tag_ver = parse_stable_version(&tag);
        let manifest_ver = parse_stable_version(&manifest.version);
        if tag_ver != manifest_ver {
            return Err(UpdateError::new(
                "Update manifest version mismatch.",
                format!(
                    "Release tag '{tag}' does not match signed manifest version '{}'.",
                    manifest.version
                ),
            ));
        }
    }

    let available = available_update_from_manifest(
        manifest,
        release_notes_override.clone(),
        release_url_override.clone(),
        config,
        settings,
    )?;

    if available.is_some() {
        save_signed_cache(
            &config.cache_path,
            &manifest_bytes,
            &manifest_sig_text,
            release_notes_override,
            release_url_override,
        );
    } else {
        let _ = fs::remove_file(&config.cache_path);
    }

    Ok(available)
}

/// Spawns a non-blocking background update check thread.
///
/// Returns `Ok(())` when the thread was spawned, or `Err` if the OS refused to
/// create the thread. Offline and API errors are logged to stderr and delivered via
/// `UpdateEvent::CheckFinished` so callers can stay silent for background checks or
/// surface an explicit message for manual checks.
pub fn spawn_update_check(
    config: UpdateConfig,
    settings: EditorSettings,
    tx: Sender<UpdateEvent>,
    on_wake: impl Fn() + Send + 'static,
) -> Result<(), UpdateError> {
    thread::Builder::new()
        .name("hipparchia-update-check".to_string())
        .spawn(move || {
            let now = unix_now_secs();
            match check_for_update_now(&config, &settings) {
                Ok(update) => {
                    let _ = tx.send(UpdateEvent::CheckFinished {
                        result: Ok(update.map(Box::new)),
                        checked_at: Some(now),
                    });
                    on_wake();
                }
                Err(err) => {
                    // Offline, unconfigured key, unsigned release, or API errors stay silent
                    // for background checks; manual checks display the returned error.
                    eprintln!("hipparchia-editor updater: check skipped/failed: {err}");
                    let _ = tx.send(UpdateEvent::CheckFinished {
                        result: Err(err),
                        checked_at: None,
                    });
                    on_wake();
                }
            }
        })
        .map(|_| ())
        .map_err(|e| {
            UpdateError::new(
                "Could not start update check.",
                format!("Failed spawning update check thread: {e}"),
            )
        })
}

/// Downloads `asset` into `updates_dir`, verifying both SHA-256 and minisign signature.
///
/// Cleans up partial/unverified files on cancellation or verification failure.
pub fn download_and_verify_asset<F>(
    updates_dir: &Path,
    asset: &PlatformAsset,
    pubkey: &PublicKey,
    allow_local_http: bool,
    cancel_flag: &AtomicBool,
    mut on_progress: F,
) -> Result<PathBuf, UpdateError>
where
    F: FnMut(u64, u64),
{
    if cancel_flag.load(Ordering::Relaxed) {
        return Err(UpdateError::new("Update cancelled.", "Cancelled before download started."));
    }

    validate_update_url(&asset.url, allow_local_http)?;
    if !is_valid_sha256_hex(&asset.sha256) {
        return Err(UpdateError::new(
            "Update manifest SHA-256 is invalid.",
            format!("Invalid expected SHA-256: {}", asset.sha256),
        ));
    }

    fs::create_dir_all(updates_dir).map_err(|e| {
        UpdateError::new(
            "Could not create temporary update folder.",
            format!("Failed creating {}: {e}", updates_dir.display()),
        )
    })?;

    // Require enough space for download + unpacked bundle headroom.
    let needed = asset
        .size
        .saturating_mul(2)
        .saturating_add(64 * 1024 * 1024);
    if let Some(avail) = available_disk_space(updates_dir) {
        if avail < needed {
            return Err(UpdateError::new(
                "Not enough free disk space for the update.",
                format!(
                    "{} free on {}, need at least {}.",
                    format_bytes_compact(avail),
                    updates_dir.display(),
                    format_bytes_compact(needed)
                ),
            ));
        }
    }

    let final_path = updates_dir.join(&asset.filename);
    let part_path = updates_dir.join(format!("{}.part", asset.filename));
    let _ = fs::remove_file(&part_path);

    let agent = build_http_agent(None);
    let resp = agent
        .get(&asset.url)
        .header("User-Agent", &format!("hipparchia-editor/{CURRENT_APP_VERSION}"))
        .call()
        .map_err(|e| {
            UpdateError::new(
                "Could not download update.",
                format!("HTTP GET {} failed: {e}", asset.url),
            )
        })?;

    let total_bytes = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(asset.size);

    let mut file = File::create(&part_path).map_err(|e| {
        UpdateError::new(
            "Could not write update file.",
            format!("Failed creating {}: {e}", part_path.display()),
        )
    })?;

    let mut reader = resp.into_body().into_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();

    on_progress(0, total_bytes);

    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            drop(file);
            let _ = fs::remove_file(&part_path);
            return Err(UpdateError::new("Update cancelled.", "Cancelled during download."));
        }

        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(&part_path);
                return Err(UpdateError::new(
                    "Update download was interrupted.",
                    format!("Stream read error from {}: {e}", asset.url),
                ));
            }
        };

        if let Err(e) = file.write_all(&buf[..n]) {
            drop(file);
            let _ = fs::remove_file(&part_path);
            return Err(UpdateError::new(
                "Failed writing update to disk.",
                format!("Write error on {}: {e}", part_path.display()),
            ));
        }

        hasher.update(&buf[..n]);
        downloaded = downloaded.saturating_add(n as u64);

        if last_emit.elapsed() >= Duration::from_millis(60) {
            on_progress(downloaded, total_bytes);
            last_emit = Instant::now();
        }
    }

    if let Err(e) = file.flush() {
        drop(file);
        let _ = fs::remove_file(&part_path);
        return Err(UpdateError::new(
            "Failed finalizing downloaded update.",
            format!("Flush error on {}: {e}", part_path.display()),
        ));
    }
    drop(file);
    on_progress(downloaded, total_bytes);

    if cancel_flag.load(Ordering::Relaxed) {
        let _ = fs::remove_file(&part_path);
        return Err(UpdateError::new("Update cancelled.", "Cancelled before verification."));
    }

    // 1. Verify SHA-256 digest
    let actual_sha = hex_lower(&hasher.finalize());
    let expected_sha = asset.sha256.trim().to_ascii_lowercase();
    if actual_sha != expected_sha {
        let _ = fs::remove_file(&part_path);
        return Err(UpdateError::new(
            "Downloaded update failed checksum verification.",
            format!(
                "SHA-256 mismatch for {}: expected {expected_sha}, got {actual_sha}.",
                asset.filename
            ),
        ));
    }

    // 2. Verify minisign signature against embedded public key
    if let Err(err) = verify_file_minisign(&part_path, &asset.signature, pubkey) {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path).map_err(|e| {
        let _ = fs::remove_file(&part_path);
        UpdateError::new(
            "Could not finalize verified update file.",
            format!(
                "Failed renaming {} -> {}: {e}",
                part_path.display(),
                final_path.display()
            ),
        )
    })?;

    Ok(final_path)
}

/// Safely extracts a `.zip` archive into `dest_dir`, rejecting path traversal.
/// Unwraps a single top-level directory if present.
pub fn extract_zip_safe(archive_path: &Path, dest_dir: &Path) -> Result<PathBuf, UpdateError> {
    fs::create_dir_all(dest_dir).map_err(|e| {
        UpdateError::new(
            "Could not prepare update extraction folder.",
            format!("Failed creating {}: {e}", dest_dir.display()),
        )
    })?;

    let file = File::open(archive_path).map_err(|e| {
        UpdateError::new(
            "Could not open update archive.",
            format!("Failed opening {}: {e}", archive_path.display()),
        )
    })?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| {
        UpdateError::new(
            "Update ZIP archive is invalid.",
            format!("Failed reading ZIP {}: {e}", archive_path.display()),
        )
    })?;

    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx).map_err(|e| {
            UpdateError::new(
                "Could not read entry from update archive.",
                format!("ZIP entry #{idx} error: {e}"),
            )
        })?;
        let Some(rel_path) = entry.enclosed_name() else {
            return Err(UpdateError::new(
                "Update archive contains an unsafe path.",
                format!("Rejected unsafe ZIP path: {:?}", entry.name()),
            ));
        };
        let out_path = dest_dir.join(&rel_path);

        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| {
                UpdateError::new(
                    "Failed extracting update directory.",
                    format!("Failed creating {}: {e}", out_path.display()),
                )
            })?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    UpdateError::new(
                        "Failed extracting update file.",
                        format!("Failed creating parent {}: {e}", parent.display()),
                    )
                })?;
            }
            let mut out_file = File::create(&out_path).map_err(|e| {
                UpdateError::new(
                    "Failed extracting update file.",
                    format!("Failed creating {}: {e}", out_path.display()),
                )
            })?;
            io::copy(&mut entry, &mut out_file).map_err(|e| {
                UpdateError::new(
                    "Failed extracting update file.",
                    format!("Copy error for {}: {e}", out_path.display()),
                )
            })?;
            #[cfg(unix)]
            if let Some(mode) = entry.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(mode));
            }
        }
    }

    Ok(unwrap_single_top_dir(dest_dir))
}

/// Safely extracts a `.tar.xz` archive into `dest_dir`, rejecting path traversal.
/// Unwraps a single top-level directory if present.
pub fn extract_tar_xz_safe(archive_path: &Path, dest_dir: &Path) -> Result<PathBuf, UpdateError> {
    fs::create_dir_all(dest_dir).map_err(|e| {
        UpdateError::new(
            "Could not prepare update extraction folder.",
            format!("Failed creating {}: {e}", dest_dir.display()),
        )
    })?;

    let temp_tar = dest_dir.join(".hipparchia-update.tar");
    {
        let input = File::open(archive_path).map_err(|e| {
            UpdateError::new(
                "Could not open update archive.",
                format!("Failed opening {}: {e}", archive_path.display()),
            )
        })?;
        let mut reader = BufReader::new(input);
        let mut tar_out = File::create(&temp_tar).map_err(|e| {
            UpdateError::new(
                "Could not prepare decompressed update archive.",
                format!("Failed creating {}: {e}", temp_tar.display()),
            )
        })?;
        if let Err(e) = lzma_rs::xz_decompress(&mut reader, &mut tar_out) {
            drop(tar_out);
            let _ = fs::remove_file(&temp_tar);
            return Err(UpdateError::new(
                "Failed decompressing .tar.xz update archive.",
                format!("XZ decompression failed for {}: {e}", archive_path.display()),
            ));
        }
    }

    let unpack_result = unpack_tar_safe(&temp_tar, dest_dir);
    let _ = fs::remove_file(&temp_tar);
    unpack_result?;

    Ok(unwrap_single_top_dir(dest_dir))
}

fn unpack_tar_safe(tar_path: &Path, dest_dir: &Path) -> Result<(), UpdateError> {
    let tar_file = File::open(tar_path).map_err(|e| {
        UpdateError::new(
            "Could not open decompressed update archive.",
            format!("Failed opening {}: {e}", tar_path.display()),
        )
    })?;
    let mut archive = tar::Archive::new(tar_file);
    let entries = archive.entries().map_err(|e| {
        UpdateError::new(
            "Update tar archive is invalid.",
            format!("Failed reading tar entries: {e}"),
        )
    })?;

    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| {
            UpdateError::new(
                "Update tar archive entry is invalid.",
                format!("Failed reading tar entry: {e}"),
            )
        })?;
        let rel_path = entry
            .path()
            .map_err(|e| {
                UpdateError::new(
                    "Update archive contains an invalid path.",
                    format!("Failed decoding tar entry path: {e}"),
                )
            })?
            .into_owned();

        if !is_safe_relative_path(&rel_path) {
            return Err(UpdateError::new(
                "Update archive contains an unsafe path.",
                format!("Rejected unsafe tar entry path: {}", rel_path.display()),
            ));
        }

        if entry.header().entry_type().is_symlink() || entry.header().entry_type().is_hard_link() {
            if let Ok(Some(link_target)) = entry.link_name() {
                if link_target.is_absolute()
                    || link_target
                        .components()
                        .any(|c| matches!(c, Component::ParentDir))
                {
                    return Err(UpdateError::new(
                        "Update archive contains an unsafe link.",
                        format!(
                            "Rejected unsafe tar link {} -> {}",
                            rel_path.display(),
                            link_target.display()
                        ),
                    ));
                }
            }
        }

        entry.unpack_in(dest_dir).map_err(|e| {
            UpdateError::new(
                "Failed extracting update archive.",
                format!("Failed unpacking {}: {e}", rel_path.display()),
            )
        })?;
    }

    Ok(())
}

fn is_safe_relative_path(path: &Path) -> bool {
    if path.is_absolute() {
        return false;
    }
    for comp in path.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

fn unwrap_single_top_dir(dir: &Path) -> PathBuf {
    let Ok(entries) = fs::read_dir(dir) else {
        return dir.to_path_buf();
    };
    let items: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| !name.starts_with('.'))
        })
        .collect();
    if items.len() == 1 && items[0].is_dir() {
        items[0].clone()
    } else {
        dir.to_path_buf()
    }
}

/// Installs a verified update asset in place and optionally schedules a relaunch.
pub fn install_verified_asset(
    verified_asset_path: &Path,
    install_target: &InstallTarget,
    updates_dir: &Path,
    relaunch: bool,
) -> Result<String, UpdateError> {
    match install_target {
        InstallTarget::MacOsAppBundle { app_dir, writable } => {
            if !writable {
                return Err(UpdateError::new(
                    "Cannot write to installation folder.",
                    format!(
                        "Parent directory of {} is not writable.",
                        app_dir.display()
                    ),
                ));
            }
            install_macos_dmg(verified_asset_path, app_dir, updates_dir, relaunch)
        }
        InstallTarget::WindowsInstaller { .. } => {
            install_windows_setup_exe(verified_asset_path, relaunch)
        }
        InstallTarget::WindowsPortable {
            install_dir,
            writable,
        } => {
            if !writable {
                return Err(UpdateError::new(
                    "Cannot write to portable installation folder.",
                    format!("{} is not writable.", install_dir.display()),
                ));
            }
            install_windows_portable_zip(verified_asset_path, install_dir, relaunch)
        }
        InstallTarget::LinuxInstallDir {
            install_dir,
            writable,
        } => {
            if !writable {
                return Err(UpdateError::new(
                    "Installation directory is read-only.",
                    format!(
                        "{} is not writable. Open the release page to update manually.",
                        install_dir.display()
                    ),
                ));
            }
            install_linux_tarball(verified_asset_path, install_dir, relaunch)
        }
        InstallTarget::NotInstallable { reason } => Err(UpdateError::new(
            "In-place update is unavailable for this installation.",
            reason.clone(),
        )),
    }
}

/// Spawns a background thread to download, verify, and install `update`.
pub fn spawn_install_update(
    config: UpdateConfig,
    update: AvailableUpdate,
    cancel_flag: Arc<AtomicBool>,
    tx: Sender<UpdateEvent>,
    on_wake: impl Fn() + Send + 'static,
) {
    let _ = thread::Builder::new()
        .name("hipparchia-update-install".to_string())
        .spawn(move || {
            let pubkey = match parse_public_key(&config.public_key_b64) {
                Ok(pk) => pk,
                Err(err) => {
                    let _ = tx.send(UpdateEvent::InstallFailed(err));
                    on_wake();
                    return;
                }
            };

            let _ = tx.send(UpdateEvent::StageChanged(InstallStage::Downloading));
            on_wake();

            let tx_prog = tx.clone();
            let verified_path = match download_and_verify_asset(
                &config.updates_dir,
                &update.asset,
                &pubkey,
                config.allow_local_http,
                &cancel_flag,
                |downloaded, total| {
                    let _ = tx_prog.send(UpdateEvent::DownloadProgress {
                        downloaded_bytes: downloaded,
                        total_bytes: total,
                    });
                    on_wake();
                },
            ) {
                Ok(path) => path,
                Err(err) => {
                    if cancel_flag.load(Ordering::Relaxed) {
                        let _ = tx.send(UpdateEvent::InstallCancelled);
                    } else {
                        let _ = tx.send(UpdateEvent::InstallFailed(err));
                    }
                    on_wake();
                    return;
                }
            };

            let _ = tx.send(UpdateEvent::StageChanged(InstallStage::Installing));
            on_wake();

            match install_verified_asset(
                &verified_path,
                &config.install_target,
                &config.updates_dir,
                true,
            ) {
                Ok(message) => {
                    let _ = fs::remove_file(&config.cache_path);
                    let _ = tx.send(UpdateEvent::InstallReadyToExit { message });
                    on_wake();
                }
                Err(err) => {
                    let _ = tx.send(UpdateEvent::InstallFailed(err));
                    on_wake();
                }
            }
        });
}

#[cfg(target_os = "macos")]
struct DmgMountGuard {
    mount_point: PathBuf,
}

#[cfg(target_os = "macos")]
impl Drop for DmgMountGuard {
    fn drop(&mut self) {
        let _ = Command::new("/usr/bin/hdiutil")
            .args(["detach", "-force"])
            .arg(&self.mount_point)
            .output();
        let _ = fs::remove_dir_all(&self.mount_point);
    }
}

#[cfg(target_os = "macos")]
fn install_macos_dmg(
    dmg_path: &Path,
    current_app: &Path,
    updates_dir: &Path,
    relaunch: bool,
) -> Result<String, UpdateError> {
    let app_parent = current_app.parent().ok_or_else(|| {
        UpdateError::new(
            "Invalid macOS app bundle path.",
            format!("{} has no parent directory.", current_app.display()),
        )
    })?;
    let app_name = current_app
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Hipparchia Editor.app".to_string());

    let mount_point = updates_dir.join(format!("mount-{}", std::process::id()));
    let _ = fs::remove_dir_all(&mount_point);
    fs::create_dir_all(&mount_point).map_err(|e| {
        UpdateError::new(
            "Could not create DMG mount directory.",
            format!("Failed creating {}: {e}", mount_point.display()),
        )
    })?;

    let attach = Command::new("/usr/bin/hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-mountpoint"])
        .arg(&mount_point)
        .arg(dmg_path)
        .output()
        .map_err(|e| {
            let _ = fs::remove_dir_all(&mount_point);
            UpdateError::new(
                "Failed to mount macOS update disk image.",
                format!("hdiutil attach failed to launch: {e}"),
            )
        })?;
    if !attach.status.success() {
        let _ = fs::remove_dir_all(&mount_point);
        return Err(UpdateError::new(
            "Failed to mount macOS update disk image.",
            format!(
                "hdiutil attach exited with {}: {}",
                attach.status,
                String::from_utf8_lossy(&attach.stderr).trim()
            ),
        ));
    }
    let _mount_guard = DmgMountGuard {
        mount_point: mount_point.clone(),
    };

    let source_app = find_app_bundle_in_dir(&mount_point).ok_or_else(|| {
        UpdateError::new(
            "Update disk image did not contain Hipparchia Editor.app.",
            format!("No .app bundle found under {}", mount_point.display()),
        )
    })?;

    let staged_app = app_parent.join(format!(
        ".{app_name}.update-staging-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&staged_app);

    // Use `ditto` so Mach-O signatures, symlinks, permissions, and bundle metadata are preserved.
    let ditto = Command::new("/usr/bin/ditto")
        .arg(&source_app)
        .arg(&staged_app)
        .output()
        .map_err(|e| {
            UpdateError::new(
                "Could not stage updated application.",
                format!("Failed launching ditto: {e}"),
            )
        })?;
    if !ditto.status.success() {
        let _ = fs::remove_dir_all(&staged_app);
        return Err(UpdateError::new(
            "Could not copy updated application bundle.",
            format!(
                "ditto exited with {}: {}",
                ditto.status,
                String::from_utf8_lossy(&ditto.stderr).trim()
            ),
        ));
    }

    // Clear quarantine xattr on the newly staged app without altering signed Mach-O contents.
    let _ = Command::new("/usr/bin/xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(&staged_app)
        .output();

    let staged_bin = staged_app.join("Contents").join("MacOS").join("hipparchia-editor");
    if !staged_bin.is_file() {
        let _ = fs::remove_dir_all(&staged_app);
        return Err(UpdateError::new(
            "Updated application bundle is incomplete.",
            format!("Missing executable at {}", staged_bin.display()),
        ));
    }

    if let Err(err) = swap_directory_atomic(current_app, &staged_app) {
        let _ = fs::remove_dir_all(&staged_app);
        return Err(err);
    }

    let _ = fs::remove_file(dmg_path);

    if relaunch {
        let pid = std::process::id().to_string();
        Command::new("/bin/sh")
            .arg("-c")
            .arg(
                "pid=\"$1\"; app=\"$2\"; i=0; \
                 while kill -0 \"$pid\" 2>/dev/null && [ \"$i\" -lt 100 ]; do \
                     sleep 0.1; i=$((i+1)); \
                 done; \
                 exec /usr/bin/open -n \"$app\"",
            )
            .arg("_")
            .arg(&pid)
            .arg(current_app)
            .spawn()
            .map_err(|e| {
                UpdateError::new(
                    "Update installed, but relaunch failed.",
                    format!("Failed spawning macOS relaunch helper: {e}"),
                )
            })?;
    }

    Ok(format!("Updated {}", current_app.display()))
}

#[cfg(not(target_os = "macos"))]
fn install_macos_dmg(
    _dmg_path: &Path,
    _current_app: &Path,
    _updates_dir: &Path,
    _relaunch: bool,
) -> Result<String, UpdateError> {
    Err(UpdateError::new(
        "macOS DMG install is only supported on macOS.",
        "Attempted to run macOS DMG installer on a non-macOS host.",
    ))
}

#[cfg(target_os = "macos")]
fn find_app_bundle_in_dir(dir: &Path) -> Option<PathBuf> {
    let preferred = dir.join("Hipparchia Editor.app");
    if preferred.is_dir() {
        return Some(preferred);
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir()
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        {
            return Some(p);
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn install_windows_setup_exe(setup_exe: &Path, relaunch: bool) -> Result<String, UpdateError> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let pid = std::process::id();
    let script_path = std::env::temp_dir().join(format!("hipparchia-update-{pid}.cmd"));
    let relaunch_arg = if relaunch { " /RELAUNCH=1" } else { "" };
    let script = format!(
        "@echo off\r\n\
         setlocal\r\n\
         set PID={pid}\r\n\
         :waitloop\r\n\
         tasklist /FI \"PID eq %PID%\" 2>nul | find /I \"%PID%\" >nul\r\n\
         if not errorlevel 1 (\r\n\
           ping -n 1 -w 200 127.0.0.1 >nul\r\n\
           goto waitloop\r\n\
         )\r\n\
         \"{}\" /SP- /VERYSILENT /SUPPRESSMSGBOXES /NORESTART{relaunch_arg}\r\n\
         del /F /Q \"%~f0\" >nul 2>&1\r\n",
        setup_exe.display()
    );
    fs::write(&script_path, script).map_err(|e| {
        UpdateError::new(
            "Could not prepare Windows installer launcher.",
            format!("Failed writing {}: {e}", script_path.display()),
        )
    })?;

    Command::new("cmd.exe")
        .args(["/C", &script_path.to_string_lossy()])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| {
            UpdateError::new(
                "Could not launch Windows update installer.",
                format!("Failed spawning cmd.exe for {}: {e}", setup_exe.display()),
            )
        })?;

    Ok("Launched per-user Windows installer.".to_string())
}

#[cfg(not(target_os = "windows"))]
fn install_windows_setup_exe(_setup_exe: &Path, _relaunch: bool) -> Result<String, UpdateError> {
    Err(UpdateError::new(
        "Windows installer is only supported on Windows.",
        "Attempted to launch Windows setup.exe on a non-Windows host.",
    ))
}

#[cfg(target_os = "windows")]
fn install_windows_portable_zip(
    zip_path: &Path,
    install_dir: &Path,
    relaunch: bool,
) -> Result<String, UpdateError> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let parent = install_dir.parent().ok_or_else(|| {
        UpdateError::new(
            "Invalid portable installation folder.",
            format!("{} has no parent directory.", install_dir.display()),
        )
    })?;
    let dir_name = install_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "hipparchia-editor".to_string());
    let stage_container = parent.join(format!(".{dir_name}.update-staging-{}", std::process::id()));
    let _ = fs::remove_dir_all(&stage_container);

    let staged_root = extract_zip_safe(zip_path, &stage_container)?;
    if !staged_root.join("hipparchia-editor.exe").is_file() {
        let _ = fs::remove_dir_all(&stage_container);
        return Err(UpdateError::new(
            "Portable update archive is incomplete.",
            format!(
                "Missing hipparchia-editor.exe in {}",
                staged_root.display()
            ),
        ));
    }

    let backup_dir = backup_path_for(install_dir).ok_or_else(|| {
        UpdateError::new(
            "Could not compute backup path.",
            format!("Invalid install_dir {}", install_dir.display()),
        )
    })?;

    let pid = std::process::id();
    let script_path = std::env::temp_dir().join(format!("hipparchia-portable-swap-{pid}.ps1"));
    let relaunch_line = if relaunch {
        format!(
            "Start-Process -FilePath '{}' -WorkingDirectory '{}'",
            escape_ps_single(&install_dir.join("hipparchia-editor.exe").to_string_lossy()),
            escape_ps_single(&install_dir.to_string_lossy())
        )
    } else {
        String::new()
    };

    let ps_script = format!(
        "$pidToWait = {pid}\r\n\
         for ($i = 0; $i -lt 200; $i++) {{\r\n\
           if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{ break }}\r\n\
           Start-Sleep -Milliseconds 100\r\n\
         }}\r\n\
         $cur = '{}'\r\n\
         $staged = '{}'\r\n\
         $stageContainer = '{}'\r\n\
         $bak = '{}'\r\n\
         if (Test-Path -LiteralPath $bak) {{ Remove-Item -LiteralPath $bak -Recurse -Force -ErrorAction SilentlyContinue }}\r\n\
         try {{\r\n\
           Move-Item -LiteralPath $cur -Destination $bak -Force\r\n\
           Move-Item -LiteralPath $staged -Destination $cur -Force\r\n\
         }} catch {{\r\n\
           if ((Test-Path -LiteralPath $bak) -and -not (Test-Path -LiteralPath $cur)) {{\r\n\
             Move-Item -LiteralPath $bak -Destination $cur -Force -ErrorAction SilentlyContinue\r\n\
           }}\r\n\
           exit 1\r\n\
         }}\r\n\
         if ((Test-Path -LiteralPath $stageContainer) -and ($stageContainer -ne $cur)) {{\r\n\
           Remove-Item -LiteralPath $stageContainer -Recurse -Force -ErrorAction SilentlyContinue\r\n\
         }}\r\n\
         {relaunch_line}\r\n\
         Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue\r\n",
        escape_ps_single(&install_dir.to_string_lossy()),
        escape_ps_single(&staged_root.to_string_lossy()),
        escape_ps_single(&stage_container.to_string_lossy()),
        escape_ps_single(&backup_dir.to_string_lossy()),
    );

    fs::write(&script_path, ps_script).map_err(|e| {
        let _ = fs::remove_dir_all(&stage_container);
        UpdateError::new(
            "Could not prepare portable update swap script.",
            format!("Failed writing {}: {e}", script_path.display()),
        )
    })?;

    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script_path)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| {
            let _ = fs::remove_dir_all(&stage_container);
            UpdateError::new(
                "Could not launch Windows portable updater.",
                format!("Failed spawning powershell.exe: {e}"),
            )
        })?;

    Ok("Scheduled portable folder swap and relaunch.".to_string())
}

#[cfg(target_os = "windows")]
fn escape_ps_single(s: &str) -> String {
    s.replace('\'', "''")
}

#[cfg(not(target_os = "windows"))]
fn install_windows_portable_zip(
    _zip_path: &Path,
    _install_dir: &Path,
    _relaunch: bool,
) -> Result<String, UpdateError> {
    Err(UpdateError::new(
        "Windows portable swap is only supported on Windows.",
        "Attempted to run Windows portable swap on a non-Windows host.",
    ))
}

fn install_linux_tarball(
    tarball_path: &Path,
    install_dir: &Path,
    relaunch: bool,
) -> Result<String, UpdateError> {
    let parent = install_dir.parent().ok_or_else(|| {
        UpdateError::new(
            "Invalid Linux installation directory.",
            format!("{} has no parent directory.", install_dir.display()),
        )
    })?;
    let dir_name = install_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "hipparchia-editor".to_string());
    let stage_container = parent.join(format!(".{dir_name}.update-staging-{}", std::process::id()));
    let _ = fs::remove_dir_all(&stage_container);

    let staged_root = match extract_tar_xz_safe(tarball_path, &stage_container) {
        Ok(root) => root,
        Err(err) => {
            let _ = fs::remove_dir_all(&stage_container);
            return Err(err);
        }
    };

    let staged_bin = staged_root.join("hipparchia-editor");
    if !staged_bin.is_file() {
        let _ = fs::remove_dir_all(&stage_container);
        return Err(UpdateError::new(
            "Updated Linux archive is incomplete.",
            format!("Missing hipparchia-editor binary in {}", staged_root.display()),
        ));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&staged_bin, fs::Permissions::from_mode(0o755));
    }

    let swap_res = swap_directory_atomic(install_dir, &staged_root);
    if stage_container.exists() && stage_container != install_dir {
        let _ = fs::remove_dir_all(&stage_container);
    }
    swap_res?;

    let _ = fs::remove_file(tarball_path);

    #[cfg(unix)]
    if relaunch {
        let new_bin = install_dir.join("hipparchia-editor");
        let pid = std::process::id().to_string();
        Command::new("/bin/sh")
            .arg("-c")
            .arg(
                "pid=\"$1\"; bin=\"$2\"; i=0; \
                 while kill -0 \"$pid\" 2>/dev/null && [ \"$i\" -lt 100 ]; do \
                     sleep 0.1; i=$((i+1)); \
                 done; \
                 exec \"$bin\"",
            )
            .arg("_")
            .arg(&pid)
            .arg(&new_bin)
            .spawn()
            .map_err(|e| {
                UpdateError::new(
                    "Update installed, but relaunch failed.",
                    format!("Failed spawning Linux relaunch helper: {e}"),
                )
            })?;
    }

    #[cfg(not(unix))]
    let _ = relaunch;

    Ok(format!("Updated {}", install_dir.display()))
}

/// Opens an HTTPS URL (e.g. GitHub release page) in the user's default browser.
pub fn open_url_in_browser(url: &str) -> Result<(), UpdateError> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        return Err(UpdateError::new(
            "Refusing to open non-HTTPS link.",
            format!("URL was: {trimmed}"),
        ));
    }

    #[cfg(target_os = "macos")]
    let res = Command::new("/usr/bin/open").arg(trimmed).spawn();

    #[cfg(target_os = "linux")]
    let res = Command::new("xdg-open").arg(trimmed).spawn();

    #[cfg(target_os = "windows")]
    let res = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("cmd.exe")
            .args(["/C", "start", "", trimmed])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
    };

    res.map(|_| ()).map_err(|e| {
        UpdateError::new(
            "Could not open browser.",
            format!("Failed opening {trimmed}: {e}"),
        )
    })
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::net::{TcpListener, TcpStream};

    /// Reads a complete HTTP/1.1 request (headers plus any `Content-Length` body)
    /// from an accepted socket after forcing blocking mode. On macOS/BSD, sockets
    /// accepted from a non-blocking `TcpListener` inherit `O_NONBLOCK`, so reading
    /// without resetting blocking mode can fail with `WouldBlock` before client
    /// bytes arrive.
    fn read_http_request_path(stream: &mut TcpStream) -> String {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let mut data = Vec::new();
        let mut buf = [0u8; 4096];
        let mut header_end: Option<usize> = None;
        let mut content_length: usize = 0;

        loop {
            if let Some(end) = header_end {
                if data.len() >= end + content_length {
                    break;
                }
            }
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    data.extend_from_slice(&buf[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                            let end = pos + 4;
                            header_end = Some(end);
                            let headers = String::from_utf8_lossy(&data[..end]);
                            for line in headers.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_length = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }

        let req = String::from_utf8_lossy(&data);
        req.lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or("/")
            .to_string()
    }

    /// Minimal pure-Rust RFC 7693 BLAKE2b-512 used strictly in tests to produce
    /// real pre-hashed (`ED`) minisign signatures verified by `minisign-verify`.
    fn blake2b_512(input: &[u8]) -> [u8; 64] {
        const IV: [u64; 8] = [
            0x6a09e667f3bcc908,
            0xbb67ae8584caa73b,
            0x3c6ef372fe94f82b,
            0xa54ff53a5f1d36f1,
            0x510e527fade682d1,
            0x9b05688c2b3e6c1f,
            0x1f83d9abfb41bd6b,
            0x5be0cd19137e2179,
        ];
        const SIGMA: [[usize; 16]; 12] = [
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
            [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
            [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
            [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
            [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
            [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
            [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
            [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
            [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
            [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
            [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
        ];

        fn g(v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64) {
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
            v[d] = (v[d] ^ v[a]).rotate_right(32);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(24);
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
            v[d] = (v[d] ^ v[a]).rotate_right(16);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(63);
        }

        fn compress(h: &mut [u64; 8], block: &[u8; 128], t: u128, last: bool) {
            let mut m = [0u64; 16];
            for (i, chunk) in block.as_chunks::<8>().0.iter().enumerate() {
                m[i] = u64::from_le_bytes(*chunk);
            }
            let mut v = [0u64; 16];
            v[..8].copy_from_slice(h);
            v[8..].copy_from_slice(&IV);
            v[12] ^= t as u64;
            v[13] ^= (t >> 64) as u64;
            if last {
                v[14] = !v[14];
            }
            for s in &SIGMA {
                g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
                g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
                g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
                g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
                g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
                g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
                g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
                g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
            }
            for i in 0..8 {
                h[i] ^= v[i] ^ v[i + 8];
            }
        }

        let mut h = IV;
        h[0] ^= 0x0101_0000 ^ 64; // fanout=1, depth=1, digest_len=64

        let mut pos = 0usize;
        let mut t: u128 = 0;
        while input.len().saturating_sub(pos) > 128 {
            let block: &[u8; 128] = input[pos..pos + 128].try_into().unwrap();
            t += 128;
            compress(&mut h, block, t, false);
            pos += 128;
        }

        let rem = &input[pos..];
        let mut last_block = [0u8; 128];
        last_block[..rem.len()].copy_from_slice(rem);
        t += rem.len() as u128;
        compress(&mut h, &last_block, t, true);

        let mut out = [0u8; 64];
        for (i, word) in h.iter().enumerate() {
            out[i * 8..(i + 1) * 8].copy_from_slice(&word.to_le_bytes());
        }
        out
    }

    struct TestMinisignKey {
        key_id: [u8; 8],
        keypair: Ed25519KeyPair,
        pubkey_b64: String,
    }

    impl TestMinisignKey {
        fn generate(key_id: [u8; 8]) -> Self {
            let rng = SystemRandom::new();
            let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("generate ed25519");
            let keypair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("parse pkcs8");
            let mut pub_bin = Vec::with_capacity(42);
            pub_bin.extend_from_slice(b"Ed");
            pub_bin.extend_from_slice(&key_id);
            pub_bin.extend_from_slice(keypair.public_key().as_ref());
            let pubkey_b64 = B64.encode(&pub_bin);
            Self {
                key_id,
                keypair,
                pubkey_b64,
            }
        }

        fn sign_prehashed(&self, data: &[u8], filename: &str) -> String {
            let digest = blake2b_512(data);
            let sig = self.keypair.sign(&digest);
            let mut bin1 = Vec::with_capacity(74);
            bin1.extend_from_slice(b"ED"); // prehashed mode
            bin1.extend_from_slice(&self.key_id);
            bin1.extend_from_slice(sig.as_ref());

            let trusted_body = format!("timestamp:1700000000\tfile:{filename}\thashed");
            let mut global_msg = Vec::with_capacity(64 + trusted_body.len());
            global_msg.extend_from_slice(sig.as_ref());
            global_msg.extend_from_slice(trusted_body.as_bytes());
            let global_sig = self.keypair.sign(&global_msg);

            format!(
                "untrusted comment: signature from test key\n{}\ntrusted comment: {trusted_body}\n{}",
                B64.encode(&bin1),
                B64.encode(global_sig.as_ref())
            )
        }
    }

    fn sha256_hex(data: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(data);
        hex_lower(&h.finalize())
    }

    #[test]
    fn version_comparison_handles_v_prefix_and_ignores_prereleases() {
        assert!(is_newer_version("0.1.1", "0.1.2"));
        assert!(is_newer_version("0.1.1", "v0.2.0"));
        assert!(is_newer_version("v0.1.1", "1.0.0"));
        assert!(!is_newer_version("0.1.1", "0.1.1"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
        assert!(!is_newer_version("0.1.1", "v0.2.0-beta.1"));
        assert!(!is_newer_version("0.1.1", "0.2.0-rc.1"));
        assert!(!is_newer_version("0.1.1", "not-a-version"));
    }

    #[test]
    fn trigger_decision_handles_start_focus_periodic_manual_in_flight_and_disabled() {
        let now = 1_700_100_000;

        // Start always checks when enabled and not in flight, even if checked seconds ago.
        assert!(should_start_update_check(
            UpdateCheckTrigger::Start,
            false,
            now,
            Some(now - 5),
            Some(now - 5),
            false,
        ));
        assert!(should_start_update_check(
            UpdateCheckTrigger::Start,
            false,
            now,
            None,
            None,
            false,
        ));

        // FocusRegained checks on first focus regain, then respects the 10-minute minimum gap.
        assert!(should_start_update_check(
            UpdateCheckTrigger::FocusRegained,
            false,
            now,
            Some(now - 5),
            None,
            false,
        ));
        assert!(!should_start_update_check(
            UpdateCheckTrigger::FocusRegained,
            false,
            now,
            None,
            Some(now - (UPDATE_FOCUS_CHECK_MIN_GAP_SECS - 1)),
            false,
        ));
        assert!(should_start_update_check(
            UpdateCheckTrigger::FocusRegained,
            false,
            now,
            Some(now - 5),
            Some(now - UPDATE_FOCUS_CHECK_MIN_GAP_SECS),
            false,
        ));

        // Periodic respects the 24-hour interval against last_check, independent of focus gap.
        assert!(should_start_update_check(
            UpdateCheckTrigger::Periodic,
            false,
            now,
            None,
            Some(now - 5),
            false,
        ));
        assert!(!should_start_update_check(
            UpdateCheckTrigger::Periodic,
            false,
            now,
            Some(now - (UPDATE_CHECK_INTERVAL_SECS - 1)),
            None,
            false,
        ));
        assert!(should_start_update_check(
            UpdateCheckTrigger::Periodic,
            false,
            now,
            Some(now - UPDATE_CHECK_INTERVAL_SECS),
            Some(now - 5),
            false,
        ));

        // Disabled turns off all three background triggers, but explicit Manual still runs.
        for trigger in [
            UpdateCheckTrigger::Start,
            UpdateCheckTrigger::FocusRegained,
            UpdateCheckTrigger::Periodic,
        ] {
            assert!(!should_start_update_check(
                trigger,
                true,
                now,
                None,
                None,
                false,
            ));
        }
        assert!(should_start_update_check(
            UpdateCheckTrigger::Manual,
            true,
            now,
            Some(now - 1),
            Some(now - 1),
            false,
        ));

        // In-flight skips every trigger, including Manual (which reuses the running check).
        for trigger in [
            UpdateCheckTrigger::Start,
            UpdateCheckTrigger::FocusRegained,
            UpdateCheckTrigger::Periodic,
            UpdateCheckTrigger::Manual,
        ] {
            assert!(!should_start_update_check(
                trigger,
                false,
                now,
                None,
                None,
                true,
            ));
        }

        let settings = EditorSettings {
            update_skipped_version: Some("0.2.0".to_string()),
            ..EditorSettings::default()
        };
        assert!(is_version_skipped(&settings, "0.2.0"));
        assert!(is_version_skipped(&settings, "v0.2.0"));
        assert!(!is_version_skipped(&settings, "0.2.1"));
    }

    #[test]
    fn embedded_public_key_parses_with_minisign_verify() {
        assert!(UPDATE_PUBLIC_KEY.starts_with("RW"));
        let decoded = B64
            .decode(UPDATE_PUBLIC_KEY)
            .expect("embedded UPDATE_PUBLIC_KEY must be valid base64");
        assert_eq!(decoded.len(), 42);
        assert_eq!(&decoded[..2], b"Ed");
        assert_eq!(
            u64::from_le_bytes(decoded[2..10].try_into().unwrap()),
            0xB3E0_5F58_58B2_7799
        );
        let _direct = PublicKey::from_base64(UPDATE_PUBLIC_KEY)
            .expect("embedded UPDATE_PUBLIC_KEY must parse with minisign_verify");
        let _parsed =
            parse_public_key(UPDATE_PUBLIC_KEY).expect("parse_public_key must accept embedded key");
    }

    #[test]
    fn invalid_and_placeholder_public_keys_fail_closed() {
        assert!(parse_public_key("REPLACE_WITH_PRODUCTION_MINISIGN_PUBLIC_KEY").is_err());
        assert!(parse_public_key("").is_err());
        assert!(parse_public_key("not-base64!!!").is_err());
        // Non-Ed25519 (e.g. SLH-DSA `U0...`) public keys must also fail closed.
        assert!(
            parse_public_key("U0zgWbrHB8O7z1IKcvv9llCpuf4RaiWsloPIDvcUQSF4ADHy2Y/mN47o").is_err()
        );
    }

    #[test]
    fn manifest_and_file_signature_verification_rejects_tamper_wrong_key_and_missing() {
        let key_good = TestMinisignKey::generate([1, 2, 3, 4, 5, 6, 7, 8]);
        let key_other = TestMinisignKey::generate([9, 8, 7, 6, 5, 4, 3, 2]);
        let pub_good = parse_public_key(&key_good.pubkey_b64).expect("parse good pubkey");
        let pub_other = parse_public_key(&key_other.pubkey_b64).expect("parse other pubkey");

        let payload = b"fake-installer-binary-contents";
        let payload_sig = key_good.sign_prehashed(payload, "Hipparchia-Editor-0.2.0.dmg");
        let manifest = UpdateManifest {
            version: "0.2.0".to_string(),
            tag: "v0.2.0".to_string(),
            pub_date: Some("2026-12-10T18:00:00Z".to_string()),
            notes: "Bug fixes and improvements.".to_string(),
            release_url: Some("https://github.com/timrodenbroeker/hipparchia/releases/tag/v0.2.0".to_string()),
            platforms: BTreeMap::from([(
                "darwin-aarch64".to_string(),
                PlatformAsset {
                    url: "https://github.com/timrodenbroeker/hipparchia/releases/download/v0.2.0/Hipparchia-Editor-0.2.0-macos-arm64.dmg".to_string(),
                    filename: "Hipparchia-Editor-0.2.0-macos-arm64.dmg".to_string(),
                    kind: "macos-dmg".to_string(),
                    size: payload.len() as u64,
                    sha256: sha256_hex(payload),
                    signature: payload_sig.clone(),
                },
            )]),
        };
        let manifest_bytes = serde_json::to_vec_pretty(&manifest).expect("serialize manifest");
        let manifest_sig = key_good.sign_prehashed(&manifest_bytes, "latest.json");

        // Good manifest verifies
        let parsed =
            verify_manifest_and_parse(&manifest_bytes, &manifest_sig, &pub_good).expect("valid");
        assert_eq!(parsed.version, "0.2.0");

        // Tampered manifest fails
        let mut tampered = manifest_bytes.clone();
        tampered[0] ^= 0x01;
        assert!(verify_manifest_and_parse(&tampered, &manifest_sig, &pub_good).is_err());

        // Wrong key fails
        assert!(verify_manifest_and_parse(&manifest_bytes, &manifest_sig, &pub_other).is_err());

        // Missing signature fails
        assert!(verify_manifest_and_parse(&manifest_bytes, "", &pub_good).is_err());

        // Streaming file signature verification: good, tampered, wrong key, missing
        let tmp = tempfile::tempdir().expect("tempdir");
        let asset_path = tmp.path().join("asset.bin");
        fs::write(&asset_path, payload).expect("write asset");

        assert!(verify_file_minisign(&asset_path, &payload_sig, &pub_good).is_ok());
        assert!(verify_file_minisign(&asset_path, &payload_sig, &pub_other).is_err());
        assert!(verify_file_minisign(&asset_path, "", &pub_good).is_err());

        fs::write(&asset_path, b"tampered-installer-binary-contents").expect("tamper asset");
        assert!(verify_file_minisign(&asset_path, &payload_sig, &pub_good).is_err());
    }

    #[test]
    fn platform_asset_selection_picks_right_target_and_rejects_insecure_url() {
        let mut platforms = BTreeMap::new();
        for (k, filename, kind) in [
            ("darwin-aarch64", "Hipparchia-Editor-0.2.0-macos-arm64.dmg", "macos-dmg"),
            ("darwin-x86_64", "Hipparchia-Editor-0.2.0-macos-x86_64.dmg", "macos-dmg"),
            ("windows-x86_64", "Hipparchia-Editor-0.2.0-windows-x86_64-setup.exe", "windows-installer"),
            ("windows-x86_64-portable", "Hipparchia-Editor-0.2.0-windows-x86_64-portable.zip", "windows-portable-zip"),
            ("linux-x86_64", "Hipparchia-Editor-0.2.0-linux-x86_64.tar.xz", "linux-tar-xz"),
        ] {
            platforms.insert(
                k.to_string(),
                PlatformAsset {
                    url: format!("https://example.com/{filename}"),
                    filename: filename.to_string(),
                    kind: kind.to_string(),
                    size: 1024,
                    sha256: "a".repeat(64),
                    signature: "dummy-sig".to_string(),
                },
            );
        }
        let manifest = UpdateManifest {
            version: "0.2.0".to_string(),
            tag: "v0.2.0".to_string(),
            pub_date: None,
            notes: String::new(),
            release_url: None,
            platforms,
        };

        let (k, a) = select_platform_asset(&manifest, "macos", "aarch64", false, false).unwrap();
        assert_eq!(k, "darwin-aarch64");
        assert!(a.filename.ends_with("arm64.dmg"));

        let (k, a) = select_platform_asset(&manifest, "macos", "x86_64", false, false).unwrap();
        assert_eq!(k, "darwin-x86_64");
        assert!(a.filename.ends_with("x86_64.dmg"));

        let (k, a) = select_platform_asset(&manifest, "windows", "x86_64", false, false).unwrap();
        assert_eq!(k, "windows-x86_64");
        assert!(a.filename.ends_with("-setup.exe"));

        let (k, a) = select_platform_asset(&manifest, "windows", "x86_64", true, false).unwrap();
        assert_eq!(k, "windows-x86_64-portable");
        assert!(a.filename.ends_with("-portable.zip"));

        let (k, a) = select_platform_asset(&manifest, "linux", "x86_64", false, false).unwrap();
        assert_eq!(k, "linux-x86_64");
        assert!(a.filename.ends_with(".tar.xz"));

        assert!(validate_update_url("http://example.com/foo.dmg", false).is_err());
        assert!(validate_update_url("http://127.0.0.1:8080/foo.dmg", false).is_err());
        assert!(validate_update_url("http://127.0.0.1:8080/foo.dmg", true).is_ok());
    }

    #[test]
    fn install_target_detection_identifies_bundles_installers_and_dev_builds() {
        let tmp = tempfile::tempdir().expect("tempdir");

        // macOS .app bundle
        let app_dir = tmp.path().join("Hipparchia Editor.app");
        let mac_exe = app_dir.join("Contents").join("MacOS").join("hipparchia-editor");
        fs::create_dir_all(mac_exe.parent().unwrap()).unwrap();
        fs::write(&mac_exe, b"bin").unwrap();
        assert_eq!(
            detect_install_target_from_exe(&mac_exe, "macos"),
            InstallTarget::MacOsAppBundle {
                app_dir: app_dir.clone(),
                writable: true,
            }
        );

        // Windows Inno Setup install dir
        let win_inno = tmp.path().join("win-inno");
        fs::create_dir_all(&win_inno).unwrap();
        fs::write(win_inno.join("unins000.exe"), b"unins").unwrap();
        assert_eq!(
            detect_install_target_from_exe(&win_inno.join("hipparchia-editor.exe"), "windows"),
            InstallTarget::WindowsInstaller {
                install_dir: win_inno.clone(),
            }
        );

        // Windows portable dir
        let win_portable = tmp.path().join("win-portable");
        fs::create_dir_all(win_portable.join("toolchain")).unwrap();
        assert_eq!(
            detect_install_target_from_exe(&win_portable.join("hipparchia-editor.exe"), "windows"),
            InstallTarget::WindowsPortable {
                install_dir: win_portable.clone(),
                writable: true,
            }
        );

        // Linux installed dir with bundled toolchain
        let linux_dir = tmp.path().join("linux-opt");
        fs::create_dir_all(linux_dir.join("toolchain")).unwrap();
        let linux_exe = linux_dir.join("hipparchia-editor");
        fs::write(&linux_exe, b"bin").unwrap();
        let detected = detect_install_target_from_exe(&linux_exe, "linux");
        assert!(matches!(
            detected,
            InstallTarget::LinuxInstallDir { writable: true, .. }
        ));

        // Cargo dev build (no bundle / no toolchain dir)
        let dev_dir = tmp.path().join("target").join("debug");
        fs::create_dir_all(&dev_dir).unwrap();
        let dev_exe = dev_dir.join("hipparchia-editor");
        fs::write(&dev_exe, b"bin").unwrap();
        assert!(matches!(
            detect_install_target_from_exe(&dev_exe, "macos"),
            InstallTarget::NotInstallable { .. }
        ));
        assert!(matches!(
            detect_install_target_from_exe(&dev_exe, "linux"),
            InstallTarget::NotInstallable { .. }
        ));
    }

    #[test]
    fn atomic_swap_replaces_bundle_keeps_backup_and_cleans_up_on_next_launch() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let current = tmp.path().join("Hipparchia Editor.app");
        let staged = tmp.path().join(".Hipparchia Editor.app.update-staging");
        let user_data = tmp.path().join("user-data-settings.txt");

        fs::create_dir_all(current.join("Contents").join("Resources").join("toolchain")).unwrap();
        fs::create_dir_all(current.join("Contents").join("Resources").join("llama")).unwrap();
        fs::write(current.join("Contents").join("version.txt"), "0.1.1").unwrap();
        fs::write(
            current.join("Contents").join("Resources").join("toolchain").join("marker"),
            "old-tc",
        )
        .unwrap();

        fs::create_dir_all(staged.join("Contents").join("Resources").join("toolchain")).unwrap();
        fs::create_dir_all(staged.join("Contents").join("Resources").join("llama")).unwrap();
        fs::write(staged.join("Contents").join("version.txt"), "0.2.0").unwrap();
        fs::write(
            staged.join("Contents").join("Resources").join("toolchain").join("marker"),
            "new-tc",
        )
        .unwrap();
        fs::write(&user_data, "theme=dark\n").unwrap();

        let backup = swap_directory_atomic(&current, &staged).expect("atomic swap");
        assert!(backup.is_dir(), "backup must be kept until relaunch cleanup");
        assert!(!staged.exists());
        assert_eq!(
            fs::read_to_string(current.join("Contents").join("version.txt")).unwrap(),
            "0.2.0"
        );
        assert_eq!(
            fs::read_to_string(
                current
                    .join("Contents")
                    .join("Resources")
                    .join("toolchain")
                    .join("marker")
            )
            .unwrap(),
            "new-tc"
        );
        assert_eq!(
            fs::read_to_string(backup.join("Contents").join("version.txt")).unwrap(),
            "0.1.1"
        );
        assert_eq!(fs::read_to_string(&user_data).unwrap(), "theme=dark\n");

        // Simulated next launch cleans up the backup
        assert!(cleanup_update_backup(&current));
        assert!(!backup.exists());
        assert!(!cleanup_update_backup(&current));
    }

    #[test]
    fn extract_tar_xz_and_zip_unpack_safely_and_swap_linux_install() {
        let tmp = tempfile::tempdir().expect("tempdir");

        // Build a synthetic .tar.xz with a nested top-level folder
        let tar_path = tmp.path().join("bundle.tar");
        {
            let tar_file = File::create(&tar_path).unwrap();
            let mut builder = tar::Builder::new(tar_file);

            let mut header = tar::Header::new_gnu();
            let bin_bytes = b"#!/bin/sh\necho 0.2.0\n";
            header.set_size(bin_bytes.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(
                    &mut header,
                    "Hipparchia-Editor-0.2.0-linux-x86_64/hipparchia-editor",
                    &bin_bytes[..],
                )
                .unwrap();

            let mut tc_header = tar::Header::new_gnu();
            let tc_bytes = b"rustc-new";
            tc_header.set_size(tc_bytes.len() as u64);
            tc_header.set_mode(0o644);
            tc_header.set_cksum();
            builder
                .append_data(
                    &mut tc_header,
                    "Hipparchia-Editor-0.2.0-linux-x86_64/toolchain/marker",
                    &tc_bytes[..],
                )
                .unwrap();
            builder.finish().unwrap();
        }
        let xz_path = tmp.path().join("bundle.tar.xz");
        {
            let mut tar_in = BufReader::new(File::open(&tar_path).unwrap());
            let mut xz_out = File::create(&xz_path).unwrap();
            lzma_rs::xz_compress(&mut tar_in, &mut xz_out).unwrap();
        }

        // Create an "old" Linux install dir and update it via install_linux_tarball (no relaunch)
        let linux_install = tmp.path().join("hipparchia-editor-install");
        fs::create_dir_all(linux_install.join("toolchain")).unwrap();
        fs::write(linux_install.join("hipparchia-editor"), b"old").unwrap();
        fs::write(linux_install.join("toolchain").join("marker"), b"rustc-old").unwrap();

        install_linux_tarball(&xz_path, &linux_install, false).expect("linux tarball swap");
        assert_eq!(
            fs::read_to_string(linux_install.join("toolchain").join("marker")).unwrap(),
            "rustc-new"
        );
        assert!(backup_path_for(&linux_install).unwrap().is_dir());

        // Build a synthetic .zip and extract safely
        let zip_path = tmp.path().join("portable.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zw.start_file("Hipparchia-Editor-0.2.0-windows-x86_64/hipparchia-editor.exe", opts)
                .unwrap();
            zw.write_all(b"new-exe").unwrap();
            zw.start_file("Hipparchia-Editor-0.2.0-windows-x86_64/llama/llama-server.exe", opts)
                .unwrap();
            zw.write_all(b"new-llama").unwrap();
            zw.finish().unwrap();
        }
        let zip_extract_dir = tmp.path().join("zip-out");
        let root = extract_zip_safe(&zip_path, &zip_extract_dir).expect("extract zip");
        assert_eq!(
            fs::read(root.join("hipparchia-editor.exe")).unwrap(),
            b"new-exe"
        );
        assert_eq!(
            fs::read(root.join("llama").join("llama-server.exe")).unwrap(),
            b"new-llama"
        );
    }

    #[test]
    fn local_http_end_to_end_check_download_verify_and_tamper_rejection() {
        let key = TestMinisignKey::generate([0xaa, 0xbb, 0xcc, 0xdd, 1, 2, 3, 4]);
        let good_payload = b"verified-release-archive-bytes-0.2.0".to_vec();
        let good_sig = key.sign_prehashed(&good_payload, "test-asset.bin");
        let good_sha = sha256_hex(&good_payload);

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}");

        let target_key = candidate_platform_keys_for(std::env::consts::OS, std::env::consts::ARCH, false)
            .into_iter()
            .next()
            .unwrap_or("darwin-aarch64")
            .to_string();

        let manifest = UpdateManifest {
            version: "0.2.0".to_string(),
            tag: "v0.2.0".to_string(),
            pub_date: Some("2026-12-10T18:00:00Z".to_string()),
            notes: "Manifest notes".to_string(),
            release_url: Some("https://github.com/timrodenbroeker/hipparchia/releases/tag/v0.2.0".to_string()),
            platforms: BTreeMap::from([(
                target_key.clone(),
                PlatformAsset {
                    url: format!("{base_url}/asset.bin"),
                    filename: "test-asset.bin".to_string(),
                    kind: "test".to_string(),
                    size: good_payload.len() as u64,
                    sha256: good_sha.clone(),
                    signature: good_sig.clone(),
                },
            )]),
        };
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        let manifest_sig = key.sign_prehashed(&manifest_bytes, "latest.json");

        let release_json = serde_json::json!({
            "tag_name": "v0.2.0",
            "draft": false,
            "prerelease": false,
            "body": "GitHub release notes override",
            "html_url": "https://github.com/timrodenbroeker/hipparchia/releases/tag/v0.2.0",
            "assets": [
                { "name": "latest.json", "browser_download_url": format!("{base_url}/latest.json") },
                { "name": "latest.json.minisig", "browser_download_url": format!("{base_url}/latest.json.minisig") }
            ]
        })
        .to_string()
        .into_bytes();

        let tampered_payload = b"TAMPERED-release-archive-bytes-0.2.0".to_vec();
        let routes = Arc::new(BTreeMap::from([
            ("/releases/latest".to_string(), release_json),
            ("/latest.json".to_string(), manifest_bytes),
            ("/latest.json.minisig".to_string(), manifest_sig.into_bytes()),
            ("/asset.bin".to_string(), good_payload.clone()),
            ("/tampered.bin".to_string(), tampered_payload),
        ]));

        let server_routes = Arc::clone(&routes);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);
        let server_thread = thread::spawn(move || {
            let _ = listener.set_nonblocking(true);
            while !stop_srv.load(Ordering::Relaxed) {
                if let Ok((mut stream, _)) = listener.accept() {
                    let path = read_http_request_path(&mut stream);
                    if let Some(body) = server_routes.get(&path) {
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(body);
                    } else {
                        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                    let _ = stream.flush();
                } else {
                    thread::sleep(Duration::from_millis(5));
                }
            }
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let cfg = UpdateConfig {
            current_version: "0.1.1".to_string(),
            release_api_url: format!("{base_url}/releases/latest"),
            direct_manifest_url: None,
            public_key_b64: key.pubkey_b64.clone(),
            allow_local_http: true,
            install_target: InstallTarget::NotInstallable {
                reason: "test".to_string(),
            },
            updates_dir: tmp.path().to_path_buf(),
            cache_path: tmp.path().join("update-cache.json"),
        };

        let settings = EditorSettings::default();
        let avail = check_for_update_now(&cfg, &settings)
            .expect("check update")
            .expect("update available");
        assert_eq!(avail.version, "0.2.0");
        assert_eq!(avail.notes, "GitHub release notes override");
        assert_eq!(avail.platform_key, target_key);

        // Signed cache reloads cleanly and verifies against pubkey
        let cached = load_cached_update(&cfg, &settings).expect("cached update");
        assert_eq!(cached.version, "0.2.0");

        // Skipped version hides update
        let skipped_settings = EditorSettings {
            update_skipped_version: Some("0.2.0".to_string()),
            ..EditorSettings::default()
        };
        assert!(load_cached_update(&cfg, &skipped_settings).is_none());

        // Verified download succeeds
        let pubkey = parse_public_key(&key.pubkey_b64).unwrap();
        let cancel = AtomicBool::new(false);
        let mut saw_progress = false;
        let path = download_and_verify_asset(
            tmp.path(),
            &avail.asset,
            &pubkey,
            true,
            &cancel,
            |_, _| saw_progress = true,
        )
        .expect("download and verify");
        assert!(saw_progress);
        assert_eq!(fs::read(&path).unwrap(), good_payload);

        // Tampered download fails SHA-256 and cleans up .part
        let mut bad_asset = avail.asset.clone();
        bad_asset.url = format!("{base_url}/tampered.bin");
        bad_asset.filename = "tampered.bin".to_string();
        assert!(download_and_verify_asset(
            tmp.path(),
            &bad_asset,
            &pubkey,
            true,
            &cancel,
            |_, _| {}
        )
        .is_err());
        assert!(!tmp.path().join("tampered.bin.part").exists());
        assert!(!tmp.path().join("tampered.bin").exists());

        // Tampered asset with matching SHA-256 still fails minisign signature!
        bad_asset.sha256 = sha256_hex(b"TAMPERED-release-archive-bytes-0.2.0");
        assert!(download_and_verify_asset(
            tmp.path(),
            &bad_asset,
            &pubkey,
            true,
            &cancel,
            |_, _| {}
        )
        .is_err());
        assert!(!tmp.path().join("tampered.bin.part").exists());

        stop.store(true, Ordering::Relaxed);
        let _ = server_thread.join();
    }

    #[test]
    fn github_api_ignores_drafts_prereleases_and_unsigned_releases() {
        let key = TestMinisignKey::generate([0x11, 0x22, 0x33, 0x44, 5, 6, 7, 8]);
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}");

        let draft_json = serde_json::json!({
            "tag_name": "v0.3.0",
            "draft": true,
            "prerelease": false,
            "assets": []
        })
        .to_string()
        .into_bytes();

        let prerelease_json = serde_json::json!({
            "tag_name": "v0.3.0-rc.1",
            "draft": false,
            "prerelease": true,
            "assets": []
        })
        .to_string()
        .into_bytes();

        let unsigned_json = serde_json::json!({
            "tag_name": "v0.3.0",
            "draft": false,
            "prerelease": false,
            "assets": [
                { "name": "Hipparchia-Editor-0.3.0-macos-arm64.dmg", "browser_download_url": format!("{base_url}/dmg") }
            ]
        })
        .to_string()
        .into_bytes();

        let routes = Arc::new(BTreeMap::from([
            ("/draft".to_string(), draft_json),
            ("/prerelease".to_string(), prerelease_json),
            ("/unsigned".to_string(), unsigned_json),
        ]));
        let server_routes = Arc::clone(&routes);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);
        let server_thread = thread::spawn(move || {
            let _ = listener.set_nonblocking(true);
            while !stop_srv.load(Ordering::Relaxed) {
                if let Ok((mut stream, _)) = listener.accept() {
                    let path = read_http_request_path(&mut stream);
                    if let Some(body) = server_routes.get(&path) {
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(body);
                    } else {
                        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                    let _ = stream.flush();
                } else {
                    thread::sleep(Duration::from_millis(5));
                }
            }
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let settings = EditorSettings::default();
        let make_cfg = |endpoint: &str| UpdateConfig {
            current_version: "0.1.1".to_string(),
            release_api_url: format!("{base_url}{endpoint}"),
            direct_manifest_url: None,
            public_key_b64: key.pubkey_b64.clone(),
            allow_local_http: true,
            install_target: InstallTarget::NotInstallable {
                reason: "test".to_string(),
            },
            updates_dir: tmp.path().to_path_buf(),
            cache_path: tmp.path().join("update-cache.json"),
        };

        // Draft and prerelease return Ok(None)
        assert!(check_for_update_now(&make_cfg("/draft"), &settings)
            .unwrap()
            .is_none());
        assert!(check_for_update_now(&make_cfg("/prerelease"), &settings)
            .unwrap()
            .is_none());
        // Unsigned release without latest.json / latest.json.minisig is refused
        assert!(check_for_update_now(&make_cfg("/unsigned"), &settings).is_err());

        stop.store(true, Ordering::Relaxed);
        let _ = server_thread.join();
    }

    #[test]
    fn extract_zip_rejects_path_traversal_and_download_honors_cancel() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let bad_zip = tmp.path().join("traversal.zip");
        {
            let f = File::create(&bad_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("../escape.txt", opts).unwrap();
            zw.write_all(b"evil").unwrap();
            zw.finish().unwrap();
        }
        assert!(extract_zip_safe(&bad_zip, &tmp.path().join("out")).is_err());

        let key = TestMinisignKey::generate([1; 8]);
        let pubkey = parse_public_key(&key.pubkey_b64).unwrap();
        let asset = PlatformAsset {
            url: "https://example.com/unused.dmg".to_string(),
            filename: "unused.dmg".to_string(),
            kind: "macos-dmg".to_string(),
            size: 10,
            sha256: "a".repeat(64),
            signature: "sig".to_string(),
        };
        let cancel = AtomicBool::new(true);
        let err = download_and_verify_asset(tmp.path(), &asset, &pubkey, false, &cancel, |_, _| {})
            .unwrap_err();
        assert!(err.summary.to_ascii_lowercase().contains("cancel"));
    }
}
