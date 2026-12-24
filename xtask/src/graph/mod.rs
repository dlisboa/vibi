//! `cargo xtask graph`: pictures and data of how the code base fits together.
//!
//! The task asks `rust-analyzer` for an LSIF index (every use of every name,
//! with its definition), reads the Rust files with tree-sitter to learn what
//! each definition is, and builds three graphs:
//!
//! | File | Node | Edge `A -> B` |
//! |---|---|---|
//! | `modules` | a module (a file) | A uses a name that B defines |
//! | `types` | a struct, enum, trait or alias | A has a field of type B, a method of A takes or returns B, or A implements B |
//! | `functions` | a function or a method | A calls B |
//!
//! Each graph is written as `NAME.svg` (the picture) and `NAME.json` (nodes,
//! edges and metrics, for queries). `index.html` explains the graphs, and a full-screen
//! page for each graph lets you click through it. See ADR 0013.
//!
//! ```text
//! cargo xtask graph [--out DIR] [--lsif FILE] [--only NAME] [--tests] [--keep-isolated]
//! ```

mod analysis;
mod builders;
mod html;
mod json;
mod layout;
mod lsif;
mod model;
mod source;
mod svg;

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use analysis::Project;
use model::{Graph, Metrics};

/// What the command line asked for.
struct Options {
    lsif: Option<PathBuf>,
    out: PathBuf,
    only: Option<String>,
    tests: bool,
    keep_isolated: bool,
}

/// Run the task. `args` are the words after `graph`.
pub fn run(args: &[String]) -> Result<(), String> {
    let options = parse_args(args)?;
    let root = crate::root();
    let dump = match &options.lsif {
        Some(path) => fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?,
        None => rust_analyzer_dump(&root)?,
    };
    let index = lsif::load(&dump)?;
    let project = Project::load(&root, &index, options.tests)?;
    println!(
        "graph: {} files, {} identifiers",
        project.files.len(),
        project.refs.len()
    );
    fs::create_dir_all(&options.out).map_err(|e| format!("{}: {e}", options.out.display()))?;
    let mut drawn = Vec::new();
    for name in ["modules", "types", "functions"] {
        if options.only.as_deref().is_some_and(|only| only != name) {
            continue;
        }
        let mut graph = match name {
            "modules" => builders::modules(&project),
            "types" => builders::types(&project),
            _ => builders::functions(&project),
        };
        if name != "modules" && !options.keep_isolated {
            graph.drop_isolated();
        }
        drawn.push(write_graph(name, graph, &options)?);
    }
    if options.only.is_none() {
        write_pages(&drawn, &project, &options)?;
    }
    Ok(())
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        lsif: None,
        out: crate::root().join("target").join("graph"),
        only: None,
        tests: false,
        keep_isolated: false,
    };
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut value = |what: &str| words.next().ok_or(format!("{word} needs {what}"));
        match word.as_str() {
            "--lsif" => options.lsif = Some(PathBuf::from(value("a file")?)),
            "--out" => options.out = PathBuf::from(value("a directory")?),
            "--only" => options.only = Some(value("modules, types or functions")?.clone()),
            "--tests" => options.tests = true,
            "--keep-isolated" => options.keep_isolated = true,
            other => return Err(format!("unknown option `{other}`\n{USAGE}")),
        }
    }
    if let Some(only) = &options.only
        && !["modules", "types", "functions"].contains(&only.as_str())
    {
        return Err(format!("--only takes modules, types or functions\n{USAGE}"));
    }
    Ok(options)
}

const USAGE: &str =
    "usage: cargo xtask graph [--out DIR] [--lsif FILE] [--only NAME] [--tests] [--keep-isolated]";

/// Run `rust-analyzer lsif` on the workspace. It takes about ten seconds.
fn rust_analyzer_dump(root: &std::path::Path) -> Result<String, String> {
    println!("graph: running `rust-analyzer lsif .` (about 10 s)");
    let output = Command::new("rust-analyzer")
        .args(["lsif", "."])
        .current_dir(root)
        .output()
        .map_err(|e| {
            format!("cannot start rust-analyzer: {e} (try `rustup component add rust-analyzer`)")
        })?;
    if !output.status.success() {
        let log = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = log.lines().rev().take(5).collect();
        return Err(format!("rust-analyzer failed:\n{}", tail.join("\n")));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("rust-analyzer wrote bad text: {e}"))
}

