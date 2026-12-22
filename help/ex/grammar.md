---
tags: :grammar :gram :grammars
---
# :grammar

    :gram[mar] [list]
    :gram[mar] install [NAME ... | all]
    :gram[mar] remove <NAME ... | all>

Manage runtime tree-sitter grammar packs. Packs live in
`~/Library/Application Support/vibi/grammars/` (or `VIBI_GRAMMARS_DIR`).

`:grammar` or `:grammar list` shows each grammar in the catalog and
whether it is `built-in`, `installed` or `not installed`.

`:grammar install` builds the grammar for the current buffer in the
background and applies syntax colors when it finishes. Give one or more
grammar names, or `all` to build every grammar in the catalog.

`:grammar remove` deletes the named pack folders (or `all`).

See also: |--health| |vibi|
