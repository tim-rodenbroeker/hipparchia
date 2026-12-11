//! Built-in desktop Coach model catalogue, local storage, free-space check,
//! streaming HTTPS downloader with progress/cancel, and SHA-256 verification.

use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Metadata for one file part of a curated GGUF model (single-file models have 1 part;
/// split GGUFs such as Qwen4-35B-A3B have multiple sequential parts loaded via part 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoachModelPart {
    pub filename: &'static str,
    pub url: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
}

/// Minimum detected GPU memory (in MiB) required before offering `Qwen4-35B-A3B`.
/// 31 GiB (31,744 MiB) admits 32 GB GPUs (e.g. RTX 5090 reporting 32,579 MiB) and
/// 48–64+ GB Apple Silicon Macs while hiding it on 24 GB GPUs and 24 GB Macs.
pub const QWEN4_35B_A3B_MIN_VRAM_MIB: u64 = 31 * 1024;

const QWEN4_35B_A3B_PARTS: &[CoachModelPart] = &[
    CoachModelPart {
        filename: "Qwen4-35B-A3B-Q4_K_M-00001-of-00003.gguf",
        url: "https://huggingface.co/ggml-org/Qwen4-35B-A3B-GGUF/resolve/a13293c9b6e09d4a3d767b3f5cad8e0b8491eb11/Qwen4-35B-A3B-Q4_K_M-00001-of-00003.gguf",
        size_bytes: 10_948_032,
        sha256: "3541f3a49fa532033534566924d059f408365636fb0bb7e43743e3a1868e972c",
    },
    CoachModelPart {
        filename: "Qwen4-35B-A3B-Q4_K_M-00002-of-00003.gguf",
        url: "https://huggingface.co/ggml-org/Qwen4-35B-A3B-GGUF/resolve/a13293c9b6e09d4a3d767b3f5cad8e0b8491eb11/Qwen4-35B-A3B-Q4_K_M-00002-of-00003.gguf",
        size_bytes: 27_989_660_224,
        sha256: "5adee87dac6970b651dae0221d822f8ffbe99f3dbd49b9f654c750ae091a0634",
    },
    CoachModelPart {
        filename: "Qwen4-35B-A3B-Q4_K_M-00003-of-00003.gguf",
        url: "https://huggingface.co/ggml-org/Qwen4-35B-A3B-GGUF/resolve/a13293c9b6e09d4a3d767b3f5cad8e0b8491eb11/Qwen4-35B-A3B-Q4_K_M-00003-of-00003.gguf",
        size_bytes: 4_897_230_240,
        sha256: "70d8ede707bb6c36bdd91c3d728b76378e61a991177cdcc7b65bee70dde5f5e7",
    },
];

/// Metadata for a curated GGUF (Q4_K_M) model supported by the built-in `llama-server`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoachBuiltinModel {
    pub id: &'static str,
    pub label: &'static str,
    pub quant: &'static str,
    /// Filename passed to `llama-server -m` (for split GGUFs, this is part 1).
    pub filename: &'static str,
    pub url: &'static str,
    /// Total download size in bytes across all parts.
    pub size_bytes: u64,
    pub sha256: &'static str,
    /// Optional explicit multi-part list for split GGUFs (empty for single-file models).
    pub parts: &'static [CoachModelPart],
    pub license: &'static str,
    pub recommended_ram_gb: u32,
    pub note: Option<&'static str>,
    pub is_default: bool,
    pub experimental: bool,
    pub requires_download_confirm: bool,
    pub retired: bool,
    /// Optional minimum detected GPU VRAM (in MiB) required to show this model in the picker.
    pub min_gpu_vram_mib: Option<u64>,
}

