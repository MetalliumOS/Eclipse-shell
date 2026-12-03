# Provenance

- `crates/eclipse-server` (the compositor: sessions, windows, double buffers, the configure handshake, input routing, rendering) is forked from GlieseWM's `gliese-server`
  (same author, Apache-2.0 OR MIT), with `Rect` taken from `gliese-layout`. Changes: the policy's `paint_background` hook (the start screen), `launch_result`, and programs
  the policy asks for (`Exec`) are handed to the system loop instead of a desktop-role program.
- `crates/eclipse-os` is GlieseWM's `gliese-os` host and loop, with starting programs through the program manager added.
- `crates/shell-core` (start screen, app list, gestures) and `crates/shell-wm` (the page policy) are new.
- No tiling, no `gliese.conf`: GlieseWM's layouts, config and terminal are not used.
- Nothing here is taken from Microsoft or from any GPL project. The Metro look is an inspiration, not a copy: no Microsoft assets, fonts or code.
