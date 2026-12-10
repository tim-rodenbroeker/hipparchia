//! Built-in desktop Coach model catalogue, local storage, free-space check,
//! streaming HTTPS downloader with progress/cancel, and SHA-256 verification.

use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Metadata for a curated GGUF (Q4_K_M) model supported by the built-in `llama-server`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoachBuiltinModel {
    pub id: &'static str,
    pub label: &'static str,
    pub quant: &'static str,
    pub filename: &'static str,
    pub url: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    pub license: &'static str,
    pub recommended_ram_gb: u32,
    pub note: Option<&'static str>,
    pub is_default: bool,
    pub experimental: bool,
    pub requires_download_confirm: bool,
}

/// Editable list of curated GGUF Q4_K_M models (mirrors `web/editor/src/coach.ts`,
/// plus desktop-only larger/experimental picks).
///
/// Every URL is pinned to an exact Hugging Face commit SHA with its verified
/// LFS byte size and SHA-256 digest.
pub const COACH_BUILTIN_MODELS: &[CoachBuiltinModel] = &[
    CoachBuiltinModel {
        id: "qwen2.5-coder-1.5b",
        label: "Qwen2.5-Coder 1.5B",
        quant: "Q4_K_M",
        filename: "qwen2.5-coder-1.5b-instruct-q4_k_m.gguf",
        url: "https://huggingface.co/Qwen/Qwen2.5-Coder-1.5B-Instruct-GGUF/resolve/f86cb2c1fa58255f8052cc32aeede1b7482d4361/qwen2.5-coder-1.5b-instruct-q4_k_m.gguf",
        size_bytes: 1_117_320_768,
        sha256: "cc324af070c2ecbfd324a30884d2f951a7ff756aba85cb811a6ec436933bb046",
        license: "Apache-2.0",
        recommended_ram_gb: 8,
        note: Some("default"),
        is_default: true,
        experimental: false,
        requires_download_confirm: false,
    },
    CoachBuiltinModel {
        id: "qwen2.5-coder-0.5b",
        label: "Qwen2.5-Coder 0.5B",
        quant: "Q4_K_M",
        filename: "qwen2.5-coder-0.5b-instruct-q4_k_m.gguf",
        url: "https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF/resolve/ebb2015119c907b064c512bf053e945850b5875f/qwen2.5-coder-0.5b-instruct-q4_k_m.gguf",
        size_bytes: 491_400_064,
        sha256: "1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32",
        license: "Apache-2.0",
        recommended_ram_gb: 4,
        note: Some("lightweight"),
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
    },
    CoachBuiltinModel {
        id: "qwen3.5-2b",
        label: "Qwen3.5 2B",
        quant: "Q4_K_M",
        filename: "Qwen3.5-2B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/resolve/f6d5376be1edb4d416d56da11e5397a961aca8ae/Qwen3.5-2B-Q4_K_M.gguf",
        size_bytes: 1_280_835_840,
        sha256: "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223",
        license: "Apache-2.0",
        recommended_ram_gb: 12,
        note: None,
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
    },
    CoachBuiltinModel {
        id: "ministral-3-3b",
        label: "Ministral 3 3B",
        quant: "Q4_K_M",
        filename: "Ministral-3-3B-Instruct-2512-Q4_K_M.gguf",
        url: "https://huggingface.co/mistralai/Ministral-3-3B-Instruct-2512-GGUF/resolve/eb599d408350ea2bb60452cb86be7c7b2fc28227/Ministral-3-3B-Instruct-2512-Q4_K_M.gguf",
        size_bytes: 2_147_023_008,
        sha256: "9ed150d4367e68df0ac8e1540f6ddc65b42d0ee26378329d1ecbca60f93fc5f8",
        license: "Apache-2.0",
        recommended_ram_gb: 8,
        note: None,
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
    },
    CoachBuiltinModel {
        id: "smollm2-1.7b",
        label: "SmolLM2 1.7B",
        quant: "Q4_K_M",
        filename: "smollm2-1.7b-instruct-q4_k_m.gguf",
        url: "https://huggingface.co/HuggingFaceTB/SmolLM2-1.7B-Instruct-GGUF/resolve/2d4a76a30b4af41ecd395c35725ac11688d4cfe4/smollm2-1.7b-instruct-q4_k_m.gguf",
        size_bytes: 1_055_609_536,
        sha256: "decd2598bc2c8ed08c19adc3c8fdd461ee19ed5708679d1c54ef54a5a30d4f33",
        license: "Apache-2.0",
        recommended_ram_gb: 8,
        note: None,
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
    },
    CoachBuiltinModel {
        id: "llama-3.2-1b",
        label: "Llama 3.2 1B",
        quant: "Q4_K_M",
        filename: "Llama-3.2-1B-Instruct-Q4_K_M.gguf",
        url: "https://huggingface.co/bartowski/Llama-3.2-1B-Instruct-GGUF/resolve/067b946cf014b7c697f3654f621d577a3e3afd1c/Llama-3.2-1B-Instruct-Q4_K_M.gguf",
        size_bytes: 807_694_464,
        sha256: "6f85a640a97cf2bf5b8e764087b1e83da0fdb51d7c9fab7d0fece9385611df83",
        license: "Llama-3.2",
        recommended_ram_gb: 4,
        note: None,
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
    },
    CoachBuiltinModel {
        id: "codestral-22b",
        label: "Codestral 22B",
        quant: "Q4_K_M",
        filename: "Codestral-22B-v0.1-Q4_K_M.gguf",
        url: "https://huggingface.co/bartowski/Codestral-22B-v0.1-GGUF/resolve/0e6abe14d6aeaf2c99d5dc9973205e8e38692d90/Codestral-22B-v0.1-Q4_K_M.gguf",
        size_bytes: 13_341_237_600,
        sha256: "003e48ed892850b80994fcddca2bd6b833b092a4ef2db2853c33a3144245e06c",
        license: "Mistral AI Non-Production License",
        recommended_ram_gb: 16,
        note: Some("experimental - non-production licence, ~13 GB download, needs 16+ GB RAM"),
        is_default: false,
        experimental: true,
        requires_download_confirm: true,
    },
];

