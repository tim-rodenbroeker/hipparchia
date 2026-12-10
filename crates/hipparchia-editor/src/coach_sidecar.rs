//! Bundled `llama-server` discovery and background sidecar process manager.
//!
//! Starts `llama-server` strictly on a free `127.0.0.1` loopback port when the
//! built-in Coach engine is active, waits for `/health`, falls back to CPU if
//! GPU initialization fails, and ensures no orphan process is left behind on
//! Coach close, model switch, editor exit, or panic.

use crate::toolchain::{bundled_resource_dirs, bundled_resource_dirs_from_exe, new_hidden_command};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

/// Optional environment variable pointing to a `llama-server` binary (or a
/// directory containing `llama-server[.exe]`) for local development and tests.
pub const LLAMA_SERVER_ENV: &str = "HIPPARCHIA_LLAMA_SERVER";

/// Default context window passed to `llama-server` (`-c`).
/// Paired with `-np 1 --reasoning off`, 8192 tokens uses roughly the same KV-cache
/// memory as the old `-c 4096` default (which allocated 4 slots) while fitting the
/// full API card, reference docs, sketch, history, and reply without truncation.
pub const DEFAULT_CONTEXT_SIZE: u32 = 8192;

/// Default maximum wait for `/health` to return HTTP 200 while loading a model.
pub const DEFAULT_HEALTH_TIMEOUT: Duration = Duration::from_secs(45);

const MAX_STDERR_LINES: usize = 40;

fn llama_server_exe_name() -> &'static str {
    if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

/// Discovers the bundled `llama-server` binary relative to the running editor executable
/// (or via `HIPPARCHIA_LLAMA_SERVER` if set).
pub fn discover_llama_server() -> Option<PathBuf> {
    if let Some(env_val) = std::env::var_os(LLAMA_SERVER_ENV) {
        let p = PathBuf::from(env_val);
        if p.is_file() {
            return Some(p);
        }
        let in_dir = p.join(llama_server_exe_name());
        if in_dir.is_file() {
            return Some(in_dir);
        }
    }

    let roots = bundled_resource_dirs();
    find_llama_server_in_roots(&roots)
}

/// Discovers a bundled `llama-server` relative to an explicit executable path
/// (without reading environment variables).
pub fn discover_llama_server_from_exe(exe: &Path) -> Option<PathBuf> {
    let roots = bundled_resource_dirs_from_exe(exe);
    find_llama_server_in_roots(&roots)
}

fn find_llama_server_in_roots(roots: &[PathBuf]) -> Option<PathBuf> {
    let bin_name = llama_server_exe_name();
    for root in roots {
        let nested = root.join("llama").join(bin_name);
        if nested.is_file() {
            return Some(nested);
        }
        let direct = root.join(bin_name);
        if direct.is_file() {
            return Some(direct);
        }
    }
    None
}

/// Returns whether this platform should try GPU offload first before falling back to CPU.
pub const fn platform_prefers_gpu() -> bool {
    // macOS arm64 bundles Metal; Windows & Linux bundle Vulkan (which also carries CPU backends).
    // macOS x86_64 bundles CPU/Accelerate only (no Metal dylib).
    cfg!(all(target_os = "macos", target_arch = "aarch64"))
        || cfg!(target_os = "windows")
        || cfg!(target_os = "linux")
}

/// Parses the output of `llama-server --list-devices` (b13146 format, e.g.
/// `  CUDA0: NVIDIA GeForce RTX 5090 (32579 MiB, 30991 MiB free)` or
/// `  MTL0: Apple M4 Pro (16384 MiB, 16384 MiB free)`) and returns the largest
/// non-CPU GPU device's total memory in MiB. Returns `None` if parsing fails
/// or no GPU device is listed.
pub fn parse_llama_list_devices_max_vram_mib(output: &str) -> Option<u64> {
    let mut max_mib: Option<u64> = None;
    for line in output.lines() {
        let trimmed = line.trim();
        let Some((dev_tag, rest)) = trimmed.split_once(':') else {
            continue;
        };
        let tag = dev_tag.trim();
        if tag.is_empty()
            || tag.chars().any(char::is_whitespace)
            || tag.to_ascii_uppercase().starts_with("CPU")
        {
            continue;
        }
        let Some(open_paren) = rest.rfind('(') else {
            continue;
        };
        let Some(close_rel) = rest[open_paren + 1..].find(')') else {
            continue;
        };
        let inside = &rest[open_paren + 1..open_paren + 1 + close_rel];
        let total_part = inside.split(',').next().unwrap_or("").trim();
        let mut parts = total_part.split_whitespace();
        let Some(num_str) = parts.next() else {
            continue;
        };
        let Some(unit) = parts.next() else {
            continue;
        };
        let mib = match unit.to_ascii_lowercase().as_str() {
            "mib" | "mb" => num_str.parse::<u64>().ok(),
            "gib" | "gb" => num_str
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0)
                .map(|v| (v * 1024.0).round() as u64),
            _ => None,
        };
        if let Some(val) = mib.filter(|&v| v > 0) {
            max_mib = Some(max_mib.map_or(val, |prev| prev.max(val)));
        }
    }
    max_mib
}