/// Editable list of curated GGUF Q4_K_M models, ordered best-first
/// (mirrors `web/editor/src/coach.ts`, plus desktop-only larger/experimental picks).
///
/// Every URL is pinned to an exact Hugging Face commit SHA with its verified
/// LFS byte size and SHA-256 digest.
pub const COACH_BUILTIN_MODELS: &[CoachBuiltinModel] = &[
    CoachBuiltinModel {
        id: "gemma-4-e4b",
        label: "Gemma 4 E4B",
        quant: "Q4_K_M",
        filename: "gemma-4-E4B-it-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/gemma-4-E4B-it-GGUF/resolve/bfc15c382204943c3a8fff0c750b94ae2364d7a3/gemma-4-E4B-it-Q4_K_M.gguf",
        size_bytes: 4_977_171_584,
        sha256: "85a896a047553e842f25297ee5b031d64ff30147d9c4af17b1e4b394cd1fab87",
        parts: &[],
        license: "Apache-2.0",
        recommended_ram_gb: 12,
        note: Some("default"),
        is_default: true,
        experimental: false,
        requires_download_confirm: false,
        retired: false,
        min_gpu_vram_mib: None,
    },
    CoachBuiltinModel {
        id: "qwen4-35b-a3b",
        label: "Qwen4-35B-A3B",
        quant: "Q4_K_M",
        filename: "Qwen4-35B-A3B-Q4_K_M-00001-of-00003.gguf",
        url: "https://huggingface.co/ggml-org/Qwen4-35B-A3B-GGUF/resolve/a13293c9b6e09d4a3d767b3f5cad8e0b8491eb11/Qwen4-35B-A3B-Q4_K_M-00001-of-00003.gguf",
        size_bytes: 32_897_838_496,
        sha256: "3541f3a49fa532033534566924d059f408365636fb0bb7e43743e3a1868e972c",
        parts: QWEN4_35B_A3B_PARTS,
        license: "Apache-2.0",
        recommended_ram_gb: 32,
        note: Some("large, ~31 GB download"),
        is_default: false,
        experimental: false,
        requires_download_confirm: true,
        retired: false,
        min_gpu_vram_mib: Some(QWEN4_35B_A3B_MIN_VRAM_MIB),
    },
    CoachBuiltinModel {
        id: "gemma-4-e2b",
        label: "Gemma 4 E2B",
        quant: "Q4_K_M",
        filename: "gemma-4-E2B-it-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/gemma-4-E2B-it-GGUF/resolve/0314792d7f1f7e229411f620751375812bb9faf2/gemma-4-E2B-it-Q4_K_M.gguf",
        size_bytes: 3_106_738_272,
        sha256: "740185b21d22ceb83a11c3aa62ad5842ef32c70f6096d756bbee85a1e4ec34b8",
        parts: &[],
        license: "Apache-2.0",
        recommended_ram_gb: 8,
        note: Some("lighter"),
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
        retired: false,
        min_gpu_vram_mib: None,
    },
    CoachBuiltinModel {
        id: "qwen3.5-4b",
        label: "Qwen3.5 4B",
        quant: "Q4_K_M",
        filename: "Qwen3.5-4B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523/Qwen3.5-4B-Q4_K_M.gguf",
        size_bytes: 2_740_937_888,
        sha256: "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
        parts: &[],
        license: "Apache-2.0",
        recommended_ram_gb: 8,
        note: None,
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
        retired: false,
        min_gpu_vram_mib: None,
    },
    CoachBuiltinModel {
        id: "qwen3-4b",
        label: "Qwen3 4B",
        quant: "Q4_K_M",
        filename: "Qwen3-4B-Q4_K_M.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-4B-GGUF/resolve/bc640142c66e1fdd12af0bd68f40445458f3869b/Qwen3-4B-Q4_K_M.gguf",
        size_bytes: 2_497_280_256,
        sha256: "7485fe6f11af29433bc51cab58009521f205840f5b4ae3a32fa7f92e8534fdf5",
        parts: &[],
        license: "Apache-2.0",
        recommended_ram_gb: 8,
        note: None,
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
        retired: false,
        min_gpu_vram_mib: None,
    },
    CoachBuiltinModel {
        id: "ministral-3-3b",
        label: "Ministral 3 3B",
        quant: "Q4_K_M",
        filename: "Ministral-3-3B-Instruct-2512-Q4_K_M.gguf",
        url: "https://huggingface.co/mistralai/Ministral-3-3B-Instruct-2512-GGUF/resolve/eb599d408350ea2bb60452cb86be7c7b2fc28227/Ministral-3-3B-Instruct-2512-Q4_K_M.gguf",
        size_bytes: 2_147_023_008,
        sha256: "9ed150d4367e68df0ac8e1540f6ddc65b42d0ee26378329d1ecbca60f93fc5f8",
        parts: &[],
        license: "Apache-2.0",
        recommended_ram_gb: 8,
        note: None,
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
        retired: false,
        min_gpu_vram_mib: None,
    },
    CoachBuiltinModel {
        id: "codestral-22b",
        label: "Codestral 22B",
        quant: "Q4_K_M",
        filename: "Codestral-22B-v0.1-Q4_K_M.gguf",
        url: "https://huggingface.co/bartowski/Codestral-22B-v0.1-GGUF/resolve/0e6abe14d6aeaf2c99d5dc9973205e8e38692d90/Codestral-22B-v0.1-Q4_K_M.gguf",
        size_bytes: 13_341_237_600,
        sha256: "003e48ed892850b80994fcddca2bd6b833b092a4ef2db2853c33a3144245e06c",
        parts: &[],
        license: "Mistral AI Non-Production License",
        recommended_ram_gb: 16,
        note: Some("experimental - non-production licence, ~13 GB download, needs 16+ GB RAM"),
        is_default: false,
        experimental: true,
        requires_download_confirm: true,
        retired: false,
        min_gpu_vram_mib: None,
    },
];

