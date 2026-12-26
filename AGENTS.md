# Guide for AI assistants

Bigger Picture is a Windows program that moves Steam Big Picture to a TV, switches the sound, and lets an Xbox-style controller run the desktop. Most people who send you here want it **installed and set up**. That is the first part. Working on the code is the second.

It used to be called TV Mode. The file, folder, process and download names still say so (`TV Mode.exe`, `TVMode`, `TV-Mode-windows-x64.zip`). Keep them: installed copies update by those names.

Talk to the person in their own language. The program follows the language Windows is set to, and speaks English when it does not have that one. Names in this guide are the English ones.

## Install it for someone

Use the release. Do not build from source unless they ask. Run the commands in PowerShell on the person's own PC; if you cannot run commands there, walk them through "Install" in README.md instead.

Ask before step 5, because it closes Steam and any game in it. The other steps change nothing outside the `TVMode` folder and the desktop.

### 1. Check the PC

```powershell
[Environment]::Is64BitOperatingSystem
Test-Path 'HKCU:\Software\Valve\Steam'
Get-Process 'TV Mode' -ErrorAction SilentlyContinue
```

It needs 64-bit Windows 10 or 11 and Steam, signed in at least once. If Bigger Picture is already open, ask the person to right-click its icon beside the clock and choose **Quit**. Do not end the process: quitting puts their screens and sound back.

### 2. Download and check

```powershell
$dir = Join-Path $env:TEMP "tv-mode-$(Get-Random)"
New-Item -ItemType Directory $dir | Out-Null
$url = 'https://github.com/noti0nS/tv-mode/releases/latest/download/TV-Mode-windows-x64.zip'
Invoke-WebRequest $url -OutFile "$dir\tv.zip" -UseBasicParsing
Invoke-WebRequest "$url.sha256" -OutFile "$dir\tv.sha256" -UseBasicParsing
(Get-FileHash "$dir\tv.zip").Hash -eq ((Get-Content "$dir\tv.sha256") -split ' ')[0]
Expand-Archive "$dir\tv.zip" $dir
"$dir\TV-Mode-windows-x64"
```

The check must print `True`. If not, stop and tell the person. The program is not code-signed, so Windows SmartScreen or an antivirus may warn. Tell them, and let them decide; do not turn protection off.

### 3. Copy it into place, without opening it