/// Runs the bundled `llama-server --list-devices` and returns the largest GPU
/// device's total memory in MiB (or `None` if execution/parsing fails or times out).
pub fn detect_llama_max_gpu_vram_mib(llama_binary: &Path) -> Option<u64> {
    let mut cmd = new_hidden_command(llama_binary);
    cmd.arg("--list-devices")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let output = child.wait_with_output().ok()?;
    let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.stderr.is_empty() {
        combined.push('\n');
        combined.push_str(&String::from_utf8_lossy(&output.stderr));
    }
    parse_llama_list_devices_max_vram_mib(&combined)
}

/// Configuration for starting a managed `llama-server` sidecar.
#[derive(Debug, Clone)]
pub struct SidecarStartConfig {
    pub binary_path: PathBuf,
    pub model_path: PathBuf,
    pub model_alias: String,
    pub context_size: u32,
    pub try_gpu_first: bool,
    /// Optional explicit `-ngl` GPU layer count when GPU offload is active
    /// (`None` uses 99; lower values reduce GPU/Metal contention with animating sketches).
    pub gpu_layers: Option<u32>,
    pub health_timeout: Duration,
}

impl SidecarStartConfig {
    pub fn new(binary_path: PathBuf, model_path: PathBuf, model_alias: String) -> Self {
        Self {
            binary_path,
            model_path,
            model_alias,
            context_size: DEFAULT_CONTEXT_SIZE,
            try_gpu_first: platform_prefers_gpu(),
            gpu_layers: None,
            health_timeout: DEFAULT_HEALTH_TIMEOUT,
        }
    }
}

/// Outcome of successfully starting the built-in `llama-server`.
#[derive(Debug)]
pub struct SidecarStartOutcome {
    pub sidecar: LlamaSidecar,
    pub used_gpu: bool,
    pub gpu_fallback_note: Option<String>,
}

/// Active child `llama-server` process bound to `127.0.0.1:<port>`.
///
/// Automatically stops the child process on [`Drop`].
#[derive(Debug)]
pub struct LlamaSidecar {
    child: Option<Child>,
    pid: u32,
    port: u16,
    context_size: u32,
    model_alias: String,
    used_gpu: bool,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    #[cfg(windows)]
    job_handle: Option<WindowsJobObject>,
}

impl LlamaSidecar {
    /// OpenAI-compatible base URL for this running sidecar (`http://127.0.0.1:<port>/v1`).
    pub fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn context_size(&self) -> u32 {
        self.context_size
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn model_alias(&self) -> &str {
        &self.model_alias
    }

    pub fn used_gpu(&self) -> bool {
        self.used_gpu
    }

    /// Returns whether the child process is still running.
    pub fn is_running(&mut self) -> bool {
        match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        }
    }

    /// Returns the most recent stderr lines captured from `llama-server`.
    pub fn recent_stderr(&self) -> String {
        let guard = self
            .stderr_tail
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.iter().cloned().collect::<Vec<_>>().join("\n")
    }

    /// Terminates the sidecar process cleanly and waits for exit so no orphan remains.
    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            terminate_child(&mut child);
        }
        unregister_active_pid(self.pid);
        #[cfg(windows)]
        {
            self.job_handle = None;
        }
    }
}

