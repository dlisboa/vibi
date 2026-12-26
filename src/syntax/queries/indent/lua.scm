; Indent for Lua. Written for vibi; see `syntax::indent`.
[
  (arguments) (assignment_statement) (binary_expression) (do_statement)
  (else_statement) (elseif_statement) (for_statement) (function_declaration)
  (function_definition) (if_statement) (parameters)
  (parenthesized_expression) (repeat_statement) (table_constructor)
  (while_statement)
] @indent

["}" ")" "]" "end" "else" "elseif" "until"] @outdent

(string) @keep
(comment) @shift