/// Previously offered models kept only for users who already downloaded them.
/// Never offered for new downloads; shown as "no longer offered" with `[REMOVE]`
/// when present on disk so existing installations keep working and can clean up.
pub const RETIRED_BUILTIN_MODELS: &[CoachBuiltinModel] = &[
    CoachBuiltinModel {
        id: "qwen2.5-coder-1.5b",
        label: "Qwen2.5-Coder 1.5B",
        quant: "Q4_K_M",
        filename: "qwen2.5-coder-1.5b-instruct-q4_k_m.gguf",
        url: "https://huggingface.co/Qwen/Qwen2.5-Coder-1.5B-Instruct-GGUF/resolve/f86cb2c1fa58255f8052cc32aeede1b7482d4361/qwen2.5-coder-1.5b-instruct-q4_k_m.gguf",
        size_bytes: 1_117_320_768,
        sha256: "cc324af070c2ecbfd324a30884d2f951a7ff756aba85cb811a6ec436933bb046",
        parts: &[],
        license: "Apache-2.0",
        recommended_ram_gb: 8,
        note: Some("no longer offered"),
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
        retired: true,
        min_gpu_vram_mib: None,
    },
    CoachBuiltinModel {
        id: "qwen2.5-coder-0.5b",
        label: "Qwen2.5-Coder 0.5B",
        quant: "Q4_K_M",
        filename: "qwen2.5-coder-0.5b-instruct-q4_k_m.gguf",
        url: "https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF/resolve/ebb2015119c907b064c512bf053e945850b5875f/qwen2.5-coder-0.5b-instruct-q4_k_m.gguf",
        size_bytes: 491_400_064,
        sha256: "1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32",
        parts: &[],
        license: "Apache-2.0",
        recommended_ram_gb: 4,
        note: Some("no longer offered"),
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
        retired: true,
        min_gpu_vram_mib: None,
    },
    CoachBuiltinModel {
        id: "qwen3.5-2b",
        label: "Qwen3.5 2B",
        quant: "Q4_K_M",
        filename: "Qwen3.5-2B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/resolve/f6d5376be1edb4d416d56da11e5397a961aca8ae/Qwen3.5-2B-Q4_K_M.gguf",
        size_bytes: 1_280_835_840,
        sha256: "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223",
        parts: &[],
        license: "Apache-2.0",
        recommended_ram_gb: 12,
        note: Some("no longer offered"),
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
        retired: true,
        min_gpu_vram_mib: None,
    },
    CoachBuiltinModel {
        id: "smollm2-1.7b",
        label: "SmolLM2 1.7B",
        quant: "Q4_K_M",
        filename: "smollm2-1.7b-instruct-q4_k_m.gguf",
        url: "https://huggingface.co/HuggingFaceTB/SmolLM2-1.7B-Instruct-GGUF/resolve/2d4a76a30b4af41ecd395c35725ac11688d4cfe4/smollm2-1.7b-instruct-q4_k_m.gguf",
        size_bytes: 1_055_609_536,
        sha256: "decd2598bc2c8ed08c19adc3c8fdd461ee19ed5708679d1c54ef54a5a30d4f33",
        parts: &[],
        license: "Apache-2.0",
        recommended_ram_gb: 8,
        note: Some("no longer offered"),
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
        retired: true,
        min_gpu_vram_mib: None,
    },
    CoachBuiltinModel {
        id: "llama-3.2-1b",
        label: "Llama 3.2 1B",
        quant: "Q4_K_M",
        filename: "Llama-3.2-1B-Instruct-Q4_K_M.gguf",
        url: "https://huggingface.co/bartowski/Llama-3.2-1B-Instruct-GGUF/resolve/067b946cf014b7c697f3654f621d577a3e3afd1c/Llama-3.2-1B-Instruct-Q4_K_M.gguf",
        size_bytes: 807_694_464,
        sha256: "6f85a640a97cf2bf5b8e764087b1e83da0fdb51d7c9fab7d0fece9385611df83",
        parts: &[],
        license: "Llama-3.2",
        recommended_ram_gb: 4,
        note: Some("no longer offered"),
        is_default: false,
        experimental: false,
        requires_download_confirm: false,
        retired: true,
        min_gpu_vram_mib: None,
    },
];

/// Returns all GGUF file parts for `model` (1 part for single-file models, N parts for split GGUFs).
pub fn model_parts(model: &CoachBuiltinModel) -> Vec<CoachModelPart> {
    if !model.parts.is_empty() {
        model.parts.to_vec()
    } else {
        vec![CoachModelPart {
            filename: model.filename,
            url: model.url,
            size_bytes: model.size_bytes,
            sha256: model.sha256,
        }]
    }
}

/// Returns models visible in the picker for the current `include_experimental` setting
/// and detected GPU memory (`gpu_vram_mib`, `None` hides GPU-gated models).
pub fn visible_builtin_models_for_gpu(
    include_experimental: bool,
    gpu_vram_mib: Option<u64>,
) -> Vec<&'static CoachBuiltinModel> {
    COACH_BUILTIN_MODELS
        .iter()
        .filter(|m| {
            (include_experimental || !m.experimental)
                && m.min_gpu_vram_mib
                    .is_none_or(|min| gpu_vram_mib.is_some_and(|vram| vram >= min))
        })
        .collect()
}

/// Returns models visible in the picker without GPU-gated models (conservative default).
pub fn visible_builtin_models(include_experimental: bool) -> Vec<&'static CoachBuiltinModel> {
    visible_builtin_models_for_gpu(include_experimental, None)
}

