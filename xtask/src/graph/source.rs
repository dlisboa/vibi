//! Find the items of one Rust file with tree-sitter.
//!
//! LSIF says where each name is used and defined. It does not say what a name
//! is, or where a function body starts. The parse tree gives the exact byte
//! span of every function, type and `impl` header. With these spans, the
//! graph builders can say that a use is inside a struct field, inside a
//! signature or inside a body.

use std::ops::Range;

use tree_sitter::{Node, Parser};

use super::lsif::Pos;

/// What an [`Item`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A function, a method, or a method declaration in a trait.
    Fn,
    /// A struct.
    Struct,
    /// An enum.
    Enum,
    /// A union.
    Union,
    /// A trait.
    Trait,
    /// A type alias.
    Alias,
}

impl Kind {
    /// True for every kind except functions.
    pub fn is_type(self) -> bool {
        self != Kind::Fn
    }

    /// The name of the kind, as Rust writes it.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Fn => "fn",
            Kind::Struct => "struct",
            Kind::Enum => "enum",
            Kind::Union => "union",
            Kind::Trait => "trait",
            Kind::Alias => "type",
        }
    }
}

/// The place where a function is declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// A free function, or a function inside a function.
    None,
    /// A method in `Source::impls[n]`.
    Impl(usize),
    /// A method in the trait `Source::items[n]`.
    Trait(usize),
}

/// Where a position is inside a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// The parameter list.
    Params,
    /// The return type.
    Return,
    /// The body.
    Body,
    /// The rest: the generics, the `where` clause.
    Other,
}

/// A function or a type definition.
#[derive(Clone, Debug)]
pub struct Item {
    /// The kind of item.
    pub kind: Kind,
    /// The name, as written.
    pub name: String,
    /// The bytes of the name.
    pub name_span: Range<usize>,
    /// The bytes of the whole item, without the attributes.
    pub full: Range<usize>,
    /// For a function: the bytes of the parameter list.
    pub params: Option<Range<usize>>,
    /// For a function: the bytes of the return type.
    pub ret: Option<Range<usize>>,
    /// For a function: the bytes of the body.
    pub body: Option<Range<usize>>,
    /// For a function: where it is declared.
    pub owner: Owner,
    /// The names of the inline `mod` blocks around the item.
    pub mods: Vec<String>,
    /// True if the item is inside test code.
    pub test: bool,
}

/// An `impl` block. Only the header matters.
#[derive(Clone, Debug)]
pub struct Impl {
    /// The bytes of the name of the self type.
    pub self_name: Option<Range<usize>>,
    /// The bytes of the name of the trait, in `impl Trait for Type`.
    pub trait_name: Option<Range<usize>>,
    /// True if the block is inside test code.
    pub test: bool,
}

/// A parsed file.
#[derive(Debug)]
pub struct Source {
    /// The text of the file.
    pub text: String,
    line_starts: Vec<usize>,
    /// All items, in source order. An item comes before the items inside it.
    pub items: Vec<Item>,
    /// All `impl` blocks, in source order.
    pub impls: Vec<Impl>,
    tests: Vec<Range<usize>>,
}

impl Source {
    /// Parse `text`. Fail if tree-sitter cannot start.
    pub fn parse(text: String) -> Result<Source, String> {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .map_err(|e| format!("tree-sitter: {e}"))?;
        let tree = parser
            .parse(&text, None)
            .ok_or("tree-sitter: parse failed")?;
        let mut line_starts = vec![0];
        line_starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        let mut source = Source {
            text,
            line_starts,
            items: Vec::new(),
            impls: Vec::new(),
            tests: Vec::new(),
        };
        let mut walker = Walker::default();
        walker.walk(tree.root_node(), &mut source, Owner::None);
        Ok(source)
    }

    /// The byte offset of an LSIF position.
    pub fn offset(&self, pos: Pos) -> usize {
        let Some(start) = self.line_starts.get(pos.line as usize) else {
            return self.text.len();
        };
        let mut units = 0;
        for (i, c) in self.text[*start..].char_indices() {
            if units >= pos.col || c == '\n' {
                return start + i;
            }
            units += u32::try_from(c.len_utf16()).unwrap_or(1);
        }
        self.text.len()
    }

    /// The line of a byte, counted from 1.
    pub fn line_of(&self, at: usize) -> usize {
        self.line_starts.partition_point(|start| *start <= at)
    }

