# 2. Index newline counts per chunk instead of line offsets

Status: accepted, 2026-12-22

## Context

A viewer has to turn a line number into a file offset. Storing one offset per line costs memory in
proportion to the number of lines, even when the offsets are compressed.

## Decision

Split the file into 64 KiB chunks and store, for each chunk, how many newlines come before it: 8 bytes
per 64 KiB of log. To find a line, binary search for its chunk, read that chunk and scan it.

## Consequences

- The index of a 100 GB file takes about 12 MB, whatever the line length is.
- Building the index only counts bytes, which is vectorized. Reading the file is the bottleneck.
- A lookup reads and scans at most one chunk. A screen of unrelated lines reads a few megabytes from the
  operating system's cache at worst.
- Search workers know the number of the first line of any block without scanning what comes before it, so
  they run independently.
- The length of the longest line is unknown. The horizontal scroll range grows as longer lines are shown.
- Files are read with positioned reads, not memory maps. A map would count towards the working set, block
  truncation on Windows, and crash the process if the file shrinks.
