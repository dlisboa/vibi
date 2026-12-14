//! Spike for the runtime grammars proposal (docs/proposals/runtime-grammars.md).
//!
//! `cargo run --release --example runtime_grammar -- LIB.dylib NAME FILE`
//!
//! Load the parser `tree_sitter_NAME` from the shared library LIB with
//! `dlopen`, parse FILE with it, and print the timings. It proves that a
//! grammar built outside the binary works with the `tree-sitter` crate
//! that lvi already links. Not part of lvi.

use std::ffi::{CString, c_char, c_int, c_void};
use std::time::Instant;

use tree_sitter::{Language, Parser};
use tree_sitter_language::LanguageFn;

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

/// `RTLD_NOW`: resolve every symbol at load, so a bad library fails here.
const RTLD_NOW: c_int = 2;

fn load(lib: &str, name: &str) -> Result<Language, String> {
    let path = CString::new(lib).map_err(|e| e.to_string())?;
    let symbol = CString::new(format!("tree_sitter_{name}")).map_err(|e| e.to_string())?;
    // SAFETY: `path` and `symbol` are NUL-terminated C strings that live
    // for the whole call. `dlopen` and `dlsym` only read them.
    let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW) };
    if handle.is_null() {
        // SAFETY: `dlerror` returns a C string, or null if there is no error.
        let why = unsafe { dlerror() };
        let text = if why.is_null() {
            "unknown error".to_string()
        } else {
            // SAFETY: not null, so a NUL-terminated string that dlerror owns.
            unsafe { std::ffi::CStr::from_ptr(why) }
                .to_string_lossy()
                .into_owned()
        };
        return Err(text);
    }
    // SAFETY: `handle` is a live library handle and `symbol` is a C string.
    let function = unsafe { dlsym(handle, symbol.as_ptr()) };
    if function.is_null() {
        return Err(format!("no symbol tree_sitter_{name} in {lib}"));
    }
    // SAFETY: a tree-sitter grammar exports `tree_sitter_NAME` as
    // `extern "C" fn() -> *const TSLanguage`. The library stays loaded for
    // the life of the process: we never call `dlclose`.
    let language_fn = unsafe {
        LanguageFn::from_raw(std::mem::transmute::<
            *mut c_void,
            unsafe extern "C" fn() -> *const (),
        >(function))
    };
    Ok(language_fn.into())
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [lib, name, file] = args.as_slice() else {
        return Err("usage: runtime_grammar LIB NAME FILE".to_string());
    };
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let t = Instant::now();
    let language = load(lib, name)?;
    let loaded = t.elapsed();
    let mut parser = Parser::new();
    parser.set_language(&language).map_err(|e| e.to_string())?;
    let t = Instant::now();
    let tree = parser.parse(&text, None).ok_or("parse failed")?;
    let parsed = t.elapsed();
    let root = tree.root_node();
    println!(
        "{name}: dlopen+dlsym {loaded:?}, parse {} bytes {parsed:?}, root `{}`, {} children, error: {}",
        text.len(),
        root.kind(),
        root.child_count(),
        root.has_error()
    );
    Ok(())
}
