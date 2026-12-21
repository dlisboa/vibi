//! Dynamic loader for tree-sitter grammar packs (ADR 0015).
//!
//! Each pack is a folder `<grammars_dir>/<name>/` with `parser.dylib` and
//! `highlights.scm` (Markdown also has `inline.dylib` and `inline.scm`).
//! Libraries open with `RTLD_NOW | RTLD_LOCAL` and stay loaded for the life
//! of the process so `Language` pointers remain `'static`.
//!
//! This is one of the three modules where `unsafe` is permitted (`CLAUDE.md`).

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use tree_sitter::{LANGUAGE_VERSION, Language, MIN_COMPATIBLE_LANGUAGE_VERSION};
use tree_sitter_language::LanguageFn;

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

/// Resolve all symbols on load so a broken library fails here.
const RTLD_NOW: c_int = 0x2;

/// Keep grammar symbols private so scanners from two grammars never clash.
const RTLD_LOCAL: c_int = 0x4;

/// A loaded grammar pack from disk.
#[derive(Debug)]
pub struct LoadedPack {
    /// The main tree-sitter language.
    pub language: Language,
    /// The highlight query source.
    pub highlights: String,
    /// Optional inline grammar and its highlight query (Markdown).
    pub inline: Option<(Language, String)>,
    /// Optional custom text-object query from `<pack>/textobjects.scm`.
    pub objects: Option<String>,
}

/// Why a grammar pack failed to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// The pack folder or its `parser.dylib` is not installed.
    NotInstalled {
        /// Pack name.
        name: String,
        /// Expected library path.
        path: PathBuf,
    },
    /// `dlopen` failed on an existing file.
    DlOpen {
        /// Library path.
        path: PathBuf,
        /// Message from `dlerror`.
        reason: String,
    },
    /// `dlsym` did not find the parser entry point.
    MissingSymbol {
        /// Library path.
        path: PathBuf,
        /// Symbol name.
        symbol: String,
    },
    /// The parser ABI is outside the range of the linked `tree-sitter`.
    AbiMismatch {
        /// Pack or library name.
        name: String,
        /// ABI reported by the library.
        found: usize,
        /// Minimum ABI supported by this binary.
        min: usize,
        /// Maximum ABI supported by this binary.
        max: usize,
    },
    /// A required query file could not be read.
    MissingQuery {
        /// Query file path.
        path: PathBuf,
        /// IO error message.
        reason: String,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled { name, .. } => write!(f, "{name} grammar is not installed"),
            Self::DlOpen { path, reason } => {
                write!(f, "cannot load {}: {reason}", path.display())
            }
            Self::MissingSymbol { path, symbol } => {
                write!(f, "no symbol `{symbol}` in {}", path.display())
            }
            Self::AbiMismatch {
                name,
                found,
                min,
                max,
            } => write!(
                f,
                "{name} grammar ABI {found} is incompatible (vibi supports {min}..={max})"
            ),
            Self::MissingQuery { path, reason } => {
                write!(f, "cannot read {}: {reason}", path.display())
            }
        }
    }
}

/// The directory that holds installed grammar packs.
///
/// Uses `VIBI_GRAMMARS_DIR` when set and non-empty, else
/// `~/Library/Application Support/vibi/grammars`.
pub fn grammars_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("VIBI_GRAMMARS_DIR")
        && !dir.is_empty()
    {
        return Some(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/vibi/grammars"))
}

/// Load a single tree-sitter `Language` from `path` using symbol `symbol`,
/// and check its ABI against the linked runtime.
///
/// # Errors
///
/// Returns a [`LoadError`] if the file is missing, fails to open, lacks
/// `symbol`, or reports an incompatible ABI version.
pub fn load_library(name: &str, path: &Path, symbol: &str) -> Result<Language, LoadError> {
    if !path.is_file() {
        return Err(LoadError::NotInstalled {
            name: name.to_string(),
            path: path.to_path_buf(),
        });
    }
    let c_path =
        CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| LoadError::DlOpen {
            path: path.to_path_buf(),
            reason: "path contains a NUL byte".to_string(),
        })?;
    let c_symbol = CString::new(symbol).map_err(|_| LoadError::MissingSymbol {
        path: path.to_path_buf(),
        symbol: symbol.to_string(),
    })?;
    let raw = open_symbol(path, &c_path, symbol, &c_symbol)?;
    let language = language_from_symbol(raw);
    check_abi(name, &language)?;
    Ok(language)
}