impl Drop for LlamaSidecar {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Starts `llama-server` with GPU offload when preferred, automatically falling back
/// to CPU (`-ngl 0 --device none`) if GPU startup fails.
pub fn start_sidecar(
    config: &SidecarStartConfig,
    cancel_flag: &AtomicBool,
) -> Result<SidecarStartOutcome, String> {
    install_panic_cleanup_hook();

    if !config.binary_path.is_file() {
        return Err(format!(
            "Bundled llama-server not found at {}",
            config.binary_path.display()
        ));
    }
    if !config.model_path.is_file() {
        return Err(format!(
            "Model file not found at {}",
            config.model_path.display()
        ));
    }

    if config.try_gpu_first {
        match spawn_and_wait_health(config, true, cancel_flag) {
            Ok(sidecar) => {
                return Ok(SidecarStartOutcome {
                    sidecar,
                    used_gpu: true,
                    gpu_fallback_note: None,
                });
            }
            Err(gpu_err) => {
                if cancel_flag.load(Ordering::Relaxed) {
                    return Err("Startup cancelled.".to_string());
                }
                match spawn_and_wait_health(config, false, cancel_flag) {
                    Ok(sidecar) => {
                        return Ok(SidecarStartOutcome {
                            sidecar,
                            used_gpu: false,
                            gpu_fallback_note: Some(format!(
                                "GPU startup failed; running on CPU instead ({gpu_err})"
                            )),
                        });
                    }
                    Err(cpu_err) => {
                        return Err(format!(
                            "Built-in engine could not start.\nGPU attempt: {gpu_err}\nCPU fallback: {cpu_err}"
                        ));
                    }
                }
            }
        }
    }

    let sidecar = spawn_and_wait_health(config, false, cancel_flag)?;
    Ok(SidecarStartOutcome {
        sidecar,
        used_gpu: false,
        gpu_fallback_note: None,
    })
}

pub(crate) fn build_sidecar_args(
    config: &SidecarStartConfig,
    port: u16,
    use_gpu: bool,
) -> Vec<std::ffi::OsString> {
    use std::ffi::OsString;
    let mut args: Vec<OsString> = vec![
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string().into(),
        "-m".into(),
        config.model_path.as_os_str().to_os_string(),
        "-a".into(),
        config.model_alias.clone().into(),
        "-c".into(),
        config.context_size.to_string().into(),
        "-np".into(),
        "1".into(),
        "--reasoning".into(),
        "off".into(),
        "--no-webui".into(),
    ];

    let ngl = config.gpu_layers.unwrap_or(99);
    if use_gpu && ngl > 0 {
        args.push("-ngl".into());
        args.push(ngl.to_string().into());
    } else {
        args.push("-ngl".into());
        args.push("0".into());
        args.push("--device".into());
        args.push("none".into());
    }

    args
}

fn spawn_and_wait_health(
    config: &SidecarStartConfig,
    use_gpu: bool,
    cancel_flag: &AtomicBool,
) -> Result<LlamaSidecar, String> {
    if cancel_flag.load(Ordering::Relaxed) {
        return Err("Startup cancelled.".to_string());
    }

    let port = pick_free_loopback_port()?;
    let mut cmd = new_hidden_command(&config.binary_path);
    if let Some(bin_dir) = config.binary_path.parent() {
        cmd.current_dir(bin_dir);
    }

    cmd.args(build_sidecar_args(config, port, use_gpu));

    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // Ask the Linux kernel to send SIGTERM to llama-server if the editor exits abnormally.
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
    }

    let mut child = cmd.spawn().map_err(|e| {
        format!(
            "Failed to launch {}: {e}",
            config.binary_path.display()
        )
    })?;

    let pid = child.id();
    register_active_pid(pid);

    #[cfg(windows)]
    let job_handle = match WindowsJobObject::assign_child(&child) {
        Ok(job) => Some(job),
        Err(_) => None,
    };

    let stderr_tail = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_STDERR_LINES)));
    if let Some(stderr) = child.stderr.take() {
        let tail_clone = Arc::clone(&stderr_tail);
        let _ = thread::Builder::new()
            .name("hipparchia-llama-stderr".into())
            .spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let mut guard = tail_clone.lock().unwrap_or_else(|e| e.into_inner());
                    if guard.len() >= MAX_STDERR_LINES {
                        guard.pop_front();
                    }
                    guard.push_back(trimmed.to_string());
                }
            });
    }

    let mut sidecar = LlamaSidecar {
        child: Some(child),
        pid,
        port,
        context_size: config.context_size,
        model_alias: config.model_alias.clone(),
        used_gpu: use_gpu,
        stderr_tail,
        #[cfg(windows)]
        job_handle,
    };

    if let Err(err) = wait_for_health(&mut sidecar, config.health_timeout, cancel_flag) {
        sidecar.stop();
        return Err(err);
    }

    Ok(sidecar)
}

fn pick_free_loopback_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Failed to allocate loopback port: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed to read allocated loopback port: {e}"))?
        .port();
    drop(listener);
    Ok(port)
}

fn wait_for_health(
    sidecar: &mut LlamaSidecar,
    timeout: Duration,
    cancel_flag: &AtomicBool,
) -> Result<(), String> {
    let health_url = format!("http://127.0.0.1:{}/health", sidecar.port);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_millis(500)))
        .timeout_global(Some(Duration::from_secs(1)))
        .http_status_as_error(false)
        .build()
        .into();

    let deadline = Instant::now() + timeout;
    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err("Startup cancelled.".to_string());
        }

        if let Some(child) = sidecar.child.as_mut() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    // Brief pause so the stderr reader thread can flush the final lines.
                    thread::sleep(Duration::from_millis(40));
                    let tail = format_stderr_snippet(&sidecar.recent_stderr());
                    return Err(format!("llama-server exited early ({status}){tail}"));
                }
                Ok(None) => {}
                Err(e) => {
                    return Err(format!("Failed polling llama-server status: {e}"));
                }
            }
        }

        if let Ok(resp) = agent.get(&health_url).call() {
            if resp.status().as_u16() == 200 {
                return Ok(());
            }
        }

        if Instant::now() >= deadline {
            let tail = format_stderr_snippet(&sidecar.recent_stderr());
            return Err(format!(
                "Timed out waiting for llama-server /health after {}s{tail}",
                timeout.as_secs()
            ));
        }

        thread::sleep(Duration::from_millis(100));
    }
}

