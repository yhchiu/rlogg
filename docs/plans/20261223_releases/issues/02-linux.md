# Linux archive, deb and rpm

Status: done

Build with an old glibc (ADR 4) and make the three files from the same program.

Tests: install the packages with `apt` and `dnf` on the oldest and newest distributions, start rlogg, and remove them.
The end-to-end test runs with the packaged program.
