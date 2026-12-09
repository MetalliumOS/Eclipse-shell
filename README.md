# Eclipse-shell

[![CI](https://github.com/MetalliumOS/Eclipse-shell/actions/workflows/ci.yml/badge.svg)](https://github.com/MetalliumOS/Eclipse-shell/actions/workflows/ci.yml)

> Part of [Metallium-OS](https://github.com/MetalliumOS). To build the whole system from one clone: `git clone --recursive https://github.com/MetalliumOS/Metallium-OS`.

The Metro-style desktop shell for [Metallium-OS](https://github.com/MetalliumOS/Metallium-kernel): a status bar with the time, a start screen of tiles and a list of every program, swiped with a finger or dragged with a mouse (Tab flips pages for testing), and an action center that comes down from the status bar with tiles for the session's actions (Switch user, Log out, Shut down, Boot loader) and Settings; the screen scales from phones to monitors.
It uses [Eclipse-ui](https://github.com/MetalliumOS/Eclipse-ui), which must sit next to this repository (`../Eclipse-ui`).

## Screenshots

Captured from QEMU `virt` at 1024×768, on the system as it boots today.

<table>
<tr><td align="center"><img src="docs/images/home.png" width="300"><br><sub>Start screen</sub></td><td align="center"><img src="docs/images/dropdown.png" width="300"><br><sub>Status bar dropdown</sub></td><td align="center"><img src="docs/images/programs.png" width="300"><br><sub>Program list</sub></td></tr>
<tr><td align="center"><img src="docs/images/settings.png" width="300"><br><sub>Settings</sub></td><td align="center"><img src="docs/images/personalise-pink.png" width="300"><br><sub>Personalise: accent colour</sub></td><td align="center"><img src="docs/images/personalise-light.png" width="300"><br><sub>Light theme</sub></td></tr>
<tr><td align="center"><img src="docs/images/files.png" width="300"><br><sub>Files</sub></td><td align="center"><img src="docs/images/terminal.png" width="300"><br><sub>Terminal</sub></td><td align="center"><img src="docs/images/recents.png" width="300"><br><sub>Recents</sub></td></tr>
<tr><td align="center"><img src="docs/images/dropdown-light.png" width="300"><br><sub>Dropdown, light theme</sub></td><td align="center"><img src="docs/images/welcome.png" width="300"><br><sub>Welcome</sub></td><td align="center"><img src="docs/images/keyboard-light.png" width="300"><br><sub>On-screen keyboard, light theme</sub></td></tr>
</table>

| Crate | What it is |
|---|---|
| `shell-core` | The start screen and program list (panorama of two pages, tiles, gestures, taps) and the status bar with its action center (`center`). No system calls; host-tested |
| `shell-wm` | The page policy: every program is a full-screen page; the start screen is home; the page stack. Tested on the compositor's simulator |
| `eclipse-server` | The compositor (forked from an earlier window manager's): sessions, windows, buffers, the configure handshake, input routing, rendering |
| `eclipse-os` | The compositor on Metallium-OS system calls, the screen task's loop, starting programs through the program manager |
| `metallium-desktop-boot` | The desktop contract (`docs/DESKTOP-INTERFACE.md` in Metallium-OS) |
| `os/` | Programs: `welcome` (a first page), `settings` (device name, accent colour, About: kept in its own data directory, applied system-wide at login by its background ability `settingsd` and on every change through the compositor's SETTING events) and `terminal` (a full-screen command page: `ls`, `cat`, `cd`, `mkdir`, `rm`, ...; `permission = display` + `files`) |

**Pages.** A program with `permission = display` opens a window with `eclipse-client`; the shell makes it fill the screen. Windows stack; the top one is shown. Home key, the Super key or a swipe up from the bottom edge goes home (pages keep running; a page slides up and fades in, and fades out when it goes home); Back (Esc) asks the top page to close; a tile whose program already has a page brings it back. Dialogs open centred over their page.

```sh
cargo test
cd ../Metallium-kernel && make run-window DESKTOP=../Eclipse-shell GREETER=../Metallium-greeter
```

Not done yet: live tiles (the tiles are plain colour tiles), an app bar, dual-screen pages.

## Licence

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.