    /// True if the byte is inside a `#[cfg(test)]` item or a `#[test]` function.
    pub fn in_test(&self, at: usize) -> bool {
        self.tests.iter().any(|t| t.contains(&at))
    }

    /// The innermost item that holds the byte.
    pub fn enclosing(&self, at: usize) -> Option<usize> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.full.contains(&at))
            .min_by_key(|(_, item)| item.full.len())
            .map(|(i, _)| i)
    }

    /// Where the byte is inside the function `item`.
    pub fn region(&self, item: usize, at: usize) -> Region {
        let item = &self.items[item];
        let within = |span: &Option<Range<usize>>| span.as_ref().is_some_and(|s| s.contains(&at));
        if within(&item.body) {
            Region::Body
        } else if within(&item.params) {
            Region::Params
        } else if within(&item.ret) {
            Region::Return
        } else {
            Region::Other
        }
    }
}

#[derive(Default)]
struct Walker {
    mods: Vec<String>,
}

impl Walker {
    /// Record the items of `node`. The test spans around a node are recorded
    /// before the node, so `Source::in_test` is right for each new item.
    fn walk(&mut self, node: Node, source: &mut Source, owner: Owner) {
        if matches!(
            node.kind(),
            "function_item" | "function_signature_item" | "mod_item" | "impl_item" | "trait_item"
        ) {
            mark_test(node, source);
        }
        match node.kind() {
            "mod_item" => {
                let name = field_text(node, "name", &source.text);
                self.mods.push(name);
                self.walk_children(node, source, owner);
                self.mods.pop();
            }
            "impl_item" => {
                let index = source.impls.len();
                let self_name = node.child_by_field_name("type").and_then(type_name);
                source.impls.push(Impl {
                    test: self_name.as_ref().is_some_and(|n| source.in_test(n.start)),
                    self_name,
                    trait_name: node.child_by_field_name("trait").and_then(type_name),
                });
                self.walk_children(node, source, Owner::Impl(index));
            }
            "trait_item" => {
                let index = self.add(node, Kind::Trait, source, Owner::None);
                self.walk_children(node, source, Owner::Trait(index));
            }
            "function_item" | "function_signature_item" => {
                self.add(node, Kind::Fn, source, owner);
                self.walk_children(node, source, Owner::None);
            }
            "struct_item" => {
                self.add(node, Kind::Struct, source, Owner::None);
            }
            "enum_item" => {
                self.add(node, Kind::Enum, source, Owner::None);
            }
            "union_item" => {
                self.add(node, Kind::Union, source, Owner::None);
            }
            "type_item" => {
                self.add(node, Kind::Alias, source, Owner::None);
            }
            _ => self.walk_children(node, source, owner),
        }
    }

    fn walk_children(&mut self, node: Node, source: &mut Source, owner: Owner) {
        let mut cursor = node.walk();
        let children: Vec<Node> = node.children(&mut cursor).collect();
        for child in children {
            self.walk(child, source, owner);
        }
    }

    /// Record an item. Return its index.
    fn add(&self, node: Node, kind: Kind, source: &mut Source, owner: Owner) -> usize {
        let name = node.child_by_field_name("name");
        let span = |field: &str| node.child_by_field_name(field).map(|n| n.byte_range());
        source.items.push(Item {
            kind,
            name: name.map(|n| text_of(n, &source.text)).unwrap_or_default(),
            name_span: name.map_or(0..0, |n| n.byte_range()),
            full: node.byte_range(),
            params: span("parameters"),
            ret: span("return_type"),
            body: span("body"),
            owner,
            mods: self.mods.clone(),
            test: source.in_test(node.start_byte()),
        });
        source.items.len() - 1
    }
}

/// Record the span of `node` as test code if an attribute above it says so.
fn mark_test(node: Node, source: &mut Source) {
    let mut sibling = node.prev_sibling();
    while let Some(s) = sibling {
        match s.kind() {
            "attribute_item" => {
                let attr = text_of(s, &source.text);
                let compact: String = attr.chars().filter(|c| !c.is_whitespace()).collect();
                if compact.contains("cfg(test)") || compact == "#[test]" {
                    source.tests.push(node.byte_range());
                    return;
                }
            }
            "line_comment" | "block_comment" => {}
            _ => return,
        }
        sibling = s.prev_sibling();
    }
}

