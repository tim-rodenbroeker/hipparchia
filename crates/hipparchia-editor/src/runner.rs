pub use hipparchia_host::{Frame, SketchError, SketchRunner};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn rejects_invalid_wasm_bytes() {
        let err = SketchRunner::new(b"not wasm", Path::new(".")).err();
        assert!(err.is_some(), "invalid wasm bytes must return SketchError");
    }
}