fn format_stderr_snippet(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .rev()
        .take(5)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if lines.is_empty() {
        String::new()
    } else {
        format!(": {}", lines.join(" | "))
    }
}

fn terminate_child(child: &mut Child) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }

    #[cfg(unix)]
    {
        let pid = child.id() as libc::pid_t;
        if pid > 0 {
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
        }
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            match child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => thread::sleep(Duration::from_millis(25)),
                Err(_) => break,
            }
        }
    }

    let _ = child.kill();
    let _ = child.wait();
}

// ---------------------------------------------------------------------------
// Global active-PID registry + panic hook for abnormal exit cleanup
// ---------------------------------------------------------------------------

fn active_pids() -> &'static Mutex<Vec<u32>> {
    static PIDS: OnceLock<Mutex<Vec<u32>>> = OnceLock::new();
    PIDS.get_or_init(|| Mutex::new(Vec::new()))
}

fn register_active_pid(pid: u32) {
    let mut guard = active_pids().lock().unwrap_or_else(|e| e.into_inner());
    if !guard.contains(&pid) {
        guard.push(pid);
    }
}

fn unregister_active_pid(pid: u32) {
    let mut guard = active_pids().lock().unwrap_or_else(|e| e.into_inner());
    guard.retain(|&p| p != pid);
}

/// Best-effort termination of all registered sidecar processes (called from the panic hook).
pub fn kill_all_active_sidecars() {
    let pids: Vec<u32> = {
        let mut guard = active_pids().lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    };
    for pid in pids {
        kill_pid_best_effort(pid);
    }
}

#[cfg(unix)]
fn kill_pid_best_effort(pid: u32) {
    let pid = pid as libc::pid_t;
    if pid > 0 {
        unsafe {
            libc::kill(pid, libc::SIGTERM);
        }
        thread::sleep(Duration::from_millis(100));
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
}

#[cfg(windows)]
fn kill_pid_best_effort(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, TerminateProcess, PROCESS_TERMINATE,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !handle.is_null() {
            let _ = TerminateProcess(handle, 1);
            let _ = CloseHandle(handle);
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn kill_pid_best_effort(_pid: u32) {}

fn install_panic_cleanup_hook() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            kill_all_active_sidecars();
            prev(info);
        }));
    });
}

// ---------------------------------------------------------------------------
// Windows Job Object (JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)
// ---------------------------------------------------------------------------

#[cfg(windows)]
#[derive(Debug)]
struct WindowsJobObject {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for WindowsJobObject {}

#[cfg(windows)]
impl WindowsJobObject {
    fn assign_child(child: &Child) -> Result<Self, String> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err("CreateJobObjectW failed".to_string());
            }

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&mut info as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                CloseHandle(job);
                return Err("SetInformationJobObject failed".to_string());
            }

            let assigned = AssignProcessToJobObject(job, child.as_raw_handle());
            if assigned == 0 {
                CloseHandle(job);
                return Err("AssignProcessToJobObject failed".to_string());
            }

            Ok(Self { handle: job })
        }
    }
}

#[cfg(windows)]
impl Drop for WindowsJobObject {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coach::{
        assemble_prompt, fetch_local_models, stream_local_chat, CoachMode, CoachPromptContext,
    };
    use std::fs;
    use std::process::Command;

