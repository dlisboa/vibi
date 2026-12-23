# ADR 0018: Embedded languages with tree-sitter injections

## Context

A file can hold several languages: CSS and JavaScript in HTML, code in a Markdown fence, shell
text in a Dockerfile. vibi parsed each buffer with one grammar. Markdown had a second layer for its
inline text, written for that one case.

## Decision

- `Syntax` keeps a list of layers. Each grammar's **injections query** finds the regions of other
  languages, and each region gets its own tree with `Parser::set_included_ranges`. The search
  repeats in the child layers, to a depth of 4.
- Use the injections queries that the grammar crates ship, for HTML, Markdown, JavaScript (also for
  TypeScript and TSX) and Dockerfile. Do not use the Rust and Lua ones: they add a layer for each
  macro body.
- The Markdown inline grammar is one more injected layer. `inline.rs` is gone.
- Child layers are reused by (grammar, start byte). Only a region that an edit touches parses
  again.
- A text over 512 KB gets no child layers.

Rejected: a hard-coded second layer for each host (HTML script and style, Markdown fences). Each
new host would be new code, and it does not nest.

## Consequences

- A new host language needs only an injections query.
- Each edit runs the injections query on the whole tree of the hosts.
- The Markdown inline layer is now one tree for each paragraph, not one tree for all of them.
- The indent queries (ADR [0017](0017-tree-sitter-indent.md)) run on the deepest layer of each
  line. In HTML this changes `=` in `<script>`: its lines indent as JavaScript.
- No new crates.
