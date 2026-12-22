# Fast log explorer

## Goal

A cross-platform log explorer in the spirit of [klogg](https://github.com/variar/klogg) that opens files of
tens of gigabytes while using little CPU time and memory. Windows builds run on Windows Server 2012.

## Requirements

1. Show the first lines at once, while the file is still being indexed.
2. Memory use does not grow with the number of lines, except for the index (see ADR 2) and the match set.
3. No CPU use while idle, and background work runs at reduced priority.
4. Never block log rotation: on Windows the file is not held open while idle.
5. Search with regular expressions, plain text, boolean combinations and inverted matches. Results appear
   while the search runs.
6. Follow growing files and notice truncation and replacement.
7. Detect the text encoding: UTF-8, UTF-16 and common legacy encodings such as Big5, GB18030 and Shift_JIS.
8. Tabs, marks, highlighters, quick find, overview, go to line, saved searches, recent files and sessions.
9. Open gzip, bzip2, xz and zstd files.

## Limits

- Lines are displayed up to 64 KiB and searched up to 16 MiB. Copying and saving use the whole line.
- Not planned for this effort: zip and 7z archives, opening URLs, translations.

## Tasks

Each file in `issues/` is one commit-sized task.
