# 3. Build Windows releases for the win7 target

Status: accepted, 2026-12-22

## Context

Since Rust 1.78, `x86_64-pc-windows-*` requires Windows 10. The standard library may use newer system
functions at any time, and a missing import stops the program from starting.

## Decision

Build Windows releases for `x86_64-win7-windows-gnu`, whose standard library keeps support for Windows 7
and later. It is a tier 3 target, so the standard library is built from source with `-Zbuild-std` on a
pinned stable compiler and `RUSTC_BOOTSTRAP=1`. The C and C++ runtimes are linked statically.

A script compares every import of the finished executable with the functions that Windows Server 2012
exports, and the build fails if one is missing.

## Alternatives

- **Pin Rust 1.77**: officially supports Windows 7, but gets no fixes and blocks dependency updates.
- **Use the normal target**: starts on Windows Server 2012 only as long as nobody uses a newer function.
