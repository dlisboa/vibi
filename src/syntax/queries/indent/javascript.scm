; Indent for JavaScript and TypeScript. Written for vibi; see
; `syntax::indent`.
[
  (arguments) (array) (array_pattern) (assignment_expression)
  (augmented_assignment_expression) (class_body)
  (export_clause) (formal_parameters) (member_expression) (named_imports)
  (object) (object_pattern) (pair) (parenthesized_expression)
  (statement_block) (switch_body) (switch_case) (switch_default)
  (ternary_expression) (variable_declarator)
] @indent

(if_statement consequence: (statement_block) @indent.body)
(else_clause (statement_block) @indent.body)
(switch_statement body: (switch_body) @indent.body)
(for_statement body: (statement_block) @indent.body)
(for_in_statement body: (statement_block) @indent.body)
(while_statement body: (statement_block) @indent.body)
(function_declaration body: (statement_block) @indent.body)
(function_expression body: (statement_block) @indent.body)
(method_definition body: (statement_block) @indent.body)
(arrow_function body: (statement_block) @indent.body)
(class_declaration body: (class_body) @indent.body)

; A statement without braces.
(if_statement) @indent
(else_clause) @indent
(for_statement) @indent
(while_statement) @indent

(binary_expression) @indent.operand

["}" ")" "]" "else"] @outdent
(if_statement consequence: (statement_block "{" @outdent))

[(string) (template_string)] @keep
(comment) @shift