Use the folder printed above as `$pkg`:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File "$pkg\Install.ps1" -NoPrompt -NoStart -NoSteamLayout
```

It goes to `%USERPROFILE%\TVMode`, with a desktop shortcut. `-NoSteamLayout` leaves Steam for step 5: without it, the installer puts the layout in by itself whenever Steam is closed.

### 4. Choose the TV and the sound

List what is connected. The TV and the headset must be on:

```powershell
& "$env:USERPROFILE\TVMode\TV Mode.exe" --devices | Out-String
```

```json
{
  "screens": [{ "id": "XXX8000", "name": "Smart TV Pro", "main": false, "width": 2560, "height": 1440 }],
  "outputs": [{ "name": "Speakers (JBL Quantum 360 Wireless Game)", "current": true }]
}
```

Tell the person which screen looks like the TV and which outputs look like the TV and the headset, and have them confirm. Then write `settings.json` beside the program, **while Bigger Picture is closed** (it overwrites the file when open):

```json
{
  "watch": true,
  "restore": true,
  "make_main": true,
  "sound": "Headset",
  "tv": "XXX8000",
  "tv_audio": "Smart TV Pro (AMD High Definition Audio Device)",
  "headset_audio": "Speakers (JBL Quantum 360 Wireless Game)"
}
```

| Key | Meaning |
|---|---|
| `watch` | Act by itself when Big Picture opens |
| `restore` | Put screens and sound back when it closes |
| `after_main` | The `id` of the screen to leave as the main one when it closes. Empty or left out: as it was before |
| `after_sound` | The `name` of the output to leave in use when it closes. Empty or left out: as it was before |
| `make_main` | Make the TV the main screen, where most games open |
| `sound` | Sound when Big Picture opens: `Tv`, `Headset` or `Leave` |
| `tv` | The `id` of a screen from `--devices`, copied exactly |
| `tv_audio`, `headset_audio` | The `name` of an output from `--devices`, copied exactly |
| `theme` | Colours of the window: `System` (as Windows is set, also when left out), `Light` or `Dark` |
| `language` | What the program says: `System` (as Windows is set, also when left out), `en`, `pt-BR`, `es`, `fr`, `de`, `it`, `pl`, `tr`, `ru`, `ja`, `ko` or `zh-CN` |

What Bigger Picture does by itself on the sofa is under `sofa`, and all of it is on when left out. Write only what the person wants changed:

```json
"sofa": { "ending": "Desk", "follow_headset": false }
```

- On or off: `hold_start` (hold Xbox to open Big Picture), `wait_tv`, `cover` (the screen shown while things move), `bring_games`, `come_back` (after the TV blinks), `follow_headset`, `battery`, `say_problems`.
- `ending` is what Xbox + B does: `Ask` (the menu), `Desk`, `Sleep` or `Off`. Their own shortcut on `B` comes first.

Each game's own picture and sound (`games`) is easier to choose in the program, under **Games**.

The person can also have their own controller shortcuts. Ask whether they want any, such as a program they open often. Add `shortcuts` to the same file:

```json
"shortcuts": [
  { "button": "Up", "name": "Snipping Tool", "action": { "Open": "shell:AppsFolder\\Microsoft.ScreenSketch_8wekyb3d8bbwe!App" } },
  { "button": "Down", "name": "Save as", "action": { "Keys": "Ctrl+Shift+S" } },
  { "button": "B", "name": "Lock the PC", "action": { "Do": "Lock" } }
]
```

- `button` is pressed while the Xbox button is held: `Up`, `Down`, `Left`, `Right` (D-pad), `B`, `RightStick` or `LT`. Use each once.
- `Open` takes a full path, a link, or `shell:AppsFolder\\` and the `AppID` that `Get-StartApps` prints for a program.
- `Do` takes `Screenshot`, `ShowDesktop`, `CloseWindow`, `TaskManager`, `BigPicture`, `Keyboard`, `PlayPause`, `Mute`, `Lock` or `Sleep`.
- An entry that cannot be read is left out, so check that it shows under **Your shortcuts** in the program.

If an existing `settings.json` is there, this is an update: keep it unless they want changes. With no file, the program guesses on first start, and everything can also be changed in its window.

### 5. Controller buttons in Steam (ask first)

See whether they are already there:

```powershell
& "$env:USERPROFILE\TVMode\TV Mode.exe" --layout | Out-String
```

It prints `ready`, `old` or `missing` for `controller_xbox360` (Xbox 360 and most other controllers in XInput mode) and `controller_xboxone` (Xbox One and Series, and controllers licensed by Xbox). If both are `ready` and `own_layouts` is empty, skip this step.

Say this before running it: Steam will close and reopen, any running game has to be closed, and their current Steam desktop layout for Xbox controllers is replaced. A backup is kept.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File "$env:USERPROFILE\TVMode\Apply-SteamLayout.ps1"
```

Success prints `Layout installed. Backup: ...`. If several people use Steam on this PC, it uses the account signed in now; `-Account <number>` picks another. `-Undo` puts the newest backup back. On an error, read the message: it says whether anything was changed.

### 6. Open it and check

```powershell
explorer.exe "$env:USERPROFILE\TVMode\TV Mode.exe"
Start-Sleep 3
[bool](Get-Process 'TV Mode' -ErrorAction SilentlyContinue)
```

Open it through `explorer.exe` as shown. Started directly, it can close together with your session, or see a private copy of the registry if your app is sandboxed.

Then ask the person to do these, since only they can see and press them:

1. In the window, check that the picture goes to the TV and where the sound goes. In **Settings**, check the two outputs under **Sound**, and turn on **Start with Windows** if they want it. Do not write that registry entry yourself.
2. Open Big Picture. It should move to the TV.
3. Press **Xbox + X**: the sound switches. Press **Xbox + A**: the desktop shows, and again goes back. Tap **Xbox + B** in Big Picture: the menu opens and stays, and **B** closes it. **Y** there opens the mixer, with the volume of the game by itself.
4. On the desktop, press **Y** with a text box selected: the floating keyboard opens.

Finish by telling them the buttons (README.md, "Controller") and that **Controller** in the program lists them all.

### When something fails

