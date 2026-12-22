# 1. Use FLTK for the GUI

Status: accepted, 2026-12-22

## Context

The app must run on Linux, macOS and Windows, including Windows Server 2012 (NT 6.2).
Servers are often used over RDP and have no GPU driver, so only OpenGL 1.1 is available there.
Idle CPU use and memory use must stay low.

## Decision

Use FLTK 1.4 through the `fltk` crate, statically linked.

- It draws through GDI on Windows, so it needs no GPU, OpenGL or Direct3D and works well over RDP.
- It repaints only damaged widgets, and the event loop blocks while nothing happens.
- It provides native file dialogs, menus, clipboard and input methods.
- The result is one executable of a few megabytes.

## Alternatives

- **egui, iced, gpui**: their default renderers need OpenGL 2+, Direct3D 11+ or Vulkan. Their software
  renderers repaint whole frames, which costs CPU time while scrolling.
- **Slint**: has a partial software renderer, but its licence choices are more restrictive.
- **Qt**: Qt 6 does not support Windows Server 2012, and it adds tens of megabytes of libraries.

## Consequences

The log view is a custom widget that we draw ourselves. Building needs a C++ compiler and CMake.