/// Returns models visible in the picker for the current `include_experimental` setting.
pub fn visible_builtin_models(include_experimental: bool) -> Vec<&'static CoachBuiltinModel> {
    COACH_BUILTIN_MODELS
        .iter()
        .filter(|m| include_experimental || !m.experimental)
        .collect()
}

/// Returns the default built-in model (`Qwen2.5-Coder 1.5B`).
pub fn default_builtin_model() -> &'static CoachBuiltinModel {
    COACH_BUILTIN_MODELS
        .iter()
        .find(|m| m.is_default)
        .unwrap_or(&COACH_BUILTIN_MODELS[0])
}

/// Finds a built-in model by ID, returning `None` if unknown.
pub fn find_builtin_model(id: &str) -> Option<&'static CoachBuiltinModel> {
    COACH_BUILTIN_MODELS.iter().find(|m| m.id == id)
}

/// Finds a built-in model by ID, falling back to [`default_builtin_model`].
pub fn resolve_builtin_model(id: Option<&str>) -> &'static CoachBuiltinModel {
    id.and_then(find_builtin_model)
        .unwrap_or_else(default_builtin_model)
}

/// Default local app data directory where downloaded GGUF models are stored:
/// `<data_local_dir>/hipparchia-editor/models`.
pub fn default_models_dir() -> PathBuf {
    dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("hipparchia-editor")
        .join("models")
}

/// Full path of `model`'s `.gguf` file inside `models_dir`.
pub fn model_file_path(models_dir: &Path, model: &CoachBuiltinModel) -> PathBuf {
    models_dir.join(model.filename)
}

/// Temporary download path used while streaming a model file.
pub fn model_part_path(models_dir: &Path, model: &CoachBuiltinModel) -> PathBuf {
    models_dir.join(format!("{}.part", model.filename))
}

