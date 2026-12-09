//! GIF recording on the [`Context`]: `save_gif`/`save_gif_to` start a recording,
//! the runner feeds one RGBA frame at a time via `record_gif_frame`.

use std::path::Path;

use crate::context::Context;

/// When GIF frames are recorded: every rendered frame, or only frames the user
/// captures by pressing **s** in the sketch window.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GifMode {
    /// Record every frame (the default).
    EveryFrame = 0,
    /// Record only when the user presses "s" in the sketch window. Headless
    /// runs have no keyboard, so they fall back to recording every frame.
    OnKey = 1,
}

impl GifMode {
    /// Decode from the stable ABI discriminant.
    pub fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(GifMode::EveryFrame),
            1 => Some(GifMode::OnKey),
            _ => None,
        }
    }
}

/// GIF export parameters requested by a sketch via [`Context::save_gif`] or
/// [`Context::save_gif_to`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GifConfig {
    pub fps: u16,
    pub frames: u64,
    pub mode: GifMode,
}

/// In-memory animated GIF encoder using the exact same quantization, delay,
/// disposal, and infinite-repeat settings as [`Context::record_gif_frame`].
/// Used by browser/wasm runtimes (where there is no local filesystem) and tests.
pub struct MemoryGifEncoder {
    width: u32,
    height: u32,
    fps: u16,
    encoder: gif::Encoder<Vec<u8>>,
}

impl MemoryGifEncoder {
    /// Start a new in-memory GIF encoding session for `width` x `height` frames
    /// at `fps` frames per second.
    pub fn new(width: u32, height: u32, fps: u16) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Err("GIF dimensions must be non-zero".to_string());
        }
        let mut encoder = gif::Encoder::new(Vec::new(), width as u16, height as u16, &[])
            .map_err(|e| format!("cannot create GIF encoder: {e}"))?;
        encoder
            .set_repeat(gif::Repeat::Infinite)
            .map_err(|e| format!("cannot set infinite repeat: {e}"))?;
        Ok(Self {
            width,
            height,
            fps: fps.max(1),
            encoder,
        })
    }

    /// Encode one tightly packed RGBA8 frame (`width * height * 4` bytes).
    pub fn add_frame(&mut self, rgba: &[u8]) -> Result<(), String> {
        let expected = (self.width as usize)
            .saturating_mul(self.height as usize)
            .saturating_mul(4);
        if rgba.len() != expected {
            return Err(format!(
                "invalid RGBA buffer length: got {}, expected {expected}",
                rgba.len()
            ));
        }
        let frame = build_gif_frame(self.width, self.height, self.fps, rgba);
        self.encoder
            .write_frame(&frame)
            .map_err(|e| format!("write_frame failed: {e}"))
    }

    /// Finish encoding, write the GIF trailer, and return the complete GIF89a bytes.
    pub fn finish(self) -> Result<Vec<u8>, String> {
        self.encoder
            .into_inner()
            .map_err(|e| format!("cannot finalize GIF: {e}"))
    }
}

fn build_gif_frame(width: u32, height: u32, fps: u16, rgba: &[u8]) -> gif::Frame<'static> {
    let mut pixels = rgba.to_vec();
    let mut frame = gif::Frame::from_rgba(width as u16, height as u16, &mut pixels);
    // GIF delay is in 10 ms units: round(100 / fps), at least 1
    frame.delay = ((100 + fps.max(1) as u32 / 2) / fps.max(1) as u32).max(1) as u16;
    frame.dispose = gif::DisposalMethod::Any;
    frame
}

/// State of an active GIF recording started with [`Context::save_gif`].
/// The encoder is created lazily on the first frame so the GIF size follows
/// the canvas size at draw time, not at `save_gif` time.
pub(crate) struct GifRecording {
    /// Output file path.
    pub path: String,
    /// Frames per second (frame delay is stored in 10 ms units).
    pub fps: u16,
    /// Frames left to record; the recording ends when this reaches 0.
    pub remaining: u64,
    /// When frames are recorded (every frame vs. on "s" key press).
    pub mode: GifMode,
    /// File writer, handed to the encoder on the first frame.
    writer: Option<std::io::BufWriter<std::fs::File>>,
    /// GIF encoder, created on the first recorded frame.
    encoder: Option<gif::Encoder<std::io::BufWriter<std::fs::File>>>,
}

impl Context {
    /// Record the next `frames` frames as an animated GIF at `fps` frames per
    /// second. The file is named after the sketch with a running suffix —
    /// `<sketch>-1.gif`, `<sketch>-2.gif`, ... in the working directory (first
    /// free suffix wins). Call once, typically in `setup`. The file is
    /// finished once all frames are recorded.
    ///
    /// `mode` selects when frames are captured: [`GifMode::EveryFrame`] records
    /// every rendered frame; [`GifMode::OnKey`] records a frame only when the
    /// user presses "s" in the sketch window (headless runs record every frame).
    pub fn save_gif(&mut self, fps: u16, frames: u64, mode: GifMode) {
        self.requested_gif = Some(GifConfig {
            fps: fps.max(1),
            frames,
            mode,
        });
        if !self.gif_io_enabled {
            return;
        }
        let path = next_gif_path_in(".", &self.sketch_name);
        if let Err(e) = self.save_gif_to(&path, fps, frames, mode) {
            eprintln!("save_gif: {e}");
        }
    }

