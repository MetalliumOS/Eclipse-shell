# Roadmap and known limits

## Next

1. **Files page.** A touch-first file browser behind the Files tile, and the first page to use the text field for real. Blocked on a decision: programs are confined to `/data/programdata/<id>`, so a general browser needs the wider `allfiles` permission.
2. **Page transitions and a task switcher.** Slide/fade when pages open and close; swipe up to dismiss a card in recents.
3. **Show the settings more.** The device name appears only in `fetch` and Settings; it could go on the start screen and the greeter. The accent only reaches the keyboard, the page dots, the terminal and Settings; tiles keep their own colours.
4. **Restrict who can change settings.** Any program with a display connection can send `SET_SETTING` (accent, name). Needs program identity in the display protocol.
5. **`greeter-test-manager` failure** (metallium-greeter): open since early on; may hide a real login bug.
6. **Per-session desktop** (the rest of the multi-user work).

## Not yet verified

- Terminal tap-to-place-cursor (my QEMU test tapped the keyboard instead of the prompt).
- Terminal PageUp/PageDown.
- Settings page in landscape and at 1024x768.

## Known limits

- Device name is at most 12 characters (`setting::NAME_MAX`): it travels in one event.
- Programs cannot share files (per-program confinement); shared state goes through the compositor's settings and events.
- GlieseWM has one uncommitted local `_control` edit in `crates/metallium-desktop-boot/src/lib.rs`.
