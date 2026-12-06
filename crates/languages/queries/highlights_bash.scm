; Shell scripts and `.env` files. The query bundled with tree-sitter-bash
; captures expansions as `@embedded` and numbers as `@number`, which have no
; color here, and leaves an unquoted value (`KEY=value`, the usual `.env`
; line) plain. Here an assigned name is a property (as in properties and
; YAML), its unquoted value a string, and expansions and numbers constants.
; A pattern later in the file wins for the same node.

[
  (string)
  (raw_string)
  (ansi_c_string)
  (heredoc_body)
  (heredoc_start)
] @string

(variable_assignment value: (word) @string)
(variable_assignment value: (concatenation (word) @string))

(command_name) @function
(function_definition name: (word) @function)

(variable_name) @property

[
  (simple_expansion)
  (expansion)
  (command_substitution)
  (process_substitution)
  (file_descriptor)
  (number)
] @constant

(
  (command argument: (word) @constant)
  (#match? @constant "^-")
)

[
  "case"
  "declare"
  "do"
  "done"
  "elif"
  "else"
  "esac"
  "export"
  "fi"
  "for"
  "function"
  "if"
  "in"
  "local"
  "readonly"
  "select"
  "then"
  "typeset"
  "unset"
  "until"
  "while"
] @keyword

[
  "&&"
  "||"
  "|"
  ">"
  ">>"
  "<"
  "="
] @operator

(comment) @comment