/// The bytes of the type name in a type expression such as `Vec<Foo>`,
/// `&mut Foo` or `a::Foo`.
fn type_name(node: Node) -> Option<Range<usize>> {
    match node.kind() {
        "type_identifier" => Some(node.byte_range()),
        "generic_type" | "reference_type" | "pointer_type" => {
            type_name(node.child_by_field_name("type")?)
        }
        "scoped_type_identifier" => type_name(node.child_by_field_name("name")?),
        _ => None,
    }
}

fn text_of(node: Node, text: &str) -> String {
    text.get(node.byte_range()).unwrap_or("").to_string()
}

fn field_text(node: Node, field: &str, text: &str) -> String {
    node.child_by_field_name(field)
        .map(|n| text_of(n, text))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
pub struct Editor { buf: Buffer, n: usize }
pub trait Draw { fn draw(&self, out: &mut Out) -> Cell; }
impl Draw for Editor {
    fn draw(&self, out: &mut Out) -> Cell { helper(out) }
}
fn helper(out: &mut Out) -> Cell where Cell: Copy { todo!() }
mod inner {
    pub enum Mode { A, B }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn it_works() {}
}
"#;

    fn parse(text: &str) -> Source {
        Source::parse(text.to_string()).expect("parser starts")
    }

    fn find<'a>(source: &'a Source, name: &str) -> &'a Item {
        source.items.iter().find(|i| i.name == name).expect("item")
    }

    #[test]
    fn finds_types_and_functions() {
        let source = parse(SAMPLE);
        assert_eq!(find(&source, "Editor").kind, Kind::Struct);
        assert_eq!(find(&source, "Draw").kind, Kind::Trait);
        assert_eq!(find(&source, "helper").kind, Kind::Fn);
        assert_eq!(find(&source, "Mode").kind, Kind::Enum);
        assert_eq!(find(&source, "Mode").mods, vec!["inner"]);
    }

    #[test]
    fn methods_know_their_owner() {
        let source = parse(SAMPLE);
        let draws: Vec<&Item> = source.items.iter().filter(|i| i.name == "draw").collect();
        assert_eq!(draws.len(), 2);
        assert!(matches!(draws[0].owner, Owner::Trait(_)));
        let Owner::Impl(n) = draws[1].owner else {
            panic!("expected an impl owner");
        };
        let block = &source.impls[n];
        let name = block.self_name.clone().expect("self type");
        assert_eq!(&source.text[name], "Editor");
        let tr = block.trait_name.clone().expect("trait");
        assert_eq!(&source.text[tr], "Draw");
    }

    #[test]
    fn marks_test_code() {
        let source = parse(SAMPLE);
        assert!(find(&source, "it_works").test);
        assert!(!find(&source, "helper").test);
        let at = source.text.find("it_works").expect("present");
        assert!(source.in_test(at));
    }

    #[test]
    fn classifies_regions_of_a_function() {
        let source = parse(SAMPLE);
        let index = source
            .items
            .iter()
            .position(|i| i.name == "helper")
            .expect("item");
        let at = |needle: &str| {
            let start = source.items[index].full.start;
            start + source.text[start..].find(needle).expect("present")
        };
        assert_eq!(source.region(index, at("&mut Out")), Region::Params);
        assert_eq!(source.region(index, at("Cell where")), Region::Return);
        assert_eq!(source.region(index, at("Cell: Copy")), Region::Other);
        assert_eq!(source.region(index, at("todo")), Region::Body);
    }

    #[test]
    fn enclosing_is_the_innermost_item() {
        let source = parse(SAMPLE);
        let at = source.text.find("buf: Buffer").expect("present");
        let item = source.enclosing(at).expect("inside a struct");
        assert_eq!(source.items[item].name, "Editor");
        assert_eq!(
            source.enclosing(source.text.find("use super").expect("present")),
            None
        );
    }

    #[test]
    fn offsets_count_utf16_units() {
        let source = parse("const A: &str = \"\u{1F600}x\";\nfn f() {}\n");
        // The emoji is 2 UTF-16 units and 4 bytes.
        let col = 17 + 2 + 1;
        let offset = source.offset(Pos { line: 0, col });
        assert_eq!(&source.text[offset..=offset], "\"");
        let offset = source.offset(Pos { line: 1, col: 3 });
        assert_eq!(&source.text[offset..offset + 1], "f");
    }
}