/// Lay out one graph, then write its picture and its data.
fn write_graph(name: &'static str, graph: Graph, options: &Options) -> Result<html::Drawn, String> {
    let metrics = graph.metrics();
    let style = style_of(name, &graph, &metrics);
    let (visual, space) = svg::radii(&graph, &metrics, &style);
    let (groups, _) = graph.group_indices();
    let edges: Vec<(usize, usize, f64)> = graph
        .edges
        .iter()
        .map(|e| (e.from, e.to, f64::from(e.weight)))
        .collect();
    let placed = layout::place(&groups, &space, &edges);
    let picture = svg::render(&graph, &metrics, &placed, &visual, &style);
    let svg_path = options.out.join(format!("{name}.svg"));
    let json_path = options.out.join(format!("{name}.json"));
    fs::write(&svg_path, picture).map_err(|e| format!("{}: {e}", svg_path.display()))?;
    fs::write(&json_path, graph.to_json(&metrics))
        .map_err(|e| format!("{}: {e}", json_path.display()))?;
    println!(
        "graph: {name}: {} nodes, {} edges -> {}",
        graph.nodes.len(),
        graph.edges.len(),
        svg_path.display()
    );
    print_widest(&graph, &metrics);
    Ok(html::Drawn {
        key: name,
        graph,
        metrics,
        placed,
        visual,
        style,
    })
}

/// Write the guide (`index.html`) and one page for each graph.
fn write_pages(drawn: &[html::Drawn], project: &Project, options: &Options) -> Result<(), String> {
    for (name, page) in html::pages(drawn, &project.tops, &git_version()) {
        let path = options.out.join(&name);
        fs::write(&path, page).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    println!(
        "graph: pages -> {}",
        options.out.join("index.html").display()
    );
    Ok(())
}

/// The short commit of the work tree, with a mark for uncommitted changes.
fn git_version() -> String {
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(crate::root())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let Some(commit) = git(&["rev-parse", "--short", "HEAD"]) else {
        return "an unknown version of the code".to_string();
    };
    let dirty = git(&["status", "--porcelain"]).is_some_and(|s| !s.is_empty());
    format!(
        "commit {commit}{}",
        if dirty {
            " (with uncommitted changes)"
        } else {
            ""
        }
    )
}

/// The drawing style of each graph.
fn style_of(name: &str, graph: &Graph, metrics: &Metrics) -> svg::Style {
    let hover = "Hover a circle to follow its edges. Colors are top-level modules.";
    match name {
        "modules" => svg::Style {
            base: 5.0,
            scale: 2.6,
            cap: 26.0,
            font: 10.5,
            show_sub: true,
            label_min_fan_in: 0,
            notes: vec![
                "Circle size: the number of modules that use this module.".to_string(),
                hover.to_string(),
            ],
        },
        "types" => svg::Style {
            base: 4.5,
            scale: 2.4,
            cap: 24.0,
            font: 10.0,
            show_sub: false,
            label_min_fan_in: 0,
            notes: vec![
                "Circle size: the number of types that use this type.".to_string(),
                "Solid arrow: a field, or an impl. Dashed arrow: a method takes or returns the type."
                    .to_string(),
                hover.to_string(),
            ],
        },
        _ => svg::Style {
            base: 2.6,
            scale: 1.8,
            cap: 16.0,
            font: 9.0,
            show_sub: false,
            label_min_fan_in: label_threshold(graph, metrics),
            notes: vec![
                "Circle size: the number of functions that call this function. Only the widest are named."
                    .to_string(),
                hover.to_string(),
            ],
        },
    }
}

/// The smallest fan-in that gets a label, so that about one node in eight
/// is named in a large graph.
fn label_threshold(graph: &Graph, metrics: &Metrics) -> usize {
    let mut fan_in = metrics.fan_in.clone();
    fan_in.sort_unstable_by(|a, b| b.cmp(a));
    let named = (graph.nodes.len() / 8).max(24);
    fan_in.get(named).copied().map_or(0, |n| n + 1).max(2)
}

/// Print the five nodes where a change would spread the furthest.
fn print_widest(graph: &Graph, metrics: &Metrics) {
    for i in metrics.widest(5) {
        println!(
            "         blast radius {:>4}  fan-in {:>3}  {}",
            metrics.blast[i], metrics.fan_in[i], graph.nodes[i].detail
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_string()).collect()
    }

    #[test]
    fn parses_options() {
        let options =
            parse_args(&args(&["--out", "x", "--only", "types", "--tests"])).expect("valid");
        assert_eq!(options.out, PathBuf::from("x"));
        assert_eq!(options.only.as_deref(), Some("types"));
        assert!(options.tests && !options.keep_isolated);
    }

    #[test]
    fn rejects_bad_options() {
        assert!(parse_args(&args(&["--nope"])).is_err());
        assert!(parse_args(&args(&["--out"])).is_err());
        assert!(parse_args(&args(&["--only", "bananas"])).is_err());
    }
}
