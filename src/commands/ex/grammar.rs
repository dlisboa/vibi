//! Ex command `:grammar` for listing, installing and removing runtime
//! tree-sitter grammar packs (ADR 0015).
//!
//! - `:grammar` / `:grammar list`: list known grammars and their status.
//! - `:grammar install [NAME ... | all]`: build and install grammar packs
//!   in the background (`ExRequest::Grammar`). With no name, installs the
//!   grammar of the current buffer.
//! - `:grammar remove <NAME ... | all>`: remove installed pack folders.

use super::{ExArgs, ExCommand};
use crate::editor::language::language_for;
use crate::editor::{Editor, ExRequest, GrammarAction};
use crate::syntax::{builder, loader, registry};

/// The commands of this module, in match order.
pub static COMMANDS: [ExCommand; 1] = [ExCommand {
    name: "grammar",
    abbrev: "gram",
    aliases: &["grammars"],
    doc: "List, install or remove runtime tree-sitter grammars",
    bang: false,
    takes_args: true,
    run: grammar,
}];

fn grammar(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let mut parts = args.args.split_whitespace();
    match parts.next() {
        None | Some("list") => list_grammars(editor, parts.next()),
        Some("install") => {
            let names: Vec<&str> = parts.collect();
            install_grammars(editor, &names)
        }
        Some("remove") => {
            let names: Vec<&str> = parts.collect();
            remove_grammars(editor, &names)
        }
        Some(other) => Err(format!(
            "Unknown :grammar subcommand `{other}` (use list, install or remove)"
        )),
    }
}

fn list_grammars(editor: &mut Editor, extra: Option<&str>) -> Result<(), String> {
    if extra.is_some() {
        return Err("E488: Trailing characters".to_string());
    }
    let dir = loader::grammars_dir();
    editor.set_info(registry::listing(dir.as_deref()));
    Ok(())
}

fn install_grammars(editor: &mut Editor, names: &[&str]) -> Result<(), String> {
    let specs = if names.is_empty() {
        vec![current_buffer_pack(editor)?]
    } else if names == ["all"] {
        registry::GRAMMARS.iter().map(|g| g.name).collect()
    } else {
        resolve_pack_names(names)?
    };
    let label = if specs.len() == 1 {
        format!("Installing {} grammar...", specs[0])
    } else {
        format!("Installing {} grammars...", specs.len())
    };
    editor.set_info(label);
    editor
        .ex_requests
        .push(ExRequest::Grammar(GrammarAction::Install(specs)));
    Ok(())
}

fn remove_grammars(editor: &mut Editor, names: &[&str]) -> Result<(), String> {
    if names.is_empty() {
        return Err("usage: :grammar remove <name ... | all>".to_string());
    }
    let dir = loader::grammars_dir().ok_or("HOME is not set: no grammars directory")?;
    let targets: Vec<&'static str> = if names == ["all"] {
        registry::GRAMMARS.iter().map(|g| g.name).collect()
    } else {
        resolve_pack_names(names)?
    };
    let mut removed = Vec::new();
    for name in targets {
        if builder::remove_pack(name, &dir)? {
            removed.push(name);
        }
    }
    if removed.is_empty() {
        editor.set_info("No matching grammar packs were installed");
    } else {
        editor.set_info(format!("Removed grammar pack(s): {}", removed.join(", ")));
    }
    Ok(())
}

fn resolve_pack_names(names: &[&str]) -> Result<Vec<&'static str>, String> {
    let mut out = Vec::with_capacity(names.len());
    for &name in names {
        let spec = registry::find(name).ok_or_else(|| format!("Unknown grammar `{name}`"))?;
        if !out.contains(&spec.name) {
            out.push(spec.name);
        }
    }
    Ok(out)
}

fn current_buffer_pack(editor: &Editor) -> Result<&'static str, String> {
    let doc = editor.current().1;
    let lang = if doc.help.is_some() {
        Some("markdown")
    } else {
        doc.path.as_deref().and_then(|p| {
            let first = doc.text.line(0).to_string();
            language_for(p, first.trim_end_matches('\n'))
        })
    };
    let lang = lang.ok_or("Current buffer has no known language")?;
    registry::pack_name_for_id(lang).ok_or_else(|| format!("No grammar in catalog for `{lang}`"))
}
