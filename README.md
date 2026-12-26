# Bigger Picture

Puts Steam Big Picture on the TV when it opens, sends the sound where you want it, and puts everything back when it closes. Follows your game to the TV, and lets you start, switch and end it all from the sofa. Adds controller shortcuts and a floating keyboard made for a controller. Lives in the notification area, beside the clock.

## Install

You need Windows 10 or 11 (64-bit), Steam, a TV connected as a screen, and an Xbox-style controller.

1. Download [TV-Mode-windows-x64.zip](https://github.com/noti0nS/tv-mode/releases/latest/download/TV-Mode-windows-x64.zip).
2. Right-click it, choose **Extract All**, and open the new folder.
3. Double-click **Install.cmd**. The program is not signed, so Windows may warn you: choose **More info**, then **Run anyway**.
4. It installs the controller buttons in Steam. If Steam is closed, this happens by itself. If it is open, it asks first: answer `y`, and Steam closes and reopens, so close any game first.
5. Bigger Picture opens. Check the sentence under the drawing: press the underlined words to choose the TV (yellow, the picture) and where the sound goes (red). In **Settings**, check both outputs under **Sound**. **Steam controller layout** should say it is installed; if not, press **Install** there.
6. In **Settings**, turn on **Start with Windows** if you want it always ready. **Theme** there is light or dark; it follows Windows until you choose one. **Language** follows Windows too: English, Português (Brasil), Español, Français, Deutsch, Italiano, Polski, Türkçe, Русский, 日本語, 한국어 and 简体中文.

It goes in the `TVMode` folder inside your user folder, with a shortcut on the desktop.

Bigger Picture used to be called TV Mode. The program, its folder and the download keep the old name (`TV Mode.exe`, `TVMode`, `TV-Mode-windows-x64.zip`), so copies already installed go on updating by themselves.

**Using an AI assistant?** Ask it: "Install Bigger Picture from https://github.com/noti0nS/tv-mode for me, following its AGENTS.md."

## Controller

Anywhere, holding the Xbox button:

| Press | Does |
|---|---|
| Hold Xbox | Big Picture on the TV, when it is closed. One second is enough |
| Xbox + A | Desktop, or back to the game or Big Picture |
| Xbox + X | Sound: TV or headset |
| Xbox + B | The menu: where to go, the sound, the volume, the battery, the time, and how to end the session |

A tap opens the menu, and it stays: there is nothing to hold. Move with the D-pad or the left stick, A chooses, LB and RB turn the volume down and up, X switches the sound, and B closes it.

Y in the menu opens the **mixer**: the volume of the game by itself, or of any other program with sound, as in the Windows volume mixer. It starts on the game. Up and down choose, LB and RB (or left and right) turn it down and up, A mutes, and B goes back. Windows remembers the volume of each program.

The menu shows the controller's battery as a percentage when Windows knows it: controllers on Bluetooth, and Xbox One and Series ones on Microsoft's wireless adapter. How fine the steps are is up to the controller. Others, such as most with a USB receiver of their own, only tell one of four levels, or nothing at all.

On the desktop:

| Press | Does |
|---|---|
| Right stick | Mouse |
| Left stick | Scroll |
| RT or A | Click |
| LT | Right click |
| B / X | Esc / Enter |
| Y | Controller keyboard: sticks point, triggers type, B closes. R3 moves it (left stick) and sizes it (right stick); it stays there next time. Its opacity is in the app. |
| LB + Y | Big Picture on the TV |
| LB + X | Sound: TV or headset |

**Controller** in the app lists every button. On a keyboard: Ctrl+Alt+F5 keyboard, F6 desktop, F7 Big Picture, F8 sound.

Steam has to be running for the buttons above to work, because they come from Steam Input.

### Your own shortcuts

In the app, **Settings**, **Your shortcuts**, **Set up**. Seven combinations are yours: Xbox with the D-pad (up, down, left, right), B, LT, or a press of the right stick. Each one can:

- open any program in the Start menu
- do something: capture part of the screen, show the desktop, close the window in front, Task Manager, play or pause, mute, lock, sleep
- press keys, such as Ctrl+Shift+S
- open a file, a folder, a site or a Steam game (`steam://rungameid/620`)

They work everywhere, and changing them does not touch Steam. If you never changed Steam's own Xbox-button layout, Steam also uses some of these on Xbox One and Series controllers: LT is the magnifier, and the D-pad controls recording. A shortcut on Xbox + B takes the place of the menu.

## On the sofa

Bigger Picture does these by itself. Each one can be turned off in **Settings**, **On the sofa**.

- **Waits for the TV.** If it is off, Big Picture opens on the monitor and moves when the TV answers, for up to 2 minutes.
- **Covers the TV while the screens change**, and shows where the picture and the sound go. B cancels.
- **Brings games to the TV** when they open on another screen or behind Big Picture. A game that keeps its own full screen mode may not move: choose the TV in its picture settings.
- **Comes back if the TV blinks** or is switched off and on.
- **Keeps the TV while a game is on**, even if Big Picture closes. Things go back when the game closes too.
- **Moves the sound to the headset when you turn it on**, and to the TV when you turn it off. This works for headsets that Windows sees come and go. One whose receiver stays in the PC looks turned on all the time.
- **Says it on the TV** when the controller battery is low or something went wrong.

### Games

**Games** lists what Steam has installed. Each one can have its own picture (size and refresh rate), HDR, sound, and a program that opens with it. They apply while Big Picture is on the TV and go back when the game closes.

## If something is wrong

- **Xbox + A opens the Windows Game Bar too**: turn off the controller button for it in Windows Settings, Gaming, Game Bar.
- **Buttons do nothing, or only on one controller**: check that Steam is running, then look at **Steam controller layout** in the app's **Settings** and press **Install** or **Update** if it shows one. Steam keeps a separate layout for Xbox One and Series controllers, including the ones licensed by Xbox, and one for Xbox 360 and other XInput controllers.
- **Xbox + A opens Steam's quick access menu, or the layout says a controller "has a layout of its own"**: a desktop or Xbox button layout was made in Steam for that one controller, and Steam uses it in place of Bigger Picture's. Press **Install** beside **Steam controller layout**: it takes those out (they are backed up) so Bigger Picture's applies.
- **Xbox + B does nothing in Big Picture, or opens Steam's menu**: your Steam layout is from before 0.5.1. Press **Update** beside **Steam controller layout**. The same goes for your own shortcuts.
- **The menu shows behind the game**: nothing can be drawn over a game in exclusive full screen. Use borderless or windowed full screen in the game.
- **Your settings were reset**: a `settings.json` that cannot be read at all is kept as `settings.unreadable.json` beside the new one. One bad value costs only that value.
- **The sound does not change**: the TV or headset has to be on. Choose both outputs in the app.
- **After Big Picture, the wrong screen is the main one, or the sound is wrong**: things go back to how they were before it opened, and that may have been wrong already. In **Settings**, **When Big Picture closes**, choose the main screen and the sound it should always leave you with.
- **An update fails**: the reason is under **Bigger Picture version** in the app. What the installer printed is in `%TEMP%\tv-mode-update\install.log`; if it failed, the old copy opens again.
- **Big Picture stays on the monitor**: choose your TV in the app (the words underlined in yellow), and keep **Move it to the TV by itself** on in **Settings**.

## Update or remove

Bigger Picture updates itself. It looks for a new release on GitHub when it opens and every 6 hours. With **Update by itself** on, it installs it while Big Picture is closed: it closes for a moment and opens again as it was, with its window or only beside the clock. Turned off, **Bigger Picture version** in **Settings** shows the new version and an **Update** button. Either way the download is checked against its published SHA-256 first, and your settings stay.

To update by hand, right-click the icon beside the clock, choose **Quit**, and install the new version the same way.

To remove it, turn off **Start with Windows** in the app's **Settings**, quit it from its icon, put the Steam buttons back, then delete the `TVMode` folder and the desktop shortcut. This puts the Steam buttons back as they were before the last time they were installed (Steam closes and reopens):

    powershell -ExecutionPolicy Bypass -File "$env:USERPROFILE\TVMode\Apply-SteamLayout.ps1" -Undo

## The Steam buttons

`Apply-SteamLayout.ps1` closes Steam, backs up the current layouts, writes the new ones and reopens Steam. It finds Steam and the signed-in account by itself, and keeps the Xbox-button combinations already in use, changing only A, X and B. When Steam has no Xbox-button layout to build on, it uses Bigger Picture's own. It replaces the desktop layout. `-OutDir <folder>` writes the files to a folder to look at, without touching Steam. `TV Mode.exe --layout` says whether the layout is in place for each kind of controller.

## Build

Needs Rust 1.95 or newer with the Visual Studio C++ build tools.

    cargo build --release
    cargo test
    target/release/tv-mode.exe --scene help --theme light --snap out.png   # dark without --theme; waiting, playing, tv-off, settings, help; all are in src/ui.rs
    target/release/tv-mode.exe --overlay menu out.bmp        # what shows on the TV: menu, cover, note-sound; all are in src/main.rs
    pwsh tools/Package.ps1                                   # the release zip, in target/package

## Code

- `src/engine.rs`: the background thread that watches and switches
- `src/sys.rs`: screens, sound, the Big Picture window, start with Windows
- `src/keyboard.rs`: the floating controller keyboard
- `src/room.rs`: the first screen, with the TV, the headset and their cables
- `src/i18n.rs`, `lang/`: the languages. The English sentence is the key; `--lang de` looks at one
- `src/ui.rs`, `src/help.rs`, `src/theme.rs`: the window, its settings and help
- `src/shortcuts.rs`, `src/shortcut_page.rs`: your own shortcuts, and the screens to choose them
- `src/games.rs`, `src/games_page.rs`: the installed games, the one running and its window, and the screen for each one's setup
- `src/battery.rs`: how full the controller is, from Bluetooth, Windows or XInput
- `src/mixer.rs`: the volume of each program
- `src/overlay.rs`: drawing over everything on the TV, used by `src/menu.rs` (Xbox + B), `src/cover.rs` (while the screens change) and `src/note.rs` (short notices)
- `src/steam.rs`: whether the Steam controller layout is in place, and installing it
- `src/update.rs`: finding, downloading and installing a newer release
- `steam/`: the controller buttons; `tools/`: the installer and the release package

Settings are in `settings.json` beside the program. `before.json` exists only while Big Picture is on the TV, so a crash can still be undone. `later.json` holds screen positions still to put back, when the TV was already off.

For tests, `TV_MODE_TEST_WINDOW` names a window standing in for Big Picture (Steam is then not asked to do anything, and the PC does not sleep or turn off), `TV_MODE_TEST_GAME` one standing in for a game, `TV_MODE_TEST_PAD` a file standing in for the controller, and `TV_MODE_UPDATE_URL` an address standing in for GitHub's latest release. Only a copy named `TV Mode.exe` installs updates, so a build from source never replaces itself.
