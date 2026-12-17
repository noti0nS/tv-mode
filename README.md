# TV Mode

Puts Steam Big Picture on the TV when it opens, sends the sound where you want it, and puts everything back when it closes. Adds controller shortcuts and a floating keyboard made for a controller. Lives in the notification area. Windows only, built with Rust and Rune.

## Controller

Anywhere, holding the Xbox button:

| Press | Does |
|---|---|
| Xbox + A | Desktop, or back to Big Picture |
| Xbox + X | Sound: TV or headset |

On the desktop:

| Press | Does |
|---|---|
| Y | Controller keyboard: sticks point, triggers type, B closes |
| LB + Y | Big Picture on the TV |
| LB + X | Sound: TV or headset |

The app's **Controller help** screen lists every button. On a keyboard: Ctrl+Alt+F5 keyboard, F6 desktop, F7 Big Picture, F8 sound.

The buttons come from Steam Input. `steam/Apply-SteamLayout.ps1` installs them: it closes Steam, backs up the current layouts, writes the new ones and reopens Steam. `-Undo` puts back the backup. It finds Steam and the signed-in account by itself, and keeps the Xbox-button combinations already in use, changing only A and X. `-OutDir <folder>` writes the files to a folder to look at, without touching Steam.

## Build

    cargo build --release
    cargo test
    target/release/tv-mode.exe --scene help --snap out.png   # waiting, playing, already-open, problem, help, menu

## Code

- `src/engine.rs`: the background thread that watches and switches
- `src/sys.rs`: screens, sound, the Big Picture window, start with Windows
- `src/keyboard.rs`: the floating controller keyboard
- `src/ui.rs`, `src/help.rs`, `src/theme.rs`: the window
- `src/note.rs`: the short note shown when the sound changes

Settings are in `settings.json` beside the program. `before.json` exists only while Big Picture is on the TV, so a crash can still be undone.

For tests, `TV_MODE_TEST_WINDOW` names a window standing in for Big Picture, and `TV_MODE_TEST_PAD` a file standing in for the controller.