    /// Like [`Context::save_gif`], but with an explicit output path.
    pub fn save_gif_to(&mut self, path: &str, fps: u16, frames: u64, mode: GifMode) -> std::io::Result<()> {
        self.requested_gif = Some(GifConfig {
            fps: fps.max(1),
            frames,
            mode,
        });
        if !self.gif_io_enabled {
            return Ok(());
        }
        self.start_gif_recording(Path::new(path), fps, frames, mode)
    }

    /// Start a host-authorized GIF recording to `path` regardless of
    /// [`Context::set_gif_io_enabled`].
    pub fn start_gif_recording(
        &mut self,
        path: &Path,
        fps: u16,
        frames: u64,
        mode: GifMode,
    ) -> std::io::Result<()> {
        let file = std::fs::File::create(path)?;
        self.gif = Some(GifRecording {
            path: path.to_string_lossy().into_owned(),
            fps: fps.max(1),
            remaining: frames,
            mode,
            writer: Some(std::io::BufWriter::new(file)),
            encoder: None,
        });
        Ok(())
    }

    /// Most recent GIF configuration requested by the sketch, if any.
    pub fn requested_gif(&self) -> Option<GifConfig> {
        self.requested_gif
    }

    /// Whether a GIF recording is currently active.
    pub fn is_recording_gif(&self) -> bool {
        self.gif.is_some()
    }

    pub fn gif_path(&self) -> Option<String> {
        self.gif.as_ref().map(|g| g.path.clone())
    }

    /// The recording mode of the active GIF recording, if any.
    pub fn gif_mode(&self) -> Option<GifMode> {
        self.gif.as_ref().map(|g| g.mode)
    }

    /// Mark that the user pressed "s": the next rendered frame is recorded
    /// (only relevant for [`GifMode::OnKey`] recordings).
    pub fn request_gif_frame(&mut self) {
        self.gif_frame_requested = true;
    }

    /// Take (and clear) a pending "s" key frame request.
    pub fn take_gif_frame_request(&mut self) -> bool {
        std::mem::take(&mut self.gif_frame_requested)
    }

    /// Encode one rendered frame (RGBA8) into the GIF. Returns `true` when the
    /// last frame was written and the file is finished.
    pub fn record_gif_frame(&mut self, width: u32, height: u32, rgba: &[u8]) -> bool {
        if self.gif.is_none() {
            return false;
        }
        let finished = {
            let rec = self.gif.as_mut().unwrap();
            if rec.encoder.is_none() {
                let writer = rec.writer.take().expect("gif writer missing");
                let mut encoder = match gif::Encoder::new(writer, width as u16, height as u16, &[]) {
                    Ok(e) => e,
                    Err(e) => {
                        eprintln!("save_gif: cannot create encoder: {e}");
                        self.gif = None;
                        return true;
                    }
                };
                if let Err(e) = encoder.set_repeat(gif::Repeat::Infinite) {
                    eprintln!("save_gif: cannot set infinite repeat: {e}");
                }
                rec.encoder = Some(encoder);
            }
            // quantize RGBA to a local palette (NeuQuant) and build the frame
            let frame = build_gif_frame(width, height, rec.fps, rgba);
            if let Some(encoder) = &mut rec.encoder {
                if let Err(e) = encoder.write_frame(&frame) {
                    eprintln!("save_gif: write_frame failed: {e}");
                }
            }
            rec.remaining = rec.remaining.saturating_sub(1);
            rec.remaining == 0
        };
        if finished {
            // dropping the encoder writes the GIF trailer and closes the file
            self.gif = None;
        }
        finished
    }
}

/// Next free GIF path for a sketch in `dir`: `<name>-1.gif`, `<name>-2.gif`, ...
pub(crate) fn next_gif_path_in(dir: &str, name: &str) -> String {
    let mut n = 1;
    loop {
        let p = if dir == "." {
            format!("{name}-{n}.gif")
        } else {
            format!("{dir}/{name}-{n}.gif")
        };
        if !std::path::Path::new(&p).exists() {
            return p;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_paths_get_running_suffix() {
        let dir = std::env::temp_dir().join(format!("hipparchia-gifname-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.to_str().unwrap();
        assert_eq!(next_gif_path_in(d, "random_lines"), format!("{d}/random_lines-1.gif"));
        std::fs::write(dir.join("random_lines-1.gif"), b"x").unwrap();
        assert_eq!(next_gif_path_in(d, "random_lines"), format!("{d}/random_lines-2.gif"));
        std::fs::write(dir.join("random_lines-2.gif"), b"x").unwrap();
        assert_eq!(next_gif_path_in(d, "random_lines"), format!("{d}/random_lines-3.gif"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn memory_gif_encoder_produces_valid_gif89a() {
        let mut enc = MemoryGifEncoder::new(16, 16, 15).expect("encoder");
        let frame1 = vec![200u8; 16 * 16 * 4];
        let frame2 = vec![40u8; 16 * 16 * 4];
        enc.add_frame(&frame1).expect("frame1");
        enc.add_frame(&frame2).expect("frame2");
        let bytes = enc.finish().expect("finish");
        assert_eq!(&bytes[0..6], b"GIF89a");
        assert!(bytes.len() > 64);
    }
}
