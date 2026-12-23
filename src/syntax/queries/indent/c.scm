; Indent for C. Written for vibi; see `syntax::indent`.
[
  (argument_list) (assignment_expression)
  (case_statement) (compound_statement) (conditional_expression)
  (declaration_list) (enumerator_list) (field_declaration_list)
  (field_expression) (init_declarator) (initializer_list) (parameter_list)
  (parenthesized_expression)
] @indent

; A statement without braces.
[(do_statement) (else_clause) (for_statement) (if_statement) (while_statement)] @indent

(function_definition body: (compound_statement) @indent.body)
(if_statement consequence: (compound_statement) @indent.body)
(else_clause (compound_statement) @indent.body)
(for_statement body: (compound_statement) @indent.body)
(while_statement body: (compound_statement) @indent.body)
(switch_statement body: (compound_statement) @indent.body)

(binary_expression) @indent.operand

["}" ")" "]" "else"] @outdent
(if_statement consequence: (compound_statement "{" @outdent))
(else_clause (compound_statement "{" @outdent))
(for_statement body: (compound_statement "{" @outdent))
(while_statement body: (compound_statement "{" @outdent))

(string_literal) @keep
; A preprocessor line has its own column.
["#define" "#elif" "#else" "#endif" "#if" "#ifdef" "#ifndef" "#include"] @verbatim
(preproc_directive) @verbatim
[(preproc_def) (preproc_function_def)] @verbatim
(comment) @shift
