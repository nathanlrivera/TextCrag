; Comments

(comment) @comment

; Strings & Templates

(string_lit) @string
(quoted_template_start) @string
(quoted_template_end) @string
(template_literal) @string
(heredoc_start) @string
(heredoc_identifier) @string

[
  (template_interpolation_start)
  (template_interpolation_end)
  (template_directive_start)
  (template_directive_end)
  (strip_marker)
] @punctuation.special

; Literals

(numeric_lit) @number
(bool_lit) @boolean
(null_lit) @boolean

; Identifiers, Blocks, Attributes & Calls

(variable_expr (identifier) @variable)
(block . (identifier) @keyword)
(attribute (identifier) @property)
(get_attr (identifier) @property)
(object_elem key: (expression (variable_expr (identifier) @property)))
(function_call (identifier) @function.call)

; Control Keywords

[
  "if"
  "else"
  "endif"
  "for"
  "endfor"
  "in"
] @keyword.control

; Operators & Punctuation

[
  "="
  ":"
  "?"
  "=>"
  "+"
  "-"
  "*"
  "/"
  "%"
  "=="
  "!="
  "<"
  "<="
  ">"
  ">="
  "&&"
  "||"
  "!"
] @operator

[
  "("
  ")"
  "["
  "]"
  "{"
  "}"
] @punctuation.bracket

[
  ","
  "."
  (ellipsis)
] @punctuation.delimiter