    const FAKE_LLAMA_SERVER_SRC: &str = r##"
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut port: u16 = 0;
    let mut ngl: i32 = 0;
    let mut alias = String::from("fake-model");
    let mut model_path = String::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--port" => {
                i += 1;
                port = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(0);
            }
            "-ngl" => {
                i += 1;
                ngl = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(0);
            }
            "-a" => {
                i += 1;
                if let Some(a) = args.get(i) {
                    alias = a.clone();
                }
            }
            "-m" => {
                i += 1;
                if let Some(m) = args.get(i) {
                    model_path = m.clone();
                }
            }
            _ => {}
        }
        i += 1;
    }

    // Special model file markers let tests simulate GPU failure or fatal crash.
    let marker = std::fs::read_to_string(&model_path).unwrap_or_default();
    if marker.contains("FAIL_ALWAYS") {
        eprintln!("simulated fatal engine error");
        std::process::exit(2);
    }
    if marker.contains("FAIL_GPU") && ngl > 0 {
        eprintln!("simulated vulkan/metal init error");
        std::process::exit(3);
    }

    let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind fake server");
    let health_hits = AtomicUsize::new(0);
    for stream in listener.incoming().flatten() {
        let mut s = stream;
        let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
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
            match s.read(&mut buf) {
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
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let req = String::from_utf8_lossy(&data);
        if req.starts_with("GET /health") {
            let hit = health_hits.fetch_add(1, Ordering::Relaxed);
            if hit == 0 {
                let body = r#"{"status":"loading model"}"#;
                let resp = format!(
                    "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes());
            } else {
                let body = r#"{"status":"ok"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes());
            }
        } else if req.starts_with("GET /v1/models") {
            let body = format!(r#"{{"object":"list","data":[{{"id":"{}"}}]}}"#, alias);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        } else if req.starts_with("POST /v1/chat/completions") {
            let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Hello from fake sidecar!\"}}]}\n\ndata: [DONE]\n\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            let _ = s.write_all(resp.as_bytes());
        }
        let _ = s.flush();
    }
}
"##;

    fn build_fake_server_binary() -> PathBuf {
        static BIN: OnceLock<PathBuf> = OnceLock::new();
        BIN.get_or_init(|| {
            let dir = std::env::temp_dir().join(format!(
                "hipparchia-fake-llama-{}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).expect("create fake server dir");
            let src = dir.join("fake_llama_server.rs");
            let exe = dir.join(llama_server_exe_name());
            fs::write(&src, FAKE_LLAMA_SERVER_SRC).expect("write fake server src");
            let status = Command::new("rustc")
                .arg("-O")
                .arg(&src)
                .arg("-o")
                .arg(&exe)
                .status()
                .expect("run rustc for fake server");
            assert!(status.success(), "fake llama-server failed to compile");
            exe
        })
        .clone()
    }

    #[cfg(unix)]
    fn pid_is_alive(pid: u32) -> bool {
        let rc = unsafe { libc::kill(pid as libc::pid_t, 0) };
        if rc == 0 {
            return true;
        }
        let err = std::io::Error::last_os_error();
        err.raw_os_error() == Some(libc::EPERM)
    }

    #[cfg(windows)]
    fn pid_is_alive(pid: u32) -> bool {
        use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut code: u32 = 0;
            let ok = GetExitCodeProcess(handle, &mut code);
            CloseHandle(handle);
            ok != 0 && code == STILL_ACTIVE as u32
        }
    }

    #[test]
    fn discover_llama_server_handles_macos_windows_and_linux_layouts() {
        let bin_name = llama_server_exe_name();

        // macOS .app bundle: Contents/Resources/llama/llama-server
        let temp_mac = tempfile::tempdir().expect("tempdir");
        let mac_exe = temp_mac
            .path()
            .join("Hipparchia Editor.app/Contents/MacOS/hipparchia-editor");
        let mac_llama = temp_mac
            .path()
            .join("Hipparchia Editor.app/Contents/Resources/llama")
            .join(bin_name);
        fs::create_dir_all(mac_exe.parent().unwrap()).unwrap();
        fs::create_dir_all(mac_llama.parent().unwrap()).unwrap();
        fs::write(&mac_llama, b"fake").unwrap();
        assert_eq!(discover_llama_server_from_exe(&mac_exe), Some(mac_llama));

        // macOS Contents/MacOS/llama-server direct placement takes priority over Resources
        let mac_direct = mac_exe.parent().unwrap().join(bin_name);
        fs::write(&mac_direct, b"fake-direct").unwrap();
        assert_eq!(discover_llama_server_from_exe(&mac_exe), Some(mac_direct));

        // Portable Windows/Linux layout: <exe_dir>/llama/llama-server[.exe]
        let temp_port = tempfile::tempdir().expect("tempdir");
        let port_exe = temp_port.path().join("hipparchia-editor");
        let port_llama = temp_port.path().join("llama").join(bin_name);
        fs::create_dir_all(port_llama.parent().unwrap()).unwrap();
        fs::write(&port_llama, b"fake").unwrap();
        assert_eq!(discover_llama_server_from_exe(&port_exe), Some(port_llama));

        // Dev build without bundled llama-server returns None
        let temp_dev = tempfile::tempdir().expect("tempdir");
        let dev_exe = temp_dev.path().join("target/debug/hipparchia-editor");
        assert_eq!(discover_llama_server_from_exe(&dev_exe), None);
    }

    #[test]
    fn sidecar_lifecycle_start_health_chat_stop_and_no_orphan() {
        let fake_bin = build_fake_server_binary();
        let temp = tempfile::tempdir().expect("tempdir");
        let fake_model = temp.path().join("ok.gguf");
        fs::write(&fake_model, "OK").unwrap();

        let cfg = SidecarStartConfig {
            binary_path: fake_bin,
            model_path: fake_model,
            model_alias: "qwen2.5-coder-0.5b".to_string(),
            context_size: 4096,
            try_gpu_first: false,
            gpu_layers: None,
            health_timeout: Duration::from_secs(10),
        };
        let cancel = AtomicBool::new(false);
        let mut outcome = start_sidecar(&cfg, &cancel).expect("start fake sidecar");
        let pid = outcome.sidecar.pid();
        assert!(outcome.sidecar.is_running());
        assert!(pid_is_alive(pid));

        // Verify Coach HTTP client talks cleanly to the sidecar's OpenAI API.
        let endpoint = outcome.sidecar.endpoint();
        let models = fetch_local_models(&endpoint).expect("list models");
        assert_eq!(models, vec!["qwen2.5-coder-0.5b"]);

        let prompt = assemble_prompt(&CoachPromptContext {
            mode: CoachMode::Hint,
            question: "help".to_string(),
            sketch_source: "fn draw() {}".to_string(),
            diagnostics: Vec::new(),
            focused_diagnostic: None,
            history: Vec::new(),
        });
        let reply = stream_local_chat(&endpoint, "qwen2.5-coder-0.5b", &prompt, &cancel, |_| {})
            .expect("stream chat");
        assert_eq!(reply, "Hello from fake sidecar!");

        // Stop and verify no orphan process remains alive.
        outcome.sidecar.stop();
        assert!(!outcome.sidecar.is_running());
        thread::sleep(Duration::from_millis(50));
        assert!(!pid_is_alive(pid), "sidecar PID {pid} must not remain alive after stop");
    }

    #[test]
    fn sidecar_drop_stops_child_without_leaving_orphan() {
        let fake_bin = build_fake_server_binary();
        let temp = tempfile::tempdir().expect("tempdir");
        let fake_model = temp.path().join("ok.gguf");
        fs::write(&fake_model, "OK").unwrap();

        let cfg = SidecarStartConfig {
            binary_path: fake_bin,
            model_path: fake_model,
            model_alias: "drop-test".to_string(),
            context_size: 2048,
            try_gpu_first: false,
            gpu_layers: None,
            health_timeout: Duration::from_secs(10),
        };
        let cancel = AtomicBool::new(false);
        let pid = {
            let outcome = start_sidecar(&cfg, &cancel).expect("start");
            let pid = outcome.sidecar.pid();
            assert!(pid_is_alive(pid));
            pid
        };
        thread::sleep(Duration::from_millis(50));
        assert!(!pid_is_alive(pid), "sidecar PID {pid} must be terminated on Drop");
    }

    #[test]
    fn sidecar_falls_back_to_cpu_when_gpu_start_fails() {
        let fake_bin = build_fake_server_binary();
        let temp = tempfile::tempdir().expect("tempdir");
        let fake_model = temp.path().join("fail_gpu.gguf");
        fs::write(&fake_model, "FAIL_GPU").unwrap();

        let cfg = SidecarStartConfig {
            binary_path: fake_bin,
            model_path: fake_model,
            model_alias: "fallback-test".to_string(),
            context_size: 4096,
            try_gpu_first: true,
            gpu_layers: None,
            health_timeout: Duration::from_secs(10),
        };
        let cancel = AtomicBool::new(false);
        let mut outcome = start_sidecar(&cfg, &cancel).expect("fallback to cpu");
        assert!(!outcome.used_gpu);
        assert!(outcome
            .gpu_fallback_note
            .as_deref()
            .is_some_and(|s| s.contains("CPU")));
        outcome.sidecar.stop();
    }

    #[test]
    fn sidecar_defaults_to_8192_context_single_slot_and_reasoning_off() {
        assert_eq!(DEFAULT_CONTEXT_SIZE, 8192);
        let cfg = SidecarStartConfig::new(
            PathBuf::from("/app/llama-server"),
            PathBuf::from("/models/gemma-4-e2b.gguf"),
            "gemma-4-e2b".to_string(),
        );
        assert_eq!(cfg.context_size, 8192);

        let gpu_args: Vec<String> = build_sidecar_args(&cfg, 18080, true)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(gpu_args.windows(2).any(|w| w == ["-c", "8192"]), "args: {gpu_args:?}");
        assert!(gpu_args.windows(2).any(|w| w == ["-np", "1"]), "args: {gpu_args:?}");
        assert!(gpu_args.windows(2).any(|w| w == ["--reasoning", "off"]), "args: {gpu_args:?}");
        assert!(gpu_args.iter().any(|a| a == "--no-webui"), "args: {gpu_args:?}");
        assert!(gpu_args.windows(2).any(|w| w == ["-ngl", "99"]), "args: {gpu_args:?}");

        let cpu_args: Vec<String> = build_sidecar_args(&cfg, 18080, false)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(cpu_args.windows(2).any(|w| w == ["-np", "1"]), "args: {cpu_args:?}");
        assert!(cpu_args.windows(2).any(|w| w == ["--reasoning", "off"]), "args: {cpu_args:?}");
        assert!(cpu_args.windows(2).any(|w| w == ["-ngl", "0"]), "args: {cpu_args:?}");
        assert!(cpu_args.windows(2).any(|w| w == ["--device", "none"]), "args: {cpu_args:?}");
    }

    #[test]
    fn sidecar_surfaces_clear_error_when_binary_crashes() {
        let fake_bin = build_fake_server_binary();
        let temp = tempfile::tempdir().expect("tempdir");
        let fake_model = temp.path().join("crash.gguf");
        fs::write(&fake_model, "FAIL_ALWAYS").unwrap();

        let cfg = SidecarStartConfig {
            binary_path: fake_bin,
            model_path: fake_model,
            model_alias: "crash-test".to_string(),
            context_size: 4096,
            try_gpu_first: true,
            gpu_layers: None,
            health_timeout: Duration::from_secs(5),
        };
        let cancel = AtomicBool::new(false);
        let err = start_sidecar(&cfg, &cancel).expect_err("expected failure");
        assert!(err.contains("simulated fatal engine error"), "got: {err}");
    }

    #[test]
    #[ignore = "downloads 469 MB GGUF model and drives real bundled llama-server headlessly"]
    fn live_builtin_coach_end_to_end_hint_explain_code() {
        use crate::coach::{
            compile_candidate_sketch, verify_code_fix_with, CodeVerifyResult,
        };
        use crate::coach_models::{
            download_model_with_progress, find_builtin_model, remove_downloaded_model,
        };
        use crate::compiler::CompilerConfig;
        use crate::diagnostics::{CompilerDiagnostic, DiagnosticSeverity};
        use crate::toolchain::{ToolchainResolver, ToolchainStatus};

        let server_bin = discover_llama_server()
            .expect("bundled llama-server must be discoverable relative to executable or HIPPARCHIA_LLAMA_SERVER");
        eprintln!("[live-check] discovered llama-server at {}", server_bin.display());

        let model_id = std::env::var("HIPPARCHIA_LIVE_MODEL")
            .unwrap_or_else(|_| "qwen2.5-coder-0.5b".to_string());
        let model = find_builtin_model(&model_id)
            .unwrap_or_else(|| panic!("model '{model_id}' not found in catalogue"));
        eprintln!("[live-check] testing model {} ({})", model.id, model.filename);
        let temp = tempfile::tempdir().expect("tempdir");
        let models_dir = temp.path().join("models");
        let cancel = AtomicBool::new(false);

        let mut last_pct = 0u64;
        let model_path = download_model_with_progress(&models_dir, model, &cancel, |p| {
            if let Some(pct) = (p.downloaded_bytes.saturating_mul(100)).checked_div(p.total_bytes) {
                if pct >= last_pct + 20 || pct == 100 {
                    eprintln!(
                        "[live-check] download {pct}% ({} / {} bytes)",
                        p.downloaded_bytes, p.total_bytes
                    );
                    last_pct = pct;
                }
            }
        })
        .expect("verified download of 0.5B GGUF");
        assert!(model_path.is_file());

        let cfg = SidecarStartConfig::new(server_bin, model_path.clone(), model.id.to_string());
        let mut outcome = start_sidecar(&cfg, &cancel).expect("start real llama-server");
        let pid = outcome.sidecar.pid();
        let endpoint = outcome.sidecar.endpoint();
        eprintln!(
            "[live-check] sidecar ready at {endpoint} (pid={pid}, used_gpu={})",
            outcome.used_gpu
        );

        let models = fetch_local_models(&endpoint).expect("GET /v1/models");
        eprintln!("[live-check] /v1/models => {models:?}");
        assert!(!models.is_empty());

        let broken_sketch = "use hipparchia::prelude::*;\n\nfn draw() {\n    background(0);\n    fill(127);\n    rect(10, 20, 30, 40);\n}\n\nsketch!(fn draw);\n";
        let diag = CompilerDiagnostic {
            severity: DiagnosticSeverity::Error,
            code: Some("E0308".to_string()),
            message: "mismatched types".to_string(),
            label: Some("expected `f32`, found integer".to_string()),
            notes: vec!["help: use a float literal: `10.0`".to_string()],
            line_start: 6,
            line_end: 6,
            column_start: 10,
            column_end: 12,
            rendered: String::new(),
        };

        let toolchain = match ToolchainResolver::default().resolve() {
            ToolchainStatus::Ready(tc) => tc,
            other => panic!("expected wasm32 toolchain, got: {other:?}"),
        };
        let compiler_cfg = CompilerConfig {
            cache_root: temp.path().join("cache"),
            ..CompilerConfig::default()
        };

        for mode in CoachMode::ALL {
            let prompt = assemble_prompt(&CoachPromptContext {
                mode,
                question: String::new(),
                sketch_source: broken_sketch.to_string(),
                diagnostics: vec![diag.clone()],
                focused_diagnostic: Some(diag.clone()),
                history: Vec::new(),
            });
            let reply = stream_local_chat(&endpoint, model.id, &prompt, &cancel, |_| {})
                .unwrap_or_else(|e| panic!("{mode:?} chat failed: {e}"));
            assert!(
                !reply.trim().is_empty(),
                "{mode:?} returned an empty response"
            );
            eprintln!("\n=== {mode:?} ({} chars) ===\n{}\n", reply.len(), reply.trim());

            if mode == CoachMode::Code {
                let verify = verify_code_fix_with(&reply, |candidate| {
                    compile_candidate_sketch(&toolchain, &compiler_cfg, candidate)
                });
                eprintln!("[live-check] CODE compile gate result: {verify:?}");
                assert!(matches!(
                    verify,
                    CodeVerifyResult::Verified { .. } | CodeVerifyResult::NoBuildingFix { .. }
                ));
            }
        }

        outcome.sidecar.stop();
        thread::sleep(Duration::from_millis(100));
        assert!(
            !pid_is_alive(pid),
            "real llama-server PID {pid} must exit cleanly on stop"
        );

        remove_downloaded_model(&models_dir, model).expect("delete downloaded model");
        assert!(!model_path.exists(), "downloaded model file must be deleted");
        eprintln!(
            "[live-check] stopped llama-server (no orphan) and deleted {} model",
            model.id
        );
    }

    #[test]
    fn gpu_vram_detection_parses_recorded_llama_list_devices_and_gates_qwen4() {
        use crate::coach_models::visible_builtin_models_for_gpu;

        // 1. RTX 5090 32 GB (actual b13146 output) -> shown
        let rtx5090 = "Available devices:\n  CUDA0: NVIDIA GeForce RTX 5090 (32579 MiB, 30991 MiB free)\n";
        let vram_5090 = parse_llama_list_devices_max_vram_mib(rtx5090);
        assert_eq!(vram_5090, Some(32_579));
        assert!(visible_builtin_models_for_gpu(false, vram_5090)
            .iter()
            .any(|m| m.id == "qwen4-35b-a3b"));

        // 2. 24 GB GPU -> hidden
        let gpu24 = "Available devices:\n  CUDA0: NVIDIA GeForce RTX 4090 (24564 MiB, 23800 MiB free)\n";
        let vram_24 = parse_llama_list_devices_max_vram_mib(gpu24);
        assert_eq!(vram_24, Some(24_564));
        assert!(!visible_builtin_models_for_gpu(false, vram_24)
            .iter()
            .any(|m| m.id == "qwen4-35b-a3b"));

        // 3. M4 Pro 24 GB Mac (Metal recommended working-set size ~16 GiB) -> hidden
        let m4_pro_24 = "Available devices:\n  MTL0: Apple M4 Pro (16384 MiB, 16384 MiB free)\n";
        let vram_m4_24 = parse_llama_list_devices_max_vram_mib(m4_pro_24);
        assert_eq!(vram_m4_24, Some(16_384));
        assert!(!visible_builtin_models_for_gpu(false, vram_m4_24)
            .iter()
            .any(|m| m.id == "qwen4-35b-a3b"));

        // 4. 64 GB Mac (Metal recommended working-set size ~48 GiB) -> shown
        let mac_64 = "Available devices:\n  MTL0: Apple M3 Max (49152 MiB, 49152 MiB free)\n";
        let vram_mac_64 = parse_llama_list_devices_max_vram_mib(mac_64);
        assert_eq!(vram_mac_64, Some(49_152));
        assert!(visible_builtin_models_for_gpu(false, vram_mac_64)
            .iter()
            .any(|m| m.id == "qwen4-35b-a3b"));

        // 5. Parse failure / CPU-only / empty -> hidden
        for bad in [
            "",
            "error: unknown argument --list-devices\n",
            "Available devices:\n  CPU0: Apple Silicon (65536 MiB, 32000 MiB free)\n",
            "Available devices:\n",
        ] {
            let parsed = parse_llama_list_devices_max_vram_mib(bad);
            assert_eq!(parsed, None, "expected None for: {bad:?}");
            assert!(!visible_builtin_models_for_gpu(false, parsed)
                .iter()
                .any(|m| m.id == "qwen4-35b-a3b"));
        }
    }
}