/// Returns the default built-in model (`Gemma 4 E4B`).
pub fn default_builtin_model() -> &'static CoachBuiltinModel {
    COACH_BUILTIN_MODELS
        .iter()
        .find(|m| m.is_default)
        .unwrap_or(&COACH_BUILTIN_MODELS[0])
}

/// Converts a raw byte count of total system RAM into rounded GiB for model matching.
///
/// Rounds to the nearest GiB so e.g. an 8 GB Linux laptop reporting ~7.6 GiB in
/// `/proc/meminfo` (after BIOS/iGPU reservation) maps to 8 GB, and a 12 GB machine
/// reporting ~11.6 GiB maps to 12 GB.
pub fn ram_bytes_to_gb(bytes: u64) -> Option<u32> {
    if bytes == 0 {
        return None;
    }
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let gib = (bytes as f64 / GIB).round();
    if !gib.is_finite() || gib < 1.0 {
        return Some(1);
    }
    Some(gib.min(u32::MAX as f64) as u32)
}

/// Parses Linux `/proc/meminfo` contents and returns `MemTotal` in bytes.
pub fn parse_proc_meminfo_total_bytes(contents: &str) -> Option<u64> {
    for line in contents.lines() {
        let Some(rest) = line.strip_prefix("MemTotal:") else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let val = parts.next()?.parse::<u64>().ok()?;
        if val == 0 {
            return None;
        }
        let mult: u64 = match parts.next().map(str::to_ascii_lowercase).as_deref() {
            Some("b") => 1,
            Some("kb") | Some("kib") | None => 1024,
            Some("mb") | Some("mib") => 1024 * 1024,
            Some("gb") | Some("gib") => 1024 * 1024 * 1024,
            _ => return None,
        };
        return val.checked_mul(mult);
    }
    None
}

/// Detects total physical system RAM in bytes using lightweight platform APIs.
#[cfg(target_os = "linux")]
pub fn detect_system_ram_bytes() -> Option<u64> {
    let contents = fs::read_to_string("/proc/meminfo").ok()?;
    parse_proc_meminfo_total_bytes(&contents)
}

/// Detects total physical system RAM in bytes using lightweight platform APIs.
#[cfg(target_os = "macos")]
pub fn detect_system_ram_bytes() -> Option<u64> {
    let mut memsize: u64 = 0;
    let mut len = std::mem::size_of::<u64>();
    let rc = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&mut memsize as *mut u64).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && memsize > 0).then_some(memsize)
}

/// Detects total physical system RAM in bytes using lightweight platform APIs.
#[cfg(all(unix, not(target_os = "linux"), not(target_os = "macos")))]
pub fn detect_system_ram_bytes() -> Option<u64> {
    let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if pages <= 0 || page_size <= 0 {
        return None;
    }
    (pages as u64).checked_mul(page_size as u64)
}

/// Detects total physical system RAM in bytes using lightweight platform APIs.
#[cfg(windows)]
pub fn detect_system_ram_bytes() -> Option<u64> {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        _dw_memory_load: u32,
        ull_total_phys: u64,
        _ull_avail_phys: u64,
        _ull_total_page_file: u64,
        _ull_avail_page_file: u64,
        _ull_total_virtual: u64,
        _ull_avail_virtual: u64,
        _ull_avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut status: MemoryStatusEx = unsafe { std::mem::zeroed() };
    status.dw_length = std::mem::size_of::<MemoryStatusEx>() as u32;
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    (ok != 0 && status.ull_total_phys > 0).then_some(status.ull_total_phys)
}

/// Detects total physical system RAM in bytes using lightweight platform APIs.
#[cfg(not(any(unix, windows)))]
pub fn detect_system_ram_bytes() -> Option<u64> {
    None
}

/// Detects total physical system RAM rounded to the nearest GiB.
pub fn detect_system_ram_gb() -> Option<u32> {
    detect_system_ram_bytes().and_then(ram_bytes_to_gb)
}

/// Selects the best standard built-in model that fits `total_ram_gb`.
///
/// - `None` (RAM unknown) or `>= 12 GB`: keeps the catalogue default (`Gemma 4 E4B`).
/// - `8..=11 GB` (including `<= 10 GB` machines): selects the first standard model whose
///   `recommended_ram_gb <= total_ram_gb` (`Gemma 4 E2B`).
/// - `< 8 GB`: selects the smallest standard model (`Ministral 3 3B`).
pub fn default_builtin_model_for_ram(total_ram_gb: Option<u32>) -> &'static CoachBuiltinModel {
    let Some(ram_gb) = total_ram_gb else {
        return default_builtin_model();
    };
    let standard = || {
        COACH_BUILTIN_MODELS.iter().filter(|m| {
            !m.retired
                && !m.experimental
                && !m.requires_download_confirm
                && m.min_gpu_vram_mib.is_none()
        })
    };
    if let Some(best_fit) = standard().find(|m| m.recommended_ram_gb <= ram_gb) {
        return best_fit;
    }
    standard()
        .min_by_key(|m| (m.recommended_ram_gb, m.size_bytes))
        .unwrap_or_else(default_builtin_model)
}

