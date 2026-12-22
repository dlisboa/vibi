//! `cargo xtask grammars`: compile runtime tree-sitter grammar packs.
//!
//! Usage:
//! - `cargo xtask grammars`              build all 18 packs into the default dir
//! - `cargo xtask grammars rust ruby`    build only the named packs
//! - `cargo xtask grammars --dir PATH`   install into PATH instead
//! - `cargo xtask grammars --git`        fetch from upstream git instead of Cargo cache

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use vibi::syntax::builder::{self, InstallReport, SourceMode};
use vibi::syntax::loader;
use vibi::syntax::registry::{self, GrammarSpec};

/// Parsed arguments of `cargo xtask grammars`.
struct Opts {
    dir: PathBuf,
    mode: SourceMode,
    specs: Vec<&'static GrammarSpec>,
}

/// Build the requested grammar packs in parallel and print a size table.
pub fn run(args: &[String]) -> Result<(), String> {
    let opts = parse_args(args)?;
    let started = Instant::now();
    let results = build_parallel(&opts)?;
    let mut total_bytes = 0u64;
    let mut errors = Vec::new();
    println!("Grammars installed in {}:", opts.dir.display());
    for res in results {
        match res {
            Ok(report) => {
                total_bytes += report.bytes;
                println!(
                    "  {:<12} {:>6.0} KB  ABI {}",
                    report.name,
                    kb(report.bytes),
                    report.abi
                );
            }
            Err(err) => errors.push(err),
        }
    }
    println!(
        "total: {:.2} MB across {} packs in {:.1}s",
        mb(total_bytes),
        opts.specs.len() - errors.len(),
        started.elapsed().as_secs_f64()
    );
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!("failed grammars:\n{}", errors.join("\n")))
    }
}

fn parse_args(args: &[String]) -> Result<Opts, String> {
    let mut dir = loader::grammars_dir().ok_or("HOME is not set; pass --dir PATH")?;
    let mut mode = SourceMode::Auto;
    let mut names = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--dir" => {
                let value = it.next().ok_or("missing path after --dir")?;
                dir = PathBuf::from(value);
            }
            "--git" => mode = SourceMode::Git,
            "--cache" => mode = SourceMode::CargoCache,
            other if other.starts_with('-') => {
                return Err(format!("unknown flag `{other}`"));
            }
            name => names.push(name),
        }
    }
    let specs = resolve_specs(&names)?;
    Ok(Opts { dir, mode, specs })
}

fn resolve_specs(names: &[&str]) -> Result<Vec<&'static GrammarSpec>, String> {
    if names.is_empty() {
        return Ok(registry::GRAMMARS.iter().collect());
    }
    let mut specs = Vec::with_capacity(names.len());
    for &name in names {
        let spec = registry::find(name).ok_or_else(|| format!("unknown grammar `{name}`"))?;
        if !specs.contains(&spec) {
            specs.push(spec);
        }
    }
    Ok(specs)
}

/// Compile `opts.specs` across worker threads (at most 8 at once).
fn build_parallel(opts: &Opts) -> Result<Vec<Result<InstallReport, String>>, String> {
    let workers = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(4)
        .min(8)
        .min(opts.specs.len().max(1));
    let queue: Mutex<std::collections::VecDeque<&'static GrammarSpec>> =
        Mutex::new(opts.specs.iter().copied().collect());
    let done: Mutex<Vec<Result<InstallReport, String>>> = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(spec) = queue.lock().ok().and_then(|mut q| q.pop_front()) {
                    let res = builder::build_pack(spec, &opts.dir, opts.mode)
                        .map_err(|e| format!("{}: {e}", spec.name));
                    if let Ok(mut out) = done.lock() {
                        out.push(res);
                    }
                }
            });
        }
    });
    let mut results = done
        .into_inner()
        .map_err(|_| "grammar worker panicked".to_string())?;
    results.sort_by(|a, b| report_key(a).cmp(report_key(b)));
    Ok(results)
}

fn report_key(res: &Result<InstallReport, String>) -> &str {
    match res {
        Ok(r) => r.name,
        Err(e) => e.as_str(),
    }
}

#[expect(clippy::cast_precision_loss, reason = "display value")]
fn kb(bytes: u64) -> f64 {
    bytes as f64 / 1024.0
}

#[expect(clippy::cast_precision_loss, reason = "display value")]
fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1_048_576.0
}
