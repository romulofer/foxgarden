; JSON's highlight query. The bundled one in tree-sitter-json captures a key
; as `@string.special.key` and then every string as `@string`; this editor
; keeps the last capture of a range (`highlight_spans`), so keys would come
; out as plain strings. Here strings come first and keys last, as
; `@property`, the color YAML and properties keys get. Numbers and the three
; literals are `@constant`: `Scope` has no number color of its own.

(string) @string

(pair
  key: (string) @property)

[
  (number)
  (true)
  (false)
  (null)
] @constant

(comment) @comment
