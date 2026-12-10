//! WebGPU rendering: one WGSL shader and one triangle-list pipeline
//! ([`pipeline`]), offscreen RGBA rendering with buffer readback
//! ([`readback`]), and headless device creation. Geometry is recorded per
//! frame in pixel coordinates (y down) and converted to clip space in the
//! vertex shader via a resolution uniform. Fills and strokes are both emitted
//! as triangles — strokes as quads around each segment (see `crate::shapes`).

mod dither_gpu;
mod pipeline;
mod readback;
pub mod software;

pub use pipeline::{FrameCommands, ImageVertex, RenderStep, Renderer, Vertex};
#[cfg(not(target_arch = "wasm32"))]
pub use readback::{render_frame_to_rgba, render_to_rgba};
pub use readback::{render_frame_to_rgba_async, render_to_rgba_async, Offscreen};
pub use software::{render_frame_to_rgba_cpu, render_to_rgba_cpu};

/// Check whether `navigator.gpu` is accessible in the current JS global scope
/// without panicking in non-browser environments (e.g. Node.js) or browsers
/// lacking WebGPU.
#[cfg(target_arch = "wasm32")]
fn has_browser_webgpu() -> bool {
    let global = js_sys::global();
    let Ok(nav) = js_sys::Reflect::get(&global, &js_sys::JsString::from("navigator")) else {
        return false;
    };
    if nav.is_undefined() || nav.is_null() {
        return false;
    }
    let Ok(gpu) = js_sys::Reflect::get(&nav, &js_sys::JsString::from("gpu")) else {
        return false;
    };
    !gpu.is_undefined() && !gpu.is_null()
}

/// Asynchronously create a headless WebGPU device/queue (no surface).
/// On native targets this falls back to a software adapter (e.g. Lavapipe)
/// when no GPU is available. On `wasm32-unknown-unknown` it uses the browser's
/// WebGPU API (`navigator.gpu`) and returns `Err` cleanly if WebGPU is
/// unavailable so callers can fall back to [`render_to_rgba_cpu`].
pub async fn create_device_async() -> Result<(wgpu::Device, wgpu::Queue), String> {
    #[cfg(target_arch = "wasm32")]
    if !has_browser_webgpu() {
        return Err("browser WebGPU (navigator.gpu) is not available".to_string());
    }

    #[cfg(not(target_arch = "wasm32"))]
    let instance = {
        static INSTANCE: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
        INSTANCE.get_or_init(|| wgpu::Instance::new(&wgpu::InstanceDescriptor::default()))
    };
    #[cfg(target_arch = "wasm32")]
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..Default::default()
    });

    // prefer a real GPU; on failure retry with the forced fallback adapter
    // (software rendering, e.g. Lavapipe on native or fallback on WebGPU)
    let adapter = match instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        })
        .await
    {
        Ok(adapter) => adapter,
        Err(_) => instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: true,
            })
            .await
            .map_err(|e| format!("no wgpu adapter available: {e}"))?,
    };

    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("hipparchia-device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::default(),
            trace: wgpu::Trace::Off,
        })
        .await
        .map_err(|e| format!("request_device failed: {e}"))?;

    install_error_handler(&device);
    Ok((device, queue))
}

/// Create a headless WebGPU device/queue synchronously (native targets).
#[cfg(not(target_arch = "wasm32"))]
pub fn create_device() -> Result<(wgpu::Device, wgpu::Queue), String> {
    pollster::block_on(create_device_async())
}

/// Serialize GPU test execution in `hipparchia-core` so software Vulkan
/// drivers (Mesa lavapipe/llvmpipe in CI) do not race concurrent device
/// creation/teardown across Rust test threads.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn gpu_test_lock() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::{Mutex, OnceLock};
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Run a test closure with a shared headless GPU device/queue under
/// [`gpu_test_lock`].
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn with_test_device<R>(f: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> R) -> R {
    use std::sync::OnceLock;
    let _guard = gpu_test_lock();
    static GPU: OnceLock<(wgpu::Device, wgpu::Queue)> = OnceLock::new();
    let (device, queue) =
        GPU.get_or_init(|| create_device().expect("GPU adapter required for hipparchia-core tests"));
    f(device, queue)
}

/// Print every uncaptured wgpu error (validation, out-of-memory, internal) to
/// stderr. wgpu reports these through the `log` facade by default, which is
/// silent here because no logger is installed — without this handler GPU-side
/// errors (bad pipeline, buffer misuse, ...) would vanish without a trace.
pub fn install_error_handler(device: &wgpu::Device) {
    device.on_uncaptured_error(Box::new(|err| match err {
        wgpu::Error::Validation { description, source } => {
            eprintln!("wgpu validation error: {description}\n  caused by: {source}");
        }
        wgpu::Error::OutOfMemory { source } => {
            eprintln!("wgpu out-of-memory error: {source}");
        }
        wgpu::Error::Internal { description, source } => {
            eprintln!("wgpu internal error: {description}\n  caused by: {source}");
        }
    }));
}
