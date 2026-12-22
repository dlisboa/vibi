//! `cargo xtask bench`: the numbers from spec §7.
//!
//! - the size of the release binary;
//! - the start-up time: from spawn to the end of the first frame, in a
//!   pty, the median of 20 runs;
//! - the peak memory (RSS) for a 10 MB file, from `/usr/bin/time -l`.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use vibi::testing::pty::Pty;

use crate::{cargo, root};

const RUNS: usize = 20;

/// Build the release binary and print the table.
pub fn run() -> Result<(), String> {
    cargo(&["build", "--release", "--quiet", "-p", "vibi"])?;
    let binary = root().join("target/release/vibi");
    let size = fs::metadata(&binary).map_err(|e| e.to_string())?.len();
    // Ensure the runtime Rust grammar pack is built and warmed so the
    // benchmark measures dynamic loading + highlighting.
    let grammars_dir = ensure_rust_pack()?;
    // A Rust file, so that the time includes the parser and the highlight
    // query. VIBI_BACKGROUND skips the terminal query, which the test
    // terminal does not answer.
    let small = root().join("tests/fixtures/sample.rs");
    let startup = median_startup(&binary, &small, &grammars_dir)?;
    let big = big_file()?;
    let rss = peak_rss(&binary, &big)?;
    println!("| Measure | Value | Target |");
    println!("|---|---|---|");
    println!("| release binary | {:.2} MB | < 3.5 MB |", mb(size));
    println!(
        "| start-up to first frame | {:.1} ms | < 20 ms |",
        startup.as_secs_f64() * 1000.0
    );
    println!("| peak RSS, 10 MB file | {:.1} MB | < 40 MB |", mb(rss));
    Ok(())
}

/// Ensure `target/bench/grammars/rust` is built and warmed for the benchmark.
fn ensure_rust_pack() -> Result<std::path::PathBuf, String> {
    let dir = root().join("target/bench/grammars");
    let lib = dir.join("rust/parser.dylib");
    if !lib.is_file() {
        let spec = vibi::syntax::registry::find("rust").ok_or("missing rust grammar spec")?;
        vibi::syntax::builder::build_pack(spec, &dir, vibi::syntax::builder::SourceMode::Auto)?;
    }
    Ok(dir)
}

#[expect(clippy::cast_precision_loss, reason = "a display value")]
fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1_048_576.0
}

/// The median time from spawn to the end of the first synchronized frame.
fn median_startup(binary: &Path, file: &Path, grammars_dir: &Path) -> Result<Duration, String> {
    let mut times = Vec::new();
    let dir_str = grammars_dir.to_str().unwrap_or("");
    for _ in 0..RUNS {
        let start = Instant::now();
        let mut pty = Pty::spawn(
            binary,
            &[file.to_str().unwrap_or("")],
            (80, 24),
            &[
                ("VIBI_BACKGROUND", "1a1b26"),
                ("VIBI_GRAMMARS_DIR", dir_str),
            ],
        )
        .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        while !contains(&out, b"\x1b[?2026l") && start.elapsed() < Duration::from_secs(2) {
            out.extend(
                pty.read_until_quiet(Duration::from_millis(2))
                    .map_err(|e| e.to_string())?,
            );
        }
        if !contains(&out, b";38;") {
            return Err("first frame had no syntax colors (grammar failed to load?)".to_string());
        }
        times.push(start.elapsed());
        pty.write_keys(":q!<CR>").map_err(|e| e.to_string())?;
        let _ = pty.wait(Duration::from_secs(2));
    }
    times.sort();
    Ok(times[times.len() / 2])
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// A 10 MB text file in `target/bench/`, made once.
fn big_file() -> Result<std::path::PathBuf, String> {
    let path = root().join("target/bench/big.txt");
    if path.exists() {
        return Ok(path);
    }
    fs::create_dir_all(path.parent().expect("has a parent")).map_err(|e| e.to_string())?;
    let mut text = String::with_capacity(10 * 1_048_576 + 100);
    let mut n = 0;
    while text.len() < 10 * 1_048_576 {
        n += 1;
        text.push_str(&format!(
            "line {n}: the quick brown fox jumps over the lazy dog\n"
        ));
    }
    fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path)
}

/// The peak RSS in bytes of `vibi --headless` on `file`.
fn peak_rss(binary: &Path, file: &Path) -> Result<u64, String> {
    let out = Command::new("/usr/bin/time")
        .arg("-l")
        .arg(binary)
        .args(["--headless", "--keys", "G:q!<CR>"])
        .arg(file)
        .output()
        .map_err(|e| e.to_string())?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    stderr
        .lines()
        .find(|l| l.contains("maximum resident set size"))
        .and_then(|l| l.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| format!("no RSS in the output of /usr/bin/time:\n{stderr}"))
}
