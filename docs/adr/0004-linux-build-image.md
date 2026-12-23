# 4. Build Linux releases with the libraries of Ubuntu 18.04

Status: accepted, 2026-12-23

## Context

A program that is linked on a new distribution needs its version of glibc, and does not start on an older one.
rlogg also links to X11, Cairo and Pango, which have to match glibc.

## Decision

Build Linux releases in a container with Ubuntu 18.04, which has glibc 2.27. The Rust compiler and the crates come
from the host, so the container needs no network and the versions are the same as for the other systems. Only CMake
is newer than in Ubuntu 18.04, because FLTK asks for it.

The archive, the deb and the rpm contain the same program. A test installs the packages with `apt` and `dnf` on old
and new distributions and runs the end-to-end test there.

## Alternatives

- **Zig as the linker**: can target an old glibc, but not the libraries that come with it.
- **Static linking with musl**: X11 and Pango load further libraries from the system at run time.
- **AppImage or Flatpak**: contain all libraries, which makes the download many times larger.
