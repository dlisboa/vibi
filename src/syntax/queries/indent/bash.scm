; Indent for shell scripts. Written for vibi; see `syntax::indent`.
[
  (array) (c_style_for_statement) (case_item) (case_statement)
  (command_substitution) (compound_statement) (do_group) (elif_clause)
  (else_clause) (for_statement) (if_statement) (list) (pipeline) (subshell)
  (while_statement)
] @indent

["}" ")" "then" "do" "done" "fi" "else" "elif" "esac"] @outdent

[(string) (raw_string) ] @keep
(heredoc_body) @verbatim
(comment) @shift
