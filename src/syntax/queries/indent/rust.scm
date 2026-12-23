; Indent for Rust. Written for vibi; see `syntax::indent`.
[
  (arguments) (array_expression) (array_type) (assignment_expression)
  (binary_expression) (block) (compound_assignment_expr) (declaration_list)
  (enum_variant_list) (field_declaration_list) (field_expression)
  (field_initializer_list) (let_declaration) (match_arm) (match_block)
  (ordered_field_declaration_list) (parameters) (parenthesized_expression)
  (struct_pattern) (token_tree) (tuple_expression) (tuple_pattern)
  (tuple_type) (type_arguments) (type_parameters) (use_list) (where_clause)
] @indent

(function_item body: (block) @indent.body)
(if_expression consequence: (block) @indent.body)
(else_clause (block) @indent.body)
(for_expression body: (block) @indent.body)
(while_expression body: (block) @indent.body)
(loop_expression body: (block) @indent.body)
(closure_expression body: (block) @indent.body)
(match_arm value: (block) @indent.body)
(match_expression body: (match_block) @indent.body)
(impl_item body: (declaration_list) @indent.body)
(trait_item body: (declaration_list) @indent.body)
(mod_item body: (declaration_list) @indent.body)
(struct_item body: (field_declaration_list) @indent.body)
(enum_item body: (enum_variant_list) @indent.body)

["}" ")" "]"] @outdent
(type_arguments ">" @outdent)
(type_parameters ">" @outdent)

[(string_literal) (raw_string_literal)] @keep
(block_comment) @shift
