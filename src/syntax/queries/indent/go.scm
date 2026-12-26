; Indent for Go. Written for vibi; see `syntax::indent`.
[
  (argument_list) (assignment_statement) (block)
  (communication_case) (default_case) (expression_case)
  (expression_switch_statement) (field_declaration_list) (import_spec_list)
  (interface_type) (literal_value) (parameter_list) (parenthesized_expression)
  (select_statement) (short_var_declaration) (type_case)
  (type_switch_statement) (var_spec_list)
] @indent

(function_declaration body: (block) @indent.body)
(method_declaration body: (block) @indent.body)
(func_literal body: (block) @indent.body)
(if_statement consequence: (block) @indent.body)
(if_statement alternative: (block) @indent.body)
(for_statement body: (block) @indent.body)

; `const (`, `var (` and `type (` have no list node.
(const_declaration "(") @indent
(type_declaration "(") @indent

(binary_expression) @indent.operand

["}" ")" "]" "case" "default"] @outdent

(raw_string_literal) @keep
(comment) @shift
