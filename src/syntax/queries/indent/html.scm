; Indent for HTML. Written for vibi; see `syntax::indent`.
[(element) (script_element) (style_element) (start_tag) (self_closing_tag)] @indent

(end_tag) @outdent
(start_tag ">" @outdent)
(self_closing_tag "/>" @outdent)

((element (start_tag (tag_name) @_name)) @keep
  (#any-of? @_name "pre" "textarea"))
(quoted_attribute_value) @keep
[(raw_text) (comment)] @shift
