//! In-browser wasm32 static linker for Hipparchia sketches.
//!
//! Adapted from `riwl` in `AngelOnFira/rust@riw-wasm20` (MIT License) to run
//! directly as a `wasm32-unknown-unknown` module with zero WASI dependency:
//! static sysroot `.rlib`s and `allocator_shim.o` are parsed once on worker
//! startup and reused across every sketch compile.

pub mod archive;
pub mod emit;
pub mod link;
pub mod object;

pub use link::{link_with_pool, LinkConfig, StaticPool};

// --- byte-stream helpers shared by emit + reloc patching ---

pub(crate) fn uleb(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
}

pub(crate) fn sleb(out: &mut Vec<u8>, mut v: i64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        let sign = b & 0x40 != 0;
        if (v == 0 && !sign) || (v == -1 && sign) {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
}

/// Patch a 5-byte padded ULEB in place (reloc sites are always padded).
pub(crate) fn patch_uleb5(buf: &mut [u8], off: usize, v: u32) {
    buf[off] = (v & 0x7f) as u8 | 0x80;
    buf[off + 1] = ((v >> 7) & 0x7f) as u8 | 0x80;
    buf[off + 2] = ((v >> 14) & 0x7f) as u8 | 0x80;
    buf[off + 3] = ((v >> 21) & 0x7f) as u8 | 0x80;
    buf[off + 4] = ((v >> 28) & 0x0f) as u8;
}

/// Patch a 5-byte padded SLEB in place (i32 value range).
pub(crate) fn patch_sleb5(buf: &mut [u8], off: usize, v: i32) {
    buf[off] = (v & 0x7f) as u8 | 0x80;
    buf[off + 1] = ((v >> 7) & 0x7f) as u8 | 0x80;
    buf[off + 2] = ((v >> 14) & 0x7f) as u8 | 0x80;
    buf[off + 3] = ((v >> 21) & 0x7f) as u8 | 0x80;
    buf[off + 4] = ((v >> 28) & 0x7f) as u8;
}

pub(crate) fn patch_le32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

// --- relocation type constants (tool-conventions Linking.md) ---
pub(crate) const R_WASM_FUNCTION_INDEX_LEB: u8 = 0;
pub(crate) const R_WASM_TABLE_INDEX_SLEB: u8 = 1;
pub(crate) const R_WASM_TABLE_INDEX_I32: u8 = 2;
pub(crate) const R_WASM_MEMORY_ADDR_LEB: u8 = 3;
pub(crate) const R_WASM_MEMORY_ADDR_SLEB: u8 = 4;
pub(crate) const R_WASM_MEMORY_ADDR_I32: u8 = 5;
pub(crate) const R_WASM_TYPE_INDEX_LEB: u8 = 6;
pub(crate) const R_WASM_GLOBAL_INDEX_LEB: u8 = 7;
pub(crate) const R_WASM_MEMORY_ADDR_REL_SLEB: u8 = 11;
pub(crate) const R_WASM_TABLE_NUMBER_LEB: u8 = 20;

// --- symbol flags ---
pub(crate) const WASM_SYM_BINDING_WEAK: u32 = 0x01;
pub(crate) const WASM_SYM_BINDING_LOCAL: u32 = 0x02;
pub(crate) const WASM_SYM_UNDEFINED: u32 = 0x10;

// --- wasm32 host ABI for browser Worker / Node ---

#[cfg(target_arch = "wasm32")]
mod wasm_abi {
    use std::cell::RefCell;

    use crate::link::{link_with_pool, LinkConfig, StaticPool};
    use crate::object::InputObject;

    struct State {
        pool: StaticPool,
        out: Vec<u8>,
        err: Vec<u8>,
    }

    impl State {
        fn new() -> Self {
            Self {
                pool: StaticPool::new(),
                out: Vec::new(),
                err: Vec::new(),
            }
        }
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::new(State::new());
    }

    fn set_err(msg: impl Into<String>) {
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            st.out.clear();
            st.err = msg.into().into_bytes();
        });
    }

    unsafe fn slice_from_raw<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
        if len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(ptr, len) }
        }
    }

    #[no_mangle]
    pub extern "C" fn alloc(len: usize) -> *mut u8 {
        let mut buf = Vec::<u8>::with_capacity(len);
        let ptr = buf.as_mut_ptr();
        std::mem::forget(buf);
        ptr
    }

    #[no_mangle]
    pub extern "C" fn dealloc(ptr: *mut u8, len: usize) {
        if !ptr.is_null() && len > 0 {
            unsafe {
                drop(Vec::from_raw_parts(ptr, 0, len));
            }
        }
    }

    #[no_mangle]
    pub extern "C" fn reset_static_pool() {
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            st.pool = StaticPool::new();
            st.out.clear();
            st.err.clear();
        });
    }

    #[no_mangle]
    pub extern "C" fn add_static_archive(
        name_ptr: *const u8,
        name_len: usize,
        data_ptr: *const u8,
        data_len: usize,
    ) -> i32 {
        let name_bytes = unsafe { slice_from_raw(name_ptr, name_len) };
        let data = unsafe { slice_from_raw(data_ptr, data_len) };
        let name = match std::str::from_utf8(name_bytes) {
            Ok(s) => s,
            Err(e) => {
                set_err(format!("invalid archive name utf8: {e}"));
                return 1;
            }
        };
        let res = STATE.with(|s| s.borrow_mut().pool.add_archive_bytes(name, data));
        match res {
            Ok(()) => 0,
            Err(e) => {
                set_err(format!("{e:#}"));
                1
            }
        }
    }

    #[no_mangle]
    pub extern "C" fn add_static_object(
        name_ptr: *const u8,
        name_len: usize,
        data_ptr: *const u8,
        data_len: usize,
    ) -> i32 {
        let name_bytes = unsafe { slice_from_raw(name_ptr, name_len) };
        let data = unsafe { slice_from_raw(data_ptr, data_len) };
        let name = match std::str::from_utf8(name_bytes) {
            Ok(s) => s,
            Err(e) => {
                set_err(format!("invalid object name utf8: {e}"));
                return 1;
            }
        };
        let res = STATE.with(|s| s.borrow_mut().pool.add_object_bytes(name, data));
        match res {
            Ok(()) => 0,
            Err(e) => {
                set_err(format!("{e:#}"));
                1
            }
        }
    }

    #[no_mangle]
    pub extern "C" fn link_sketch_object(obj_ptr: *const u8, obj_len: usize) -> i32 {
        let obj_bytes = unsafe { slice_from_raw(obj_ptr, obj_len) };
        let parsed = match InputObject::parse("sketch.o", obj_bytes) {
            Ok(o) => o,
            Err(e) => {
                set_err(format!("parse sketch.o: {e:#}"));
                return 1;
            }
        };
        let cfg = LinkConfig {
            exports: vec![
                "main".to_string(),
                "hp_setup".to_string(),
                "hp_draw".to_string(),
            ],
            no_entry: true,
            stack_size: 1 << 20,
            stack_first: true,
            allow_undefined: false,
        };
        let res = STATE.with(|s| {
            let st = s.borrow();
            link_with_pool(&st.pool, vec![parsed], &cfg)
        });
        match res {
            Ok(bytes) => {
                STATE.with(|s| {
                    let mut st = s.borrow_mut();
                    st.err.clear();
                    st.out = bytes;
                });
                0
            }
            Err(e) => {
                set_err(format!("{e:#}"));
                1
            }
        }
    }

    #[no_mangle]
    pub extern "C" fn out_ptr() -> *const u8 {
        STATE.with(|s| s.borrow().out.as_ptr())
    }

    #[no_mangle]
    pub extern "C" fn out_len() -> usize {
        STATE.with(|s| s.borrow().out.len())
    }

    #[no_mangle]
    pub extern "C" fn err_ptr() -> *const u8 {
        STATE.with(|s| s.borrow().err.as_ptr())
    }

    #[no_mangle]
    pub extern "C" fn err_len() -> usize {
        STATE.with(|s| s.borrow().err.len())
    }
}
