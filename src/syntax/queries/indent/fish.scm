; Indent for Fish. Written for vibi; see `syntax::indent`.
[
  (begin_statement) (case_clause) (else_clause) (else_if_clause)
  (for_statement) (function_definition) (if_statement) (switch_statement)
  (while_statement)
] @indent

["end" "else"] @outdent

[(double_quote_string) (single_quote_string)] @keep
(comment) @shift
