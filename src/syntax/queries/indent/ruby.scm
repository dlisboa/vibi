; Indent for Ruby. Written for vibi; see `syntax::indent`.
[
  (argument_list) (array) (assignment) (begin) (binary) (block) (call)
  (case) (case_match) (class) (do_block) (else) (elsif) (ensure) (for)
  (hash) (if) (in_clause) (method) (method_parameters) (module)
  (operator_assignment) (parenthesized_statements) (rescue)
  (singleton_class) (singleton_method) (unless) (until) (when) (while)
] @indent

["}" ")" "]" "end" "else" "elsif" "ensure" "rescue" "when"] @outdent
(in_clause "in" @outdent)

[(string) ] @keep
(heredoc_body) @verbatim
(comment) @shift