/// Returns a short non-blocking warning when `model` recommends more RAM than
/// `total_ram_gb` suggests is available on this machine.
pub fn model_ram_warning(
    model: &CoachBuiltinModel,
    total_ram_gb: Option<u32>,
) -> Option<String> {
    let ram_gb = total_ram_gb?;
    if ram_gb < model.recommended_ram_gb {
        Some(format!(
            "Warning: {} recommends >={} GB RAM (this machine has ~{} GB) and may be slow or run out of memory.",
            model.label, model.recommended_ram_gb, ram_gb
        ))
    } else {
        None
    }
}

/// Finds a built-in model by ID across offered and retired models, returning `None` if unknown.
pub fn find_builtin_model(id: &str) -> Option<&'static CoachBuiltinModel> {
    COACH_BUILTIN_MODELS
        .iter()
        .chain(RETIRED_BUILTIN_MODELS.iter())
        .find(|m| m.id == id)
}

/// Finds a built-in model by ID, falling back to [`default_builtin_model`].
pub fn resolve_builtin_model(id: Option<&str>) -> &'static CoachBuiltinModel {
    id.and_then(find_builtin_model)
        .unwrap_or_else(default_builtin_model)
}

/// Resolves the initial built-in model at startup:
/// - Saved offered models are preserved.
/// - Saved retired models are preserved only while their `.gguf` file is still on disk
///   so existing users keep working without a forced re-download.
/// - When no model was saved explicitly and the default is not downloaded yet,
///   an already-downloaded retired model is preserved instead of breaking the setup.
/// - Fresh setups (and removed retired models) fall back to [`default_builtin_model_for_ram`].
pub fn resolve_initial_builtin_model_for_ram(
    saved_id: Option<&str>,
    models_dir: &Path,
    total_ram_gb: Option<u32>,
) -> &'static CoachBuiltinModel {
    let fallback_default = default_builtin_model_for_ram(total_ram_gb);
    if let Some(model) = saved_id.and_then(find_builtin_model) {
        if !model.retired || is_model_downloaded(models_dir, model) {
            return model;
        }
        return fallback_default;
    }
    if saved_id.is_none() && !is_model_downloaded(models_dir, fallback_default) {
        if let Some(installed_retired) = RETIRED_BUILTIN_MODELS
            .iter()
            .find(|m| is_model_downloaded(models_dir, m))
        {
            return installed_retired;
        }
    }
    fallback_default
}

/// Resolves the initial built-in model at startup without RAM-based adjustment.
pub fn resolve_initial_builtin_model(
    saved_id: Option<&str>,
    models_dir: &Path,
) -> &'static CoachBuiltinModel {
    resolve_initial_builtin_model_for_ram(saved_id, models_dir, None)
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

/// Returns `true` when every `.gguf` file part for `model` exists on disk with a non-zero size.
pub fn is_model_downloaded(models_dir: &Path, model: &CoachBuiltinModel) -> bool {
    model_parts(model).into_iter().all(|part| {
        let path = models_dir.join(part.filename);
        fs::metadata(&path)
            .map(|m| m.is_file() && m.len() > 0)
            .unwrap_or(false)
    })
}

