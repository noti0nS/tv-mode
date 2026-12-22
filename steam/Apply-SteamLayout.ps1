# Installs the TV Mode desktop layout for Xbox-style controllers in Steam.
#   -OutDir <folder>   only write the layout files there (nothing in Steam changes)
#   -Undo              put back the newest backup
#   -Account <number>  another Steam account on this PC (default: the one signed in, or the last one)
#   -SteamDir <folder> another Steam folder (default: the installed one)
# Steam rewrites these files while it runs, so this closes Steam first and reopens it after.
param([string]$OutDir, [switch]$Undo, [string]$Account, [string]$SteamDir)
$ErrorActionPreference = 'Stop'

function Find-Steam {
    $found = @(
        (Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\Valve\Steam' -ErrorAction SilentlyContinue).InstallPath
        (Get-ItemProperty 'HKCU:\Software\Valve\Steam' -ErrorAction SilentlyContinue).SteamPath
    ) | Where-Object { $_ -and (Test-Path "$_\steam.exe") } | Select-Object -First 1
    if (-not $found) { throw 'Steam was not found. Pass its folder with -SteamDir.' }
    $found.Replace('/', '\').TrimEnd('\')
}
# The number Steam names the account's folders with. ActiveUser is 0 while Steam is closed.
function Find-Account {
    $active = (Get-ItemProperty 'HKCU:\Software\Valve\Steam\ActiveProcess' -ErrorAction SilentlyContinue).ActiveUser
    if ($active) { return "$active" }
    $users = "$steam\config\loginusers.vdf"
    if (Test-Path $users) {
        $last = [regex]::Matches([IO.File]::ReadAllText($users), '(?i)"(\d{17})"\s*\{[^{}]*"timestamp"\s+"(\d+)"') |
            Sort-Object { [long]$_.Groups[2].Value } | Select-Object -Last 1
        if ($last) { return "$([long]$last.Groups[1].Value - 76561197960265728)" }
    }
    throw 'No Steam account was found. Sign in to Steam once, then try again.'
}
$steam = if ($SteamDir) { (Resolve-Path $SteamDir).Path.TrimEnd('\') } else { Find-Steam }
if (-not $Account) { $Account = Find-Account }
if ($Account -notmatch '^\d+$') { throw 'The account must be a number.' }
$cfg    = "$steam\steamapps\common\Steam Controller Configs\$Account\config"
$backup = Join-Path $PSScriptRoot 'backup'
$types  = 'controller_xbox360', 'controller_xboxone'
$utf8   = New-Object Text.UTF8Encoding $false

function Get-Input([string]$name, [string[]]$bindings, [int]$repeat = 0) {
    $b = ($bindings | ForEach-Object { "`"binding`" `"$_`"" }) -join "`n"
    $s = if ($repeat) { "`"settings`" { `"hold_repeats`" `"1`" `"repeat_rate`" `"$repeat`" }" }
    "`"$name`" { `"activators`" { `"Full_Press`" { `"bindings`" {`n$b`n} $s } } }"
}
function Get-Group([int]$id, [string]$mode, [string[]]$inputs, [string]$settings) {
    $s = if ($settings) { "`"settings`" { $settings }" }
    "`"group`" { `"id`" `"$id`" `"mode`" `"$mode`" `"inputs`" {`n$($inputs -join "`n")`n} $s }"
}
function Get-Layout([string]$type) {
    $url = "autosave://$cfg\413080\$type.vdf".Replace('\', '\\')
    $groups = @(
        Get-Group 0 'four_buttons' @(
            Get-Input 'button_a' 'mouse_button LEFT, Click'
            Get-Input 'button_b' 'key_press ESCAPE, Back'
            Get-Input 'button_x' 'key_press ENTER, Enter'
            Get-Input 'button_y' 'key_press LEFT_CONTROL, Keyboard', 'key_press LEFT_ALT, Keyboard', 'key_press F5, Keyboard')
        Get-Group 1 'dpad' @(
            Get-Input 'dpad_north' 'key_press UP_ARROW'
            Get-Input 'dpad_south' 'key_press DOWN_ARROW'
            Get-Input 'dpad_east' 'key_press RIGHT_ARROW'
            Get-Input 'dpad_west' 'key_press LEFT_ARROW') '"requires_click" "0"'
        Get-Group 2 'dpad' @(
            Get-Input 'dpad_north' 'mouse_wheel SCROLL_UP, Scroll up' 60
            Get-Input 'dpad_south' 'mouse_wheel SCROLL_DOWN, Scroll down' 60
            Get-Input 'click' 'mouse_button MIDDLE, Middle click') '"requires_click" "0" "deadzone" "8000"'
        Get-Group 3 'joystick_mouse' @(Get-Input 'click' 'mouse_button LEFT, Click') '"output_joystick" "2"'
        Get-Group 4 'trigger' @(Get-Input 'click' 'mouse_button RIGHT, Right click')
        Get-Group 5 'trigger' @(Get-Input 'click' 'mouse_button LEFT, Click and drag')
        Get-Group 7 'switches' @(
            Get-Input 'button_escape' 'key_press LEFT_WINDOWS, Start menu'
            Get-Input 'button_menu' 'key_press LEFT_WINDOWS, Switch window', 'key_press TAB, Switch window'
            Get-Input 'left_bumper' 'mode_shift dpad 10, System controls', 'mode_shift button_diamond 11, System controls'
            Get-Input 'right_bumper' 'key_press TAB, Next field')
        # While LB is held:
        Get-Group 10 'dpad' @(
            Get-Input 'dpad_north' 'key_press VOLUME_UP, Volume up' 120
            Get-Input 'dpad_south' 'key_press VOLUME_DOWN, Volume down' 120
            Get-Input 'dpad_east' 'key_press NEXT_TRACK, Next track'
            Get-Input 'dpad_west' 'key_press PREV_TRACK, Previous track') '"requires_click" "0"'
        Get-Group 11 'four_buttons' @(
            Get-Input 'button_a' 'key_press PLAY, Play or pause'
            Get-Input 'button_b' 'key_press MUTE, Mute'
            Get-Input 'button_x' 'key_press LEFT_CONTROL, TV or headset', 'key_press LEFT_ALT, TV or headset', 'key_press F8, TV or headset'
            Get-Input 'button_y' 'key_press LEFT_CONTROL, TV Mode', 'key_press LEFT_ALT, TV Mode', 'key_press F7, TV Mode')
    )
    @"
"controller_mappings"
{
"version" "3"
"revision" "1"
"title" "TV Mode desktop"
"description" "Mouse, keyboard and system controls for the Windows desktop."
"creator" "-1"
"progenitor" "local://controller_base/desktop_xboxone.vdf"
"url" "$url"
"export_type" "unknown"
"controller_type" "$type"
"major_revision" "0"
"minor_revision" "0"
"Timestamp" "0"
$($groups -join "`n")
"preset"
{
"id" "0"
"name" "Default"
"group_source_bindings"
{
"7" "switch active"
"0" "button_diamond active"
"11" "button_diamond active modeshift"
"1" "dpad active"
"10" "dpad active modeshift"
"2" "joystick active"
"3" "right_joystick active"
"4" "left_trigger active"
"5" "right_trigger active"
}
}
"settings" { }
}
"@
}

function Get-Configset([string]$type) {
    $file = "$cfg\configset_$type.vdf"
    if (Test-Path $file) { [IO.File]::ReadAllText($file) } else { "`"controller_config`"`n{`n}`n" }
}

# The combinations held with the Xbox button work everywhere, also inside Big Picture. This keeps
# the ones already in use (or Steam's own, if none were chosen) and sets Xbox + A (Big Picture or
# desktop), Xbox + X (TV or headset sound) and Xbox + B (the menu). The other buttons for your own
# shortcuts send keys too: inside Big Picture, Steam hides the buttons from other programs, so
# reading the controller is not enough. With no binding, or one Steam refuses (such as F24, used
# before 0.5.1), Steam takes the combination for the Xbox button alone and opens its own menu. Its
# logs\controller.txt then says "Failed to create digital binding".
# Keep the keys in step with CHORDS in src/engine.rs.
# The commas keep each line a list of its own.
$free = @(
    , @('dpad', 'dpad', 'dpad_north', 'F10') # D-pad up
    , @('dpad', 'dpad', 'dpad_south', 'F11') # D-pad down
    , @('dpad', 'dpad', 'dpad_west', 'F12') # D-pad left
    , @('dpad', 'dpad', 'dpad_east', 'F1') # D-pad right
    , @('right_joystick', '\w+', 'click', 'F2') # Right stick press
    , @('left_trigger', 'trigger', 'edge', 'F3') # LT
)
$menu = @('button_b', 'F9') # B
function Get-Chord([string]$button, [string]$key, [string]$name) {
    Get-Input $button "key_press LEFT_CONTROL, $name", "key_press LEFT_ALT, $name", "key_press $key, $name"
}
function Get-ChordBase([string]$type) {
    $entry = [regex]::Match((Get-Configset $type), '"443510"\s*\{([^{}]*)\}').Groups[1].Value
    $own = if ($entry -match '"autosave"\s+"1"') { "$cfg\443510\$type.vdf" }
    elseif ($entry -match '"workshop"\s+"(\d+)"') { "$steam\steamapps\workshop\content\241100\$($Matches[1])\*_legacy.bin" }
    foreach ($path in @($own, "$steam\controller_base\chord_xboxone.vdf") | Where-Object { $_ }) {
        $file = Get-Item $path -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $file) { continue }
        $text = [IO.File]::ReadAllText($file.FullName).TrimEnd([char]0)
        if (Get-FaceButtons $text) { return $text }
    }
    Get-ChordFallback $type
}
# TV Mode's own Xbox button layout, for a Steam that has none to build on. Get-Chords fills it in.
function Get-ChordFallback([string]$type) {
    $groups = @(
        Get-Group 0 'four_buttons' @()
        Get-Group 1 'dpad' @() '"requires_click" "0"'
        Get-Group 3 'joystick_move' @()
        Get-Group 4 'trigger' @()
        Get-Group 5 'trigger' @(Get-Input 'edge' 'controller_action SCREENSHOT')
    )
    @"
"controller_mappings"
{
"version" "3"
"title" "Guide Button Chord Basic Configuration"
"description" "TV Mode controls while the Xbox button is held."
"creator" "-1"
"controller_type" "$type"
$($groups -join "`n")
"preset"
{
"id" "0"
"name" "Default"
"group_source_bindings"
{
"0" "button_diamond active"
"1" "dpad active"
"3" "right_joystick active"
"4" "left_trigger active"
"5" "right_trigger active"
}
}
"settings" { }
}
"@
}
# Where the inputs of one part of the controller start in the layout.
function Get-Inputs([string]$text, [string]$source, [string]$mode) {
    $id = [regex]::Match($text, "`"(\d+)`"\s+`"$source active`"").Groups[1].Value
    if (-not $id) { return }
    $m = [regex]::Match($text, "`"id`"\s+`"$id`"\s+`"mode`"\s+`"$mode`"[^{}]*`"inputs`"\s*\{")
    if ($m.Success) { $m.Index + $m.Length }
}
function Get-FaceButtons([string]$text) { Get-Inputs $text 'button_diamond' 'four_buttons' }
# Removes one button from the block that starts at $start.
function Remove-Input([string]$text, [int]$start, [string]$name) {
    $depth = 1
    $from = -1
    foreach ($m in [regex]::new('"[^"]*"|[{}]').Matches($text, $start)) {
        if ($m.Value -eq '{') { $depth++ }
        elseif ($m.Value -eq '}') {
            $depth--
            if ($depth -eq 1 -and $from -ge 0) { return $text.Remove($from, $m.Index + 1 - $from) }
            if ($depth -eq 0) { break }
        }
        elseif ($depth -eq 1 -and $m.Value -eq "`"$name`"") { $from = $m.Index }
    }
    $text
}
# Takes out what an earlier TV Mode gave the buttons for your own shortcuts.
function Remove-Shortcuts([string]$text) {
    [regex]::Replace($text, '"\w+"\s*\{\s*"activators"\s*\{\s*"Full_Press"\s*\{\s*"bindings"\s*\{(\s*"binding"\s*"[^"]*, Your shortcut")+\s*\}\s*("settings"\s*\{[^{}]*\}\s*)?\}\s*\}\s*\}\s*', '')
}
function Get-Chords([string]$type) {
    $text = Remove-Shortcuts (Get-ChordBase $type)
    $at = Get-FaceButtons $text
    foreach ($b in 'button_a', 'button_x', $menu[0]) { $text = Remove-Input $text $at $b }
    $a = Get-Chord 'button_a' 'F6' 'Big Picture or desktop'
    $x = Get-Chord 'button_x' 'F8' 'TV or headset'
    $b = Get-Chord $menu[0] $menu[1] 'TV Mode menu'
    $text = $text.Insert($at, "`n$a`n$x`n$b")
    foreach ($f in $free) {
        $at = Get-Inputs $text $f[0] $f[1]
        # A button that already does something keeps it.
        if ($at -and (Remove-Input $text $at $f[2]) -ceq $text) {
            $text = $text.Insert($at, "`n$(Get-Chord $f[2] $f[3] 'Your shortcut')")
        }
    }
    $url = "autosave://$cfg\443510\$type.vdf".Replace('\', '\\')
    $text = [regex]::Replace($text, '"url"\s+"[^"]*"\s*', '')
    $text = ([regex]'"controller_type"\s+"[^"]*"').Replace($text, "`"controller_type`"`t`t`"$type`"", 1)
    ([regex]'"creator"\s+"[^"]*"').Replace($text, { "`"creator`"`t`t`"-1`"`n`t`"url`"`t`t`"$url`"" }, 1)
}
$chords = @{}
if (-not $Undo) { foreach ($t in $types) { $chords[$t] = Get-Chords $t } }

# A layout saved for one controller (configset_<vendor>-<product>-<id>.vdf) is used in place of
# the one for its kind. Taking its desktop and Xbox button entries out lets TV Mode's apply.
function Remove-Own([string]$text) {
    foreach ($app in '413080', '443510') { $text = [regex]::Replace($text, "\s*`"$app`"\s*\{[^{}]*\}", '') }
    $text
}
function Get-OwnConfigsets {
    Get-ChildItem $cfg -Filter 'configset_*.vdf' -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -notlike 'configset_controller_*' -and [IO.File]::ReadAllText($_.FullName) -match '"(413080|443510)"' }
}

function Set-Autosave([string]$text, [string]$app) {
    $entry = "`"$app`"`n`t{`n`t`t`"autosave`"`t`t`"1`"`n`t}"
    $old = "`"$app`"\s*\{[^{}]*\}"
    if ($text -match $old) { return [regex]::Replace($text, $old, $entry) }
    $text.Insert($text.LastIndexOf('}'), "`t$entry`n")
}

if ($OutDir) {
    New-Item -ItemType Directory -Force $OutDir | Out-Null
    foreach ($t in $types) { [IO.File]::WriteAllText("$OutDir\$t.vdf", (Get-Layout $t), $utf8) }
    foreach ($t in $types) {
        [IO.File]::WriteAllText("$OutDir\chords_$t.vdf", $chords[$t], $utf8)
        [IO.File]::WriteAllText("$OutDir\configset_$t.vdf", (Set-Autosave (Set-Autosave (Get-Configset $t) '413080') '443510'), $utf8)
    }
    foreach ($f in Get-OwnConfigsets) { [IO.File]::WriteAllText("$OutDir\$($f.Name)", (Remove-Own ([IO.File]::ReadAllText($f.FullName))), $utf8) }
    return
}

# Only the Steam from this folder; one whose path cannot be read counts as this one.
function Get-Steam { Get-Process steam -ErrorAction SilentlyContinue | Where-Object { -not $_.Path -or $_.Path -eq "$steam\steam.exe" } }
$wasRunning = [bool](Get-Steam)
if ($wasRunning) {
    if ((Get-ItemProperty HKCU:\Software\Valve\Steam).RunningAppID) { throw 'A game is running. Close it first, then try again.' }
    Start-Process "$steam\steam.exe" -ArgumentList '-shutdown'
    $until = (Get-Date).AddSeconds(60)
    while (Get-Steam) {
        if ((Get-Date) -gt $until) { throw 'Steam did not close within a minute. Nothing was changed.' }
        Start-Sleep 1
    }
    Start-Sleep 2
}

try {
    if ($Undo) {
        # Backups from before accounts were detected have no account in their name.
        $from = Get-ChildItem $backup -Directory -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -notlike '* *' -or $_.Name -like "* $Account" } | Sort-Object Name | Select-Object -Last 1
        if (-not $from) { throw 'There is no backup to put back.' }
        Copy-Item "$($from.FullName)\configset_*.vdf" $cfg -Force
        foreach ($t in $types) {
            if (Test-Path "$($from.FullName)\$t.vdf") { Copy-Item "$($from.FullName)\$t.vdf" "$cfg\413080" -Force }
            if (Test-Path "$($from.FullName)\chords_$t.vdf") { Copy-Item "$($from.FullName)\chords_$t.vdf" "$cfg\443510\$t.vdf" -Force }
        }
        "Put back the layout settings from $($from.Name)."
    }
    else {
        $to = Join-Path $backup "$(Get-Date -Format 'yyyyMMdd-HHmmss') $Account"
        New-Item -ItemType Directory -Force $to, "$cfg\413080", "$cfg\443510" | Out-Null
        foreach ($t in $types) {
            $text = Get-Configset $t
            [IO.File]::WriteAllText("$to\configset_$t.vdf", $text, $utf8)
            if (Test-Path "$cfg\413080\$t.vdf") { Copy-Item "$cfg\413080\$t.vdf" $to }
            if (Test-Path "$cfg\443510\$t.vdf") { Copy-Item "$cfg\443510\$t.vdf" "$to\chords_$t.vdf" }
            [IO.File]::WriteAllText("$cfg\413080\$t.vdf", (Get-Layout $t), $utf8)
            [IO.File]::WriteAllText("$cfg\443510\$t.vdf", $chords[$t], $utf8)
            [IO.File]::WriteAllText("$cfg\configset_$t.vdf", (Set-Autosave (Set-Autosave $text '413080') '443510'), $utf8)
        }
        foreach ($f in Get-OwnConfigsets) {
            $text = [IO.File]::ReadAllText($f.FullName)
            [IO.File]::WriteAllText("$to\$($f.Name)", $text, $utf8)
            [IO.File]::WriteAllText($f.FullName, (Remove-Own $text), $utf8)
        }
        "Layout installed. Backup: $to"
    }
}
# Through Explorer, so Steam starts as if you had opened it yourself.
finally { if ($wasRunning) { explorer.exe "$steam\steam.exe" } }