/// Returns `true` when `model`'s `.gguf` file exists on disk with a non-zero size.
pub fn is_model_downloaded(models_dir: &Path, model: &CoachBuiltinModel) -> bool {
    let path = model_file_path(models_dir, model);
    fs::metadata(&path).map(|m| m.is_file() && m.len() > 0).unwrap_or(false)
}

/// Deletes a downloaded model file (and any leftover `.part` file) from `models_dir`.
pub fn remove_downloaded_model(models_dir: &Path, model: &CoachBuiltinModel) -> io::Result<()> {
    let path = model_file_path(models_dir, model);
    if path.exists() {
        fs::remove_file(&path)?;
    }
    let part = model_part_path(models_dir, model);
    if part.exists() {
        let _ = fs::remove_file(&part);
    }
    Ok(())
}

/// Formats a byte count cleanly as MB or GB (binary GiB/MiB for concise UI display).
pub fn format_bytes_compact(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", bytes as f64 / GIB)
    } else {
        format!("{} MB", (bytes as f64 / MIB).round() as u64)
    }
}

/// Result of checking available disk space before downloading a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskSpaceCheck {
    pub available_bytes: Option<u64>,
    pub needed_bytes: u64,
    pub sufficient: bool,
    pub summary_text: String,
}

/// Checks whether the filesystem backing `models_dir` has enough free space to
/// download `model` (adds 64 MiB headroom for atomic rename / filesystem overhead).
pub fn check_disk_space_for_model(models_dir: &Path, model: &CoachBuiltinModel) -> DiskSpaceCheck {
    let needed_bytes = model.size_bytes.saturating_add(64 * 1024 * 1024);
    match available_disk_space(models_dir) {
        Some(avail) => {
            let sufficient = avail >= needed_bytes;
            let summary_text = if sufficient {
                format!(
                    "Disk space: {} free (needs ~{})",
                    format_bytes_compact(avail),
                    format_bytes_compact(model.size_bytes)
                )
            } else {
                format!(
                    "Low disk space: {} free, need at least {}",
                    format_bytes_compact(avail),
                    format_bytes_compact(needed_bytes)
                )
            };
            DiskSpaceCheck {
                available_bytes: Some(avail),
                needed_bytes,
                sufficient,
                summary_text,
            }
        }
        None => DiskSpaceCheck {
            available_bytes: None,
            needed_bytes,
            sufficient: true,
            summary_text: "Disk space check unavailable.".to_string(),
        },
    }
}

/// Returns free bytes available to the current user on the volume containing `path`
/// (walking up to the nearest existing ancestor directory if `path` does not exist yet).
pub fn available_disk_space(path: &Path) -> Option<u64> {
    let mut probe = path;
    while !probe.exists() {
        probe = probe.parent()?;
    }
    available_disk_space_existing(probe)
}

#[cfg(unix)]
fn available_disk_space_existing(path: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        return None;
    }
    #[allow(clippy::unnecessary_cast)]
    let avail_blocks = stat.f_bavail as u64;
    #[allow(clippy::unnecessary_cast)]
    let block_size = if stat.f_frsize > 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    Some(avail_blocks.saturating_mul(block_size))
}

#[cfg(windows)]
fn available_disk_space_existing(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_bytes_available: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_bytes_available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        None
    } else {
        Some(free_bytes_available)
    }
}

#[cfg(not(any(unix, windows)))]
fn available_disk_space_existing(_path: &Path) -> Option<u64> {
    None
}

/// Computes the lowercase hex SHA-256 digest of `path`.
pub fn compute_file_sha256(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

/// Verifies that `path` matches `expected_sha256` (case-insensitive hex).
pub fn verify_file_sha256(path: &Path, expected_sha256: &str) -> Result<(), String> {
    let actual =
        compute_file_sha256(path).map_err(|e| format!("Failed to read model file: {e}"))?;
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if actual != expected {
        return Err(format!(
            "SHA-256 mismatch for {}: expected {expected}, got {actual}",
            path.display()
        ));
    }
    Ok(())
}

/// Progress update emitted while downloading a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

/// Outcome of a model download attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelDownloadError {
    Cancelled,
    InsufficientSpace(String),
    Network(String),
    ChecksumMismatch { expected: String, actual: String },
    Io(String),
}