/// Deletes every downloaded `.gguf` part (and any leftover `.part` temp files) from `models_dir`.
pub fn remove_downloaded_model(models_dir: &Path, model: &CoachBuiltinModel) -> io::Result<()> {
    for part in model_parts(model) {
        let path = models_dir.join(part.filename);
        if path.exists() {
            fs::remove_file(&path)?;
        }
        let temp_part = models_dir.join(format!("{}.part", part.filename));
        if temp_part.exists() {
            let _ = fs::remove_file(&temp_part);
        }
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

/// Downloads `model` (all parts for split GGUFs) into `models_dir`, streaming each part
/// to `<filename>.part`, verifying SHA-256 incrementally, checking `cancel_flag`, and
/// atomically renaming to the final `.gguf` path only after the digest matches.
/// Returns the path of the primary `.gguf` file (part 1 for split GGUFs, which `llama-server -m` loads).
pub fn download_model_with_progress<F>(
    models_dir: &Path,
    model: &CoachBuiltinModel,
    cancel_flag: &AtomicBool,
    on_progress: F,
) -> Result<PathBuf, ModelDownloadError>
where
    F: FnMut(DownloadProgress),
{
    let parts = model_parts(model);
    let specs: Vec<(&str, &str, u64, &str)> = parts
        .iter()
        .map(|p| (p.filename, p.url, p.size_bytes, p.sha256))
        .collect();
    download_parts_verified(models_dir, &specs, cancel_flag, on_progress)
}

/// Downloads and SHA-256-verifies one or more sequential GGUF parts, emitting cumulative
/// progress across all parts and returning the path of the first part.
pub fn download_parts_verified<F>(
    models_dir: &Path,
    parts: &[(&str, &str, u64, &str)],
    cancel_flag: &AtomicBool,
    mut on_progress: F,
) -> Result<PathBuf, ModelDownloadError>
where
    F: FnMut(DownloadProgress),
{
    if parts.is_empty() {
        return Err(ModelDownloadError::Io("Model has no file parts.".to_string()));
    }
    if cancel_flag.load(Ordering::Relaxed) {
        return Err(ModelDownloadError::Cancelled);
    }

    fs::create_dir_all(models_dir)
        .map_err(|e| ModelDownloadError::Io(format!("Failed to create models dir: {e}")))?;

    let total_bytes: u64 = parts
        .iter()
        .fold(0u64, |acc, (_, _, sz, _)| acc.saturating_add(*sz));
    let mut already_verified_bytes: u64 = 0;
    let mut part_already_ok = Vec::with_capacity(parts.len());
    for &(filename, _, size_bytes, sha256) in parts {
        let path = models_dir.join(filename);
        let ok = fs::metadata(&path)
            .map(|m| m.is_file() && m.len() == size_bytes)
            .unwrap_or(false)
            && verify_file_sha256(&path, sha256).is_ok();
        if ok {
            already_verified_bytes = already_verified_bytes.saturating_add(size_bytes);
        }
        part_already_ok.push(ok);
    }

    let remaining_bytes = total_bytes.saturating_sub(already_verified_bytes);
    if remaining_bytes > 0 {
        let needed = remaining_bytes.saturating_add(64 * 1024 * 1024);
        if let Some(avail) = available_disk_space(models_dir) {
            if avail < needed {
                return Err(ModelDownloadError::InsufficientSpace(format!(
                    "Not enough free disk space ({} free, need {}).",
                    format_bytes_compact(avail),
                    format_bytes_compact(needed)
                )));
            }
        }
    }

    let mut completed_bytes: u64 = 0;
    for (idx, &(filename, url, size_bytes, sha256)) in parts.iter().enumerate() {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(ModelDownloadError::Cancelled);
        }
        if part_already_ok[idx] {
            completed_bytes = completed_bytes.saturating_add(size_bytes);
            on_progress(DownloadProgress {
                downloaded_bytes: completed_bytes,
                total_bytes,
            });
            continue;
        }
        let base = completed_bytes;
        download_url_verified(
            models_dir,
            filename,
            url,
            size_bytes,
            sha256,
            cancel_flag,
            |p| {
                on_progress(DownloadProgress {
                    downloaded_bytes: base.saturating_add(p.downloaded_bytes),
                    total_bytes,
                });
            },
        )?;
        completed_bytes = completed_bytes.saturating_add(size_bytes);
    }

    Ok(models_dir.join(parts[0].0))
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
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;
    use std::thread;

    fn drain_http_request(stream: &mut TcpStream) {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut data = Vec::new();
        let mut buf = [0u8; 1024];
        loop {
            if data.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => data.extend_from_slice(&buf[..n]),
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }

    #[test]
    fn model_catalogue_has_valid_pinned_entries_and_single_default() {
        assert_eq!(COACH_BUILTIN_MODELS.len(), 7);
        let offered_ids: Vec<&str> = COACH_BUILTIN_MODELS.iter().map(|m| m.id).collect();
        assert_eq!(
            offered_ids,
            vec![
                "gemma-4-e4b",
                "qwen4-35b-a3b",
                "gemma-4-e2b",
                "qwen3.5-4b",
                "qwen3-4b",
                "ministral-3-3b",
                "codestral-22b",
            ],
            "desktop models should be ordered best-first with retired models removed"
        );
        let defaults: Vec<_> = COACH_BUILTIN_MODELS
            .iter()
            .filter(|m| m.is_default)
            .collect();
        assert_eq!(defaults.len(), 1);
        assert_eq!(defaults[0].id, "gemma-4-e4b");
        assert_eq!(default_builtin_model().id, "gemma-4-e4b");

        // Qwen4-35B-A3B is hidden unless GPU VRAM >= 31 GiB (no experimental toggle needed).
        let standard_no_gpu = visible_builtin_models_for_gpu(false, None);
        assert!(standard_no_gpu.iter().any(|m| m.id == "ministral-3-3b"));
        assert!(!standard_no_gpu.iter().any(|m| m.id == "codestral-22b"));
        assert!(!standard_no_gpu.iter().any(|m| m.id == "qwen4-35b-a3b"));
        assert!(standard_no_gpu.iter().all(|m| !m.retired));

        let standard_24gb = visible_builtin_models_for_gpu(false, Some(24_564));
        assert!(!standard_24gb.iter().any(|m| m.id == "qwen4-35b-a3b"));
        let standard_32gb = visible_builtin_models_for_gpu(false, Some(32_579));
        assert!(standard_32gb.iter().any(|m| m.id == "qwen4-35b-a3b"));
        assert!(!standard_32gb.iter().any(|m| m.id == "codestral-22b"));

        let qwen4 = find_builtin_model("qwen4-35b-a3b").expect("qwen4 entry");
        assert!(!qwen4.experimental);
        assert!(qwen4.requires_download_confirm);
        assert_eq!(qwen4.license, "Apache-2.0");
        assert_eq!(qwen4.note, Some("large, ~31 GB download"));
        assert_eq!(qwen4.min_gpu_vram_mib, Some(QWEN4_35B_A3B_MIN_VRAM_MIB));
        assert_eq!(qwen4.parts.len(), 3);
        let parts_sum: u64 = qwen4.parts.iter().map(|p| p.size_bytes).sum();
        assert_eq!(qwen4.size_bytes, parts_sum);
        assert_eq!(qwen4.filename, qwen4.parts[0].filename);

        let all_visible = visible_builtin_models_for_gpu(true, Some(32_579));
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
        for m in COACH_BUILTIN_MODELS
            .iter()
            .chain(RETIRED_BUILTIN_MODELS.iter())
        {
            assert!(ids.insert(m.id), "duplicate model id: {}", m.id);
            for part in model_parts(m) {
                assert!(
                    filenames.insert(part.filename),
                    "duplicate filename: {}",
                    part.filename
                );
                assert!(part.filename.ends_with(".gguf"));
                assert!(part.url.starts_with("https://huggingface.co/"));
                assert!(
                    part.url.contains("/resolve/"),
                    "URL must be pinned resolve URL: {}",
                    part.url
                );
                assert!(
                    !part.url.contains("/resolve/main/"),
                    "URL must pin commit SHA instead of moving main branch: {}",
                    part.url
                );
                assert!(part.size_bytes > 1_000_000);
                assert_eq!(part.sha256.len(), 64);
                assert!(part
                    .sha256
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
            }
            assert!(m.size_bytes > 100_000_000);
            assert!(!m.license.is_empty());
        }
        assert!(RETIRED_BUILTIN_MODELS.iter().all(|m| m.retired && !m.is_default));
    }

    #[test]
    fn split_gguf_download_verifies_all_parts_and_returns_first_part() {
        let p1 = b"SPLIT-GGUF-PART-1-".repeat(32);
        let p2 = b"SPLIT-GGUF-PART-2-".repeat(48);
        let p3 = b"SPLIT-GGUF-PART-3-".repeat(24);
        let sha1 = hex_lower(&Sha256::digest(&p1));
        let sha2 = hex_lower(&Sha256::digest(&p2));
        let sha3 = hex_lower(&Sha256::digest(&p3));

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let payloads = vec![p1.clone(), p2.clone(), p3.clone()];
        let server = thread::spawn(move || {
            for body in payloads {
                let (mut stream, _) = listener.accept().expect("accept");
                drain_http_request(&mut stream);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });

        let temp = tempfile::tempdir().expect("tempdir");
        let models_dir = temp.path().join("models");
        let url1 = format!("http://{addr}/part1.gguf");
        let url2 = format!("http://{addr}/part2.gguf");
        let url3 = format!("http://{addr}/part3.gguf");
        let cancel = AtomicBool::new(false);
        let mut progress = Vec::new();

        let specs = [
            ("m-00001-of-00003.gguf", url1.as_str(), p1.len() as u64, sha1.as_str()),
            ("m-00002-of-00003.gguf", url2.as_str(), p2.len() as u64, sha2.as_str()),
            ("m-00003-of-00003.gguf", url3.as_str(), p3.len() as u64, sha3.as_str()),
        ];
        let first_path = download_parts_verified(&models_dir, &specs, &cancel, |p| {
            progress.push(p);
        })
        .expect("split download");

        assert_eq!(first_path, models_dir.join("m-00001-of-00003.gguf"));
        assert_eq!(fs::read(models_dir.join("m-00001-of-00003.gguf")).unwrap(), p1);
        assert_eq!(fs::read(models_dir.join("m-00002-of-00003.gguf")).unwrap(), p2);
        assert_eq!(fs::read(models_dir.join("m-00003-of-00003.gguf")).unwrap(), p3);
        let total = (p1.len() + p2.len() + p3.len()) as u64;
        assert_eq!(progress.last().map(|p| p.downloaded_bytes), Some(total));
        assert_eq!(progress.last().map(|p| p.total_bytes), Some(total));
        server.join().expect("server thread");

        // Also check is_model_downloaded / remove_downloaded_model require all 3 parts for Qwen4-35B-A3B.
        let qwen4 = find_builtin_model("qwen4-35b-a3b").expect("qwen4");
        let qdir = temp.path().join("qwen4");
        fs::create_dir_all(&qdir).expect("mkdir");
        fs::write(qdir.join(qwen4.parts[0].filename), b"p1").expect("w1");
        fs::write(qdir.join(qwen4.parts[1].filename), b"p2").expect("w2");
        assert!(!is_model_downloaded(&qdir, qwen4), "missing part 3 must not count as downloaded");
        fs::write(qdir.join(qwen4.parts[2].filename), b"p3").expect("w3");
        assert!(is_model_downloaded(&qdir, qwen4));
        remove_downloaded_model(&qdir, qwen4).expect("remove all parts");
        assert!(!is_model_downloaded(&qdir, qwen4));
        for part in qwen4.parts {
            assert!(!qdir.join(part.filename).exists());
        }
    }

    #[test]
    fn resolve_initial_builtin_model_preserves_downloaded_retired_model_and_defaults_fresh_setup() {
        let temp = tempfile::tempdir().expect("tempdir");

        // Fresh setup -> new default (Gemma 4 E4B)
        assert_eq!(
            resolve_initial_builtin_model(None, temp.path()).id,
            "gemma-4-e4b"
        );
        // Saved retired model that is NOT on disk -> fall back to new default
        assert_eq!(
            resolve_initial_builtin_model(Some("qwen2.5-coder-1.5b"), temp.path()).id,
            "gemma-4-e4b"
        );

        // Simulate existing user who already downloaded Qwen2.5-Coder 1.5B
        let legacy = find_builtin_model("qwen2.5-coder-1.5b").expect("legacy model");
        assert!(legacy.retired);
        fs::write(model_file_path(temp.path(), legacy), b"gguf-bytes").expect("write legacy");

        // Both explicit saved ID and implicit None keep the installed retired model working
        assert_eq!(
            resolve_initial_builtin_model(Some("qwen2.5-coder-1.5b"), temp.path()).id,
            "qwen2.5-coder-1.5b"
        );
        assert_eq!(
            resolve_initial_builtin_model(None, temp.path()).id,
            "qwen2.5-coder-1.5b"
        );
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
                drain_http_request(&mut stream);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload_srv.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&payload_srv);
                let _ = stream.flush();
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
            drain_http_request(&mut stream);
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
        let model = &COACH_BUILTIN_MODELS[0];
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

    #[test]
    fn ram_detection_parser_and_ram_aware_default_selection() {
        // Debian 12 8 GB ThinkPad /proc/meminfo sample (~7.59 GiB usable after iGPU reservation)
        let debian_8gb = "\
MemTotal:        7956420 kB
MemFree:          812340 kB
MemAvailable:    4123456 kB
";
        let bytes_8 = parse_proc_meminfo_total_bytes(debian_8gb).expect("parse 8 GB meminfo");
        assert_eq!(bytes_8, 7_956_420 * 1024);
        assert_eq!(ram_bytes_to_gb(bytes_8), Some(8));

        // 12 GB machine with small reserved carve-out (~11.6 GiB) rounds to 12 GB
        let linux_12gb = "MemTotal:       12163481 kB\n";
        let bytes_12 = parse_proc_meminfo_total_bytes(linux_12gb).expect("parse 12 GB meminfo");
        assert_eq!(ram_bytes_to_gb(bytes_12), Some(12));

        assert_eq!(parse_proc_meminfo_total_bytes(""), None);
        assert_eq!(parse_proc_meminfo_total_bytes("MemTotal: 0 kB\n"), None);
        assert_eq!(ram_bytes_to_gb(0), None);

        // Live host detection should return a positive RAM figure on Linux/macOS/Windows.
        if cfg!(any(target_os = "linux", target_os = "macos", windows)) {
            assert!(
                detect_system_ram_gb().is_some_and(|gb| gb >= 1),
                "expected positive host RAM detection"
            );
        }

        // Injected RAM model selection:
        // - unknown or >= 12 GB -> Gemma 4 E4B
        assert_eq!(default_builtin_model_for_ram(None).id, "gemma-4-e4b");
        assert_eq!(default_builtin_model_for_ram(Some(64)).id, "gemma-4-e4b");
        assert_eq!(default_builtin_model_for_ram(Some(16)).id, "gemma-4-e4b");
        assert_eq!(default_builtin_model_for_ram(Some(12)).id, "gemma-4-e4b");
        // - <= 10 GB -> lighter 8 GB model (Gemma 4 E2B for 8..=10 GB, Ministral 3 3B for <8 GB)
        assert_eq!(default_builtin_model_for_ram(Some(10)).id, "gemma-4-e2b");
        assert_eq!(default_builtin_model_for_ram(Some(8)).id, "gemma-4-e2b");
        assert_eq!(default_builtin_model_for_ram(Some(6)).id, "ministral-3-3b");
        assert_eq!(default_builtin_model_for_ram(Some(4)).id, "ministral-3-3b");

        // Fresh startup resolution respects RAM while preserving explicit user choice.
        let temp = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            resolve_initial_builtin_model_for_ram(None, temp.path(), Some(8)).id,
            "gemma-4-e2b"
        );
        assert_eq!(
            resolve_initial_builtin_model_for_ram(None, temp.path(), Some(16)).id,
            "gemma-4-e4b"
        );
        assert_eq!(
            resolve_initial_builtin_model_for_ram(Some("gemma-4-e4b"), temp.path(), Some(8)).id,
            "gemma-4-e4b"
        );

        // RAM warning triggers only when selected model exceeds detected system RAM.
        let e4b = find_builtin_model("gemma-4-e4b").expect("e4b");
        let e2b = find_builtin_model("gemma-4-e2b").expect("e2b");
        let warn_8 = model_ram_warning(e4b, Some(8)).expect("expected warning for E4B on 8 GB");
        assert!(warn_8.contains("12 GB") && warn_8.contains("8 GB"), "got: {warn_8}");
        assert_eq!(model_ram_warning(e2b, Some(8)), None);
        assert_eq!(model_ram_warning(e4b, Some(12)), None);
        assert_eq!(model_ram_warning(e4b, None), None);
    }
}
