; TOML's highlight query. The one bundled with tree-sitter-toml-ng captures
; a whole `pair` (key, `=` and value) as `@property`, which would paint every
; value in the key's color, and every `bare_key` as `@type`. Here table
; headers are types, keys are properties (the color YAML and properties keys
; get), values keep their own colors, and numbers and booleans are
; `@constant`: `Scope` has no number color of its own.

(string) @string

[
  (offset_date_time)
  (local_date_time)
  (local_date)
  (local_time)
] @string

[
  (integer)
  (float)
  (boolean)
] @constant

(comment) @comment

(table [(bare_key) (quoted_key)] @type)
(table (dotted_key [(bare_key) (quoted_key)] @type))
(table_array_element [(bare_key) (quoted_key)] @type)
(table_array_element (dotted_key [(bare_key) (quoted_key)] @type))

(pair [(bare_key) (quoted_key)] @property)
(pair (dotted_key [(bare_key) (quoted_key)] @property))
