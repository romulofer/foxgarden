; Markdown's blocks. The query bundled with the grammar uses capture names of
; another editor's; these are the scopes there is a color for. What is inside a
; paragraph is another grammar's (`highlights_markdown_inline.scm`).

(atx_heading) @keyword
(setext_heading) @keyword

(fenced_code_block_delimiter) @operator
(info_string) @label
(indented_code_block) @string
(code_fence_content) @string

[
  (list_marker_plus)
  (list_marker_minus)
  (list_marker_star)
  (list_marker_dot)
  (list_marker_parenthesis)
  (task_list_marker_checked)
  (task_list_marker_unchecked)
  (thematic_break)
  (pipe_table_delimiter_row)
] @operator

(block_quote_marker) @comment

(pipe_table_header) @type

(link_label) @function
(link_destination) @string
(link_title) @string
