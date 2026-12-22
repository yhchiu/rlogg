# Glossary

- **Document**: one opened log file, with its line index, encoding and active search.
- **Chunk**: a fixed 64 KiB span of the file. The unit of the line index.
- **Line index**: the number of newlines before each chunk. It does not store line offsets.
- **Block**: a run of 16 chunks (1 MiB). The unit of work handed to a search worker.
- **Query**: a compiled search: one pattern, or several joined with `and`, `or` and `not`.
- **Match set**: the compressed set of line numbers that a query matched.
- **Mark**: a line that the user flagged by hand.
- **Main view**: the pane that shows every line of the document.
- **Filtered view**: the pane that shows only matches, only marks, or both.
- **Overview**: the strip beside the main view that shows where matches and marks lie in the file.
- **Quick find**: jumping between occurrences of a text without building a match set.
- **Highlighter**: a pattern with a foreground and background colour, applied to visible lines.
- **Follow**: keep the view at the end of the file while it grows.
- **Reset**: the file was truncated, replaced or rewritten, so the index is rebuilt from the start.
