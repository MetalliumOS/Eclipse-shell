# eclipse-shell

The Metro-style desktop shell for [Metallium-OS](https://github.com/anthonydarkoonx/metallium-os): a status bar with the time, a start screen of tiles and a list of every program, swiped with a finger or dragged with a mouse (Tab flips pages for testing), and an action center that comes down from the status bar with tiles for the session's actions (Switch user, Log out, Shut down, Boot loader) and Settings; the screen scales from phones to monitors.
It uses [eclipse-ui](https://github.com/anthonydarkoonx/eclipse-ui), which must sit next to this repository (`../eclipse-ui`).

| Crate | What it is |
|---|---|
| `shell-core` | The start screen and program list (panorama of two pages, tiles, gestures, taps) and the status bar with its action center (`center`). No system calls; host-tested |
| `shell-wm` | The page policy: every program is a full-screen page; the start screen is home; the page stack. Tested on the compositor's simulator |
| `eclipse-server` | The compositor (forked from GlieseWM's): sessions, windows, buffers, the configure handshake, input routing, rendering |
| `eclipse-os` | The compositor on Metallium-OS system calls, the screen task's loop, starting programs through the program manager |
| `metallium-desktop-boot` | The desktop contract (`docs/DESKTOP-INTERFACE.md` in Metallium-OS) |
| `os/` | Programs: `welcome` (a first page), `settings` (device name, accent colour, About: kept in its own data directory, applied system-wide at login by its background ability `settingsd` and on every change through the compositor's SETTING events) and `terminal` (a full-screen command page: `ls`, `cat`, `cd`, `mkdir`, `rm`, ...; `permission = display` + `files`) |

**Pages.** A program with `permission = display` opens a window with `eclipse-client`; the shell makes it fill the screen. Windows stack; the top one is shown. Home key, the Super key or a swipe up from the bottom edge goes home (pages keep running; a page slides up and fades in, and fades out when it goes home); Back (Esc) asks the top page to close; a tile whose program already has a page brings it back. Dialogs open centred over their page.

```sh
cargo test
cd ../metallium-os && make run-window DESKTOP=../eclipse-shell GREETER=../metallium-greeter
```

Not done yet: live tiles, app bar, action centre, dual-screen pages, tiles for the other programs.

License: Apache-2.0 OR MIT.