impl std::fmt::Display for ModelDownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => write!(f, "Download cancelled."),
            Self::InsufficientSpace(msg) => write!(f, "{msg}"),
            Self::Network(msg) => write!(f, "{msg}"),
            Self::ChecksumMismatch { expected, actual } => write!(
                f,
                "Downloaded model failed SHA-256 verification (expected {}..., got {}...).",
                &expected[..expected.len().min(12)],
                &actual[..actual.len().min(12)]
            ),
            Self::Io(msg) => write!(f, "{msg}"),
        }
    }
}

/// Downloads `model` into `models_dir`, streaming to `<filename>.part`, computing
/// SHA-256 incrementally, checking `cancel_flag`, and atomically renaming to the
/// final `.gguf` path only after the digest matches.
pub fn download_model_with_progress<F>(
    models_dir: &Path,
    model: &CoachBuiltinModel,
    cancel_flag: &AtomicBool,
    on_progress: F,
) -> Result<PathBuf, ModelDownloadError>
where
    F: FnMut(DownloadProgress),
{
    download_url_verified(
        models_dir,
        model.filename,
        model.url,
        model.size_bytes,
        model.sha256,
        cancel_flag,
        on_progress,
    )
}

/// Core verified streaming downloader (separated so unit tests can drive it against
/// a local loopback HTTP test server without hitting the internet).
pub fn download_url_verified<F>(
    models_dir: &Path,
    filename: &str,
    url: &str,
    expected_size_bytes: u64,
    expected_sha256: &str,
    cancel_flag: &AtomicBool,
    mut on_progress: F,
) -> Result<PathBuf, ModelDownloadError>
where
    F: FnMut(DownloadProgress),
{
    if cancel_flag.load(Ordering::Relaxed) {
        return Err(ModelDownloadError::Cancelled);
    }

    fs::create_dir_all(models_dir)
        .map_err(|e| ModelDownloadError::Io(format!("Failed to create models dir: {e}")))?;

    let needed = expected_size_bytes.saturating_add(64 * 1024 * 1024);
    if let Some(avail) = available_disk_space(models_dir) {
        if avail < needed {
            return Err(ModelDownloadError::InsufficientSpace(format!(
                "Not enough free disk space ({} free, need {}).",
                format_bytes_compact(avail),
                format_bytes_compact(needed)
            )));
        }
    }

    let final_path = models_dir.join(filename);
    let part_path = models_dir.join(format!("{filename}.part"));

    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(None)
        .build()
        .into();

    let resp = agent
        .get(url)
        .header("User-Agent", "hipparchia-editor/0.1")
        .call()
        .map_err(|e| ModelDownloadError::Network(format!("Download request failed: {e}")))?;

    let total_bytes = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(expected_size_bytes);

    let mut file = File::create(&part_path)
        .map_err(|e| ModelDownloadError::Io(format!("Failed to create temp model file: {e}")))?;
    let mut reader = resp.into_body().into_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();

    on_progress(DownloadProgress {
        downloaded_bytes: 0,
        total_bytes,
    });

    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            drop(file);
            let _ = fs::remove_file(&part_path);
            return Err(ModelDownloadError::Cancelled);
        }

        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(&part_path);
                return Err(ModelDownloadError::Network(format!(
                    "Download interrupted: {e}"
                )));
            }
        };

        if let Err(e) = file.write_all(&buf[..n]) {
            drop(file);
            let _ = fs::remove_file(&part_path);
            return Err(ModelDownloadError::Io(format!(
                "Failed writing model file: {e}"
            )));
        }
        hasher.update(&buf[..n]);
        downloaded = downloaded.saturating_add(n as u64);

        if last_emit.elapsed() >= Duration::from_millis(60) {
            on_progress(DownloadProgress {
                downloaded_bytes: downloaded,
                total_bytes,
            });
            last_emit = Instant::now();
        }
    }

    if let Err(e) = file.flush() {
        drop(file);
        let _ = fs::remove_file(&part_path);
        return Err(ModelDownloadError::Io(format!(
            "Failed flushing model file: {e}"
        )));
    }
    drop(file);

    on_progress(DownloadProgress {
        downloaded_bytes: downloaded,
        total_bytes,
    });

    if cancel_flag.load(Ordering::Relaxed) {
        let _ = fs::remove_file(&part_path);
        return Err(ModelDownloadError::Cancelled);
    }

    let actual_sha = hex_lower(&hasher.finalize());
    let expected_lower = expected_sha256.trim().to_ascii_lowercase();
    if actual_sha != expected_lower {
        let _ = fs::remove_file(&part_path);
        return Err(ModelDownloadError::ChecksumMismatch {
            expected: expected_lower,
            actual: actual_sha,
        });
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path).map_err(|e| {
        let _ = fs::remove_file(&part_path);
        ModelDownloadError::Io(format!("Failed finalizing downloaded model: {e}"))
    })?;

    Ok(final_path)
}

