# eclipse-shell

The Metro-style desktop shell for [Metallium-OS](https://github.com/anthonydarkoonx/metallium-os): a start screen of tiles and an app list, swiped with a finger or dragged with a mouse (Tab flips pages for testing).
It uses [eclipse-ui](https://github.com/anthonydarkoonx/eclipse-ui), which must sit next to this repository (`../eclipse-ui`).

| Crate | What it is |
|---|---|
| `shell-core` | The shell's state and drawing: panorama of two pages, tiles, gestures, taps. No system calls; host-tested |
| `metallium-desktop-boot` | The desktop contract (`docs/DESKTOP-INTERFACE.md` in Metallium-OS): maps the framebuffer, reads input, presents |

```sh
cargo test
cd ../metallium-os && make run-window DESKTOP=../eclipse-shell GREETER=../metallium-greeter
```

Not done yet: starting programs from tiles (needs the program manager), app windows as full-screen pages, live tiles, app bar, action centre.

License: Apache-2.0 OR MIT.
