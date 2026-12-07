; Identifiers

(identifier) @variable

((identifier) @boolean
 (#any-of? @boolean "true" "false" "null"))

((identifier) @constant
 (#match? @constant "^[A-Z][A-Z0-9_]+$"))

; Types & Declarations

(user_type (identifier) @type)
(type_alias type: (identifier) @type)
(type_parameter (identifier) @type)

(class_declaration name: (identifier) @constructor)
(object_declaration name: (identifier) @constructor)
(companion_object name: (identifier) @constructor)

; Functions, Calls & Properties

(navigation_expression (identifier) @property .)
(function_declaration name: (identifier) @function)
(call_expression . (identifier) @function.call)
(call_expression (navigation_expression (identifier) @function.method .))

; Parameters, Annotations, Labels

(parameter (identifier) @variable.parameter)
(class_parameter (identifier) @variable.parameter)
(annotation) @attribute
(file_annotation) @attribute
(label) @label

; Literals

(number_literal) @number
(float_literal) @number

(string_literal) @string
(multiline_string_literal) @string
(character_literal) @string
(escape_sequence) @string.escape

(interpolation "$" @punctuation.special)
(interpolation
  "${" @punctuation.special
  "}" @punctuation.special)

; Comments & Shebang

(line_comment) @comment
(block_comment) @comment
(shebang) @preproc

; Keywords

[
  "if"
  "else"
  "when"
  "for"
  "while"
  "do"
  "return"
  "return@"
  "throw"
  "try"
  "catch"
  "finally"
] @keyword.control

((identifier) @keyword.control
 (#any-of? @keyword.control "break" "continue"))

[
  "abstract"
  "actual"
  "annotation"
  "as"
  "as?"
  "by"
  "class"
  "companion"
  "const"
  "constructor"
  "crossinline"
  "data"
  "dynamic"
  "enum"
  "expect"
  "external"
  "final"
  "fun"
  "get"
  "import"
  "in"
  "infix"
  "init"
  "inline"
  "inner"
  "interface"
  "internal"
  "is"
  "lateinit"
  "noinline"
  "object"
  "open"
  "operator"
  "out"
  "override"
  "package"
  "private"
  "protected"
  "public"
  "sealed"
  "set"
  "super"
  "suspend"
  "tailrec"
  "this"
  "typealias"
  "val"
  "value"
  "var"
  "vararg"
  "where"
] @keyword

; Operators & Punctuation

[
  "+"
  "-"
  "*"
  "/"
  "%"
  "="
  "+="
  "-="
  "*="
  "/="
  "%="
  "=="
  "!="
  "==="
  "!=="
  "<"
  "<="
  ">"
  ">="
  "&&"
  "||"
  "!"
  "!!"
  "++"
  "--"
  ".."
  "..<"
  "?:"
  "?."
  "::"
  "->"
  "!in"
  "!is"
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
  ":"
  ";"
] @punctuation.delimiter