/// Open `c_path` and look up `c_symbol`. Never calls `dlclose`.
fn open_symbol(
    path: &Path,
    c_path: &CString,
    symbol: &str,
    c_symbol: &CString,
) -> Result<*mut c_void, LoadError> {
    // SAFETY: `c_path` is a live NUL-terminated C string. `dlopen` reads it
    // only during the call. We never call `dlclose`, so loaded code stays
    // valid for the rest of the process.
    let handle = unsafe { dlopen(c_path.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
    if handle.is_null() {
        return Err(LoadError::DlOpen {
            path: path.to_path_buf(),
            reason: last_dlerror(),
        });
    }
    // SAFETY: `handle` is a live library handle and `c_symbol` is a live
    // NUL-terminated C string.
    let ptr = unsafe { dlsym(handle, c_symbol.as_ptr()) };
    if ptr.is_null() {
        return Err(LoadError::MissingSymbol {
            path: path.to_path_buf(),
            symbol: symbol.to_string(),
        });
    }
    Ok(ptr)
}

/// Turn a resolved `tree_sitter_<name>` function pointer into a `Language`.
fn language_from_symbol(ptr: *mut c_void) -> Language {
    // SAFETY: Every tree-sitter grammar exports `tree_sitter_<name>` with
    // signature `extern "C" fn() -> *const TSLanguage`. Its library stays
    // loaded for the life of the process.
    let language_fn = unsafe {
        let func: unsafe extern "C" fn() -> *const () = std::mem::transmute(ptr);
        LanguageFn::from_raw(func)
    };
    language_fn.into()
}

/// Read the last error from `dlerror`.
fn last_dlerror() -> String {
    // SAFETY: `dlerror` returns a thread-local C string or null.
    let err = unsafe { dlerror() };
    if err.is_null() {
        return "unknown dlopen error".to_string();
    }
    // SAFETY: `err` is non-null and points to a NUL-terminated string owned
    // by the dynamic linker until the next `dl*` call on this thread.
    unsafe { CStr::from_ptr(err) }
        .to_string_lossy()
        .into_owned()
}

/// Fail if `language` reports an ABI outside the runtime's supported range.
fn check_abi(name: &str, language: &Language) -> Result<(), LoadError> {
    let found = language.abi_version();
    if (MIN_COMPATIBLE_LANGUAGE_VERSION..=LANGUAGE_VERSION).contains(&found) {
        return Ok(());
    }
    Err(LoadError::AbiMismatch {
        name: name.to_string(),
        found,
        min: MIN_COMPATIBLE_LANGUAGE_VERSION,
        max: LANGUAGE_VERSION,
    })
}

/// Load a library once to trigger macOS code-signature caching and verify
/// its ABI. Return the reported ABI version.
///
/// # Errors
///
/// Returns the [`LoadError`] if the library cannot load or fails ABI checks.
pub fn warm_library(name: &str, path: &Path, symbol: &str) -> Result<usize, LoadError> {
    let language = load_library(name, path, symbol)?;
    Ok(language.abi_version())
}

/// Load a full grammar pack from `dir/<name>/`.
///
/// If `inline_symbol` is `Some`, also loads `inline.dylib` and `inline.scm`
/// when present.
///
/// # Errors
///
/// Returns a [`LoadError`] if `parser.dylib` or `highlights.scm` is missing
/// or invalid.
pub fn load_pack(
    dir: &Path,
    name: &str,
    symbol: &str,
    inline_symbol: Option<&str>,
) -> Result<LoadedPack, LoadError> {
    let pack_dir = dir.join(name);
    let lib_path = pack_dir.join("parser.dylib");
    let language = load_library(name, &lib_path, symbol)?;
    let query_path = pack_dir.join("highlights.scm");
    let highlights = fs::read_to_string(&query_path).map_err(|e| LoadError::MissingQuery {
        path: query_path,
        reason: e.to_string(),
    })?;
    let inline = match inline_symbol {
        Some(sym) => load_inline(&pack_dir, name, sym)?,
        None => None,
    };
    let objects = fs::read_to_string(pack_dir.join("textobjects.scm")).ok();
    Ok(LoadedPack {
        language,
        highlights,
        inline,
        objects,
    })
}

/// Load the optional inline grammar (`inline.dylib` and `inline.scm`) from
/// `pack_dir`.
fn load_inline(
    pack_dir: &Path,
    name: &str,
    symbol: &str,
) -> Result<Option<(Language, String)>, LoadError> {
    let lib_path = pack_dir.join("inline.dylib");
    if !lib_path.is_file() {
        return Ok(None);
    }
    let language = load_library(name, &lib_path, symbol)?;
    let query_path = pack_dir.join("inline.scm");
    let query = fs::read_to_string(&query_path).map_err(|e| LoadError::MissingQuery {
        path: query_path,
        reason: e.to_string(),
    })?;
    Ok(Some((language, query)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_library_returns_not_installed() {
        let dir = Path::new("/nonexistent/vibi-grammars-test");
        let err = load_pack(dir, "rust", "tree_sitter_rust", None).unwrap_err();
        assert!(matches!(err, LoadError::NotInstalled { name, .. } if name == "rust"));
    }

    #[test]
    fn corrupt_library_returns_dlopen_error() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp/loader_corrupt");
        let pack = dir.join("bad");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&pack).expect("dir");
        fs::write(pack.join("parser.dylib"), b"not a mach-o dylib").expect("write");
        let err = load_pack(&dir, "bad", "tree_sitter_bad", None).unwrap_err();
        assert!(matches!(err, LoadError::DlOpen { .. }), "{err}");
    }
}