fn hex_lower(bytes: &[u8]) -> String {
    const LUT: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(LUT[(b >> 4) as usize] as char);
        out.push(LUT[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn model_catalogue_has_valid_pinned_entries_and_single_default() {
        assert_eq!(COACH_BUILTIN_MODELS.len(), 7);
        let defaults: Vec<_> = COACH_BUILTIN_MODELS
            .iter()
            .filter(|m| m.is_default)
            .collect();
        assert_eq!(defaults.len(), 1);
        assert_eq!(defaults[0].id, "qwen2.5-coder-1.5b");
        assert_eq!(default_builtin_model().id, "qwen2.5-coder-1.5b");

        // Ministral 3 3B is visible by default (Apache-2.0); Codestral 22B is hidden unless experimental models are enabled.
        let standard = visible_builtin_models(false);
        assert!(standard.iter().any(|m| m.id == "ministral-3-3b"));
        assert!(!standard.iter().any(|m| m.id == "codestral-22b"));
        let all_visible = visible_builtin_models(true);
        assert_eq!(all_visible.len(), COACH_BUILTIN_MODELS.len());
        let codestral = find_builtin_model("codestral-22b").expect("codestral entry");
        assert!(codestral.experimental);
        assert!(codestral.requires_download_confirm);
        assert_eq!(codestral.license, "Mistral AI Non-Production License");
        assert_eq!(
            codestral.note,
            Some("experimental - non-production licence, ~13 GB download, needs 16+ GB RAM")
        );

        let mut ids = HashSet::new();
        let mut filenames = HashSet::new();
        for m in COACH_BUILTIN_MODELS {
            assert!(ids.insert(m.id), "duplicate model id: {}", m.id);
            assert!(
                filenames.insert(m.filename),
                "duplicate filename: {}",
                m.filename
            );
            assert!(m.filename.ends_with(".gguf"));
            assert!(m.url.starts_with("https://huggingface.co/"));
            assert!(
                m.url.contains("/resolve/"),
                "URL must be pinned resolve URL: {}",
                m.url
            );
            assert!(
                !m.url.contains("/resolve/main/"),
                "URL must pin commit SHA instead of moving main branch: {}",
                m.url
            );
            assert!(m.size_bytes > 100_000_000);
            assert_eq!(m.sha256.len(), 64);
            assert!(m
                .sha256
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
            assert!(!m.license.is_empty());
        }
    }

    #[test]
    fn verify_file_sha256_accepts_match_and_rejects_mismatch() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("sample.gguf");
        fs::write(&path, b"hipparchia-gguf-test").expect("write");

        let expected = compute_file_sha256(&path).expect("compute");
        assert_eq!(expected.len(), 64);
        assert!(verify_file_sha256(&path, &expected).is_ok());
        assert!(verify_file_sha256(&path, &expected.to_ascii_uppercase()).is_ok());
        assert!(verify_file_sha256(&path, &"0".repeat(64)).is_err());
    }

    #[test]
    fn download_url_verified_streams_verifies_checksum_and_removes_model() {
        let payload = b"GGUF-mock-model-payload-for-hipparchia-coach-tests".repeat(64);
        let expected_sha = hex_lower(&Sha256::digest(&payload));

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let payload_srv = payload.clone();
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut req_buf = [0u8; 1024];
                let _ = stream.read(&mut req_buf);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload_srv.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&payload_srv);
            }
        });

        let temp = tempfile::tempdir().expect("tempdir");
        let models_dir = temp.path().join("models");
        let url = format!("http://{addr}/model.gguf");
        let cancel = AtomicBool::new(false);
        let mut progress_events = Vec::new();

        // 1. Valid checksum succeeds and writes final file without leaving .part behind.
        let path = download_url_verified(
            &models_dir,
            "test-model.gguf",
            &url,
            payload.len() as u64,
            &expected_sha,
            &cancel,
            |p| progress_events.push(p),
        )
        .expect("verified download");

        assert_eq!(path, models_dir.join("test-model.gguf"));
        assert!(path.is_file());
        assert!(!models_dir.join("test-model.gguf.part").exists());
        assert_eq!(fs::read(&path).expect("read"), payload);
        assert!(progress_events
            .last()
            .is_some_and(|p| p.downloaded_bytes == payload.len() as u64));

        // 2. Mismatched checksum fails and cleans up .part file.
        let bad_err = download_url_verified(
            &models_dir,
            "bad-model.gguf",
            &url,
            payload.len() as u64,
            &"f".repeat(64),
            &cancel,
            |_| {},
        )
        .expect_err("expected checksum mismatch");
        assert!(matches!(
            bad_err,
            ModelDownloadError::ChecksumMismatch { .. }
        ));
        assert!(!models_dir.join("bad-model.gguf").exists());
        assert!(!models_dir.join("bad-model.gguf.part").exists());

        server.join().expect("server thread");
    }

    #[test]
    fn download_url_verified_cancels_cleanly_and_removes_part_file() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_srv = Arc::clone(&cancel);

        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut req_buf = [0u8; 1024];
            let _ = stream.read(&mut req_buf);
            let header = "HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(header.as_bytes());
            let chunk = vec![b'x'; 4096];
            for _ in 0..10 {
                if stream.write_all(&chunk).is_err() {
                    break;
                }
                cancel_srv.store(true, Ordering::Relaxed);
                thread::sleep(Duration::from_millis(20));
            }
        });

        let temp = tempfile::tempdir().expect("tempdir");
        let models_dir = temp.path().join("models");
        let url = format!("http://{addr}/slow.gguf");
        let err = download_url_verified(
            &models_dir,
            "slow.gguf",
            &url,
            1_000_000,
            &"0".repeat(64),
            &cancel,
            |_| {},
        )
        .expect_err("expected cancel");
        assert_eq!(err, ModelDownloadError::Cancelled);
        assert!(!models_dir.join("slow.gguf").exists());
        assert!(!models_dir.join("slow.gguf.part").exists());

        let _ = server.join();
    }

    #[test]
    fn disk_space_check_reports_free_space_on_temp_dir() {
        let temp = tempfile::tempdir().expect("tempdir");
        let nested = temp.path().join("does-not-exist-yet").join("models");
        let check = check_disk_space_for_model(&nested, default_builtin_model());
        assert!(check.available_bytes.is_some());
        assert!(check.summary_text.contains("Disk space") || check.summary_text.contains("Low disk"));
    }

    #[test]
    fn remove_downloaded_model_deletes_gguf_and_part() {
        let temp = tempfile::tempdir().expect("tempdir");
        let model = &COACH_BUILTIN_MODELS[1];
        let gguf = model_file_path(temp.path(), model);
        let part = model_part_path(temp.path(), model);
        fs::write(&gguf, b"weights").expect("write gguf");
        fs::write(&part, b"partial").expect("write part");
        assert!(is_model_downloaded(temp.path(), model));

        remove_downloaded_model(temp.path(), model).expect("remove");
        assert!(!is_model_downloaded(temp.path(), model));
        assert!(!gguf.exists());
        assert!(!part.exists());
    }
}
