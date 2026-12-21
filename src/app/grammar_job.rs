//! Background installation of tree-sitter grammar packs for `:grammar install`.
//!
//! Runs `syntax::builder::build_pack` on a worker thread via `crate::job`
//! so cloning, compiling and warming `.dylib` files never blocks the UI.
//! As each pack finishes, the main thread refreshes syntax highlighting on
//! every open buffer of that language.

use std::path::PathBuf;

use crate::job::{self, Job, Waker};
use crate::syntax::builder::{self, InstallReport, SourceMode};
use crate::syntax::registry;

/// One progress event from a grammar install worker.
#[derive(Debug, Clone)]
pub enum GrammarEvent {
    /// One grammar pack finished building and warming.
    Installed(InstallReport),
    /// One grammar pack failed to install.
    Failed {
        /// Pack name.
        name: &'static str,
        /// Error message.
        reason: String,
    },
}

/// Start a background job that builds `names` into `dest_dir`.
pub fn spawn_install(
    names: Vec<&'static str>,
    dest_dir: PathBuf,
    wake: Option<Waker>,
) -> Job<GrammarEvent> {
    let limit = names.len().max(1);
    job::spawn(wake, limit, move |sink| {
        for name in names {
            if sink.is_cancelled() {
                break;
            }
            let Some(spec) = registry::find(name) else {
                continue;
            };
            let event = match builder::build_pack(spec, &dest_dir, SourceMode::Auto) {
                Ok(report) => GrammarEvent::Installed(report),
                Err(reason) => GrammarEvent::Failed { name, reason },
            };
            let _ = sink.add(event);
            sink.flush();
        }
    })
}