| What they see | Cause and fix |
|---|---|
| The controller does nothing on the desktop, or Xbox + A only switches Steam's focus | Steam is closed, or the layout is missing for that kind of controller: see **Steam controller layout** in the program, or `--layout` |
| Xbox + A opens Steam's quick access menu while `--layout` shows `ready` | A layout made in Steam for that one controller replaces Bigger Picture's. `--layout` lists it under `own_layouts`; `Apply-SteamLayout.ps1` takes it out, with a backup |
| Xbox + A also opens the Windows Game Bar | Turn off its controller button in Windows Settings, Gaming, Game Bar |
| One of their own shortcuts does nothing | Open **Your shortcuts** and press **Try**. If that works, the controller is not reporting its Xbox button: use XInput mode |
| Xbox + B or one of their own shortcuts does nothing in Big Picture, or opens Steam's menu | Their Steam layout is from before 0.5.1 (`--layout` says `old`). In Big Picture, Steam hides the buttons from other programs, so the layout has to send keys. Run `Apply-SteamLayout.ps1` again |
| The menu shows no battery, or words in place of a percentage | The controller does not tell Windows more than that. With a USB receiver of its own it often says nothing; on Bluetooth it usually gives a percentage |
| A program is not in the mixer | It has not opened a sound yet. It appears by itself when it does |
| Holding Xbox does not open Big Picture | The controller is not reporting its Xbox button (use XInput mode), or **Hold Xbox to start** is off in **Settings**, **On the sofa** |
| The menu or a notice does not show over a game | The game is in exclusive full screen. Choose borderless in its settings |
| A game stays on the monitor | Same: it keeps its own screen. Choose the TV in the game's picture settings |
| "Another program is using one of these shortcuts" | Something else holds Ctrl+Alt+F5, F6, F7 or F8. The controller buttons send those keys, so close it or change its shortcut |
| "The TV is not answering yet" | It is off. Big Picture moves by itself if it answers within 2 minutes |
| "... is not connected" | That TV or headset is off. Turn it on and try again |
| "Choose which screen is your TV first" | `tv` is empty in `settings.json`; choose it in the window |
| "Big Picture is already open" | It was open before Bigger Picture. Press **Move it to the TV** |
| After Big Picture, the wrong screen is the main one or the sound is wrong | It goes back to how things were before, which may have been wrong already. In **Settings**, **When Big Picture closes**, choose the main screen and the sound |
| An update fails | The reason shows under **Bigger Picture version** in **Settings**; the installer's output is in `%TEMP%\tv-mode-update\install.log` |
| The floating keyboard ignores the controller | It reads XInput, so the controller must be Xbox-style or in XInput mode |

It updates itself from GitHub releases (README.md, "Update or remove"). `"TV Mode.exe" --update` prints the version and any newer one. To remove it, follow the same section.

## Work on the code

- Rust and [Rune](https://github.com/anomalyco/rune), Windows only. README.md, "Build" and "Code", has the commands and what each file does.
- What the program says goes through `t`, `tf` or `tn!` (`src/i18n.rs`), with the English sentence written there as the key. A new or changed sentence needs its line in every `lang/*.json`; `cargo test` says which are missing. `--lang pt-BR` shows one language with `--scene` or `--overlay`.
- Run `cargo test` before finishing. Check the look in both themes with `--scene <name> --theme light --snap out.png` (and `--theme dark`), which opens no window and does not disturb a running copy.
- Rune's revision is pinned, and its patches in `Cargo.toml` must use the same one.
- What shows on the TV is drawn by `src/overlay.rs`, not by Rune. Check it with `--overlay <name> out.bmp`.
- To try a session without touching Steam, screens or sound: a copy in a scratch folder, with `make_main` off and `sound` on `Leave`, and the `TV_MODE_TEST_...` variables in README.md, "Code".
- Never end a running Bigger Picture that has a `before.json` beside it: Big Picture is on the TV and the screens have not been put back.
- Try changes to `steam/Apply-SteamLayout.ps1` with `-OutDir`, or with `-SteamDir` pointing to a copy. Do not restart someone's Steam to test.
- `.ps1` files must work in Windows PowerShell 5.1 and stay plain ASCII. `tools/Package.ps1` is the exception: it needs PowerShell 7.
- To release: raise `version` in `Cargo.toml`, run `pwsh tools/Package.ps1`, tag `v<version>`, and attach the zip and its `.sha256` from `target/package`. Keep both file names: the download links and the updater depend on them. Every installed copy with **Update by itself** on installs a new release within hours, so try the package first.
- The updater runs the new package's own `Install.ps1` with `-Folder`, `-NoPrompt`, `-NoSteamLayout`, `-NoShortcut` and `-NoStart`. Keep those switches working. Try updates with `TV_MODE_UPDATE_URL` pointing to a local server, and a copy named `TV Mode.exe` in a scratch folder.
