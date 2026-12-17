# Installs the TV Mode desktop layout for Xbox-style controllers in Steam.
#   -OutDir <folder>  only write the layout files there (nothing in Steam changes)
#   -Undo             put back the newest backup
# Steam rewrites these files while it runs, so this closes Steam first and reopens it after.
param([string]$OutDir, [switch]$Undo)
$ErrorActionPreference = 'Stop'
$steam  = 'C:\Program Files (x86)\Steam'
$cfg    = "$steam\steamapps\common\Steam Controller Configs\434026872\config"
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

# The combinations held with the Xbox button work everywhere, also inside Big Picture. This keeps
# the ones already in use and adds Xbox + A (Big Picture or desktop) and Xbox + X (TV or headset sound).
$chordFrom = "$steam\steamapps\workshop\content\241100\1971760099\763857882703338619_legacy.bin"
function Get-Chords {
    $text = [IO.File]::ReadAllText($chordFrom).TrimEnd([char]0)
    $first = [regex]'("id"\s+"0"\s+"mode"\s+"four_buttons"\s+"inputs"\s*\{)'
    if (-not $first.IsMatch($text) -or $text.Contains('"button_a"')) { throw 'The Xbox button layout is not the one expected. Nothing was changed.' }
    $a = Get-Input 'button_a' 'key_press LEFT_CONTROL, Big Picture or desktop', 'key_press LEFT_ALT, Big Picture or desktop', 'key_press F6, Big Picture or desktop'
    $x = Get-Input 'button_x' 'key_press LEFT_CONTROL, TV or headset', 'key_press LEFT_ALT, TV or headset', 'key_press F8, TV or headset'
    $text = $first.Replace($text, { param($m) $m.Value + "`n" + $a + "`n" + $x }, 1)
    $url = "autosave://$cfg\443510\controller_xbox360.vdf".Replace('\', '\\')
    ([regex]'("creator"\s+"-1")').Replace($text, { param($m) $m.Value + "`n`"url`" `"$url`"" }, 1)
}
$chords = Get-Chords

function Set-Autosave([string]$text, [string]$app) {
    $entry = "`"$app`"`n`t{`n`t`t`"autosave`"`t`t`"1`"`n`t}"
    $old = "`"$app`"\s*\{[^{}]*\}"
    if ($text -match $old) { return [regex]::Replace($text, $old, $entry) }
    $text.Insert($text.LastIndexOf('}'), "`t$entry`n")
}

if ($OutDir) {
    New-Item -ItemType Directory -Force $OutDir | Out-Null
    foreach ($t in $types) { [IO.File]::WriteAllText("$OutDir\$t.vdf", (Get-Layout $t), $utf8) }
    [IO.File]::WriteAllText("$OutDir\chords.vdf", $chords, $utf8)
    foreach ($t in $types) { [IO.File]::WriteAllText("$OutDir\configset_$t.vdf", (Set-Autosave (Set-Autosave ([IO.File]::ReadAllText("$cfg\configset_$t.vdf")) '413080') '443510'), $utf8) }
    return
}

$wasRunning = [bool](Get-Process steam -ErrorAction SilentlyContinue)
if ($wasRunning) {
    if ((Get-ItemProperty HKCU:\Software\Valve\Steam).RunningAppID) { throw 'A game is running. Close it first, then try again.' }
    Start-Process "$steam\steam.exe" -ArgumentList '-shutdown'
    $until = (Get-Date).AddSeconds(60)
    while (Get-Process steam -ErrorAction SilentlyContinue) {
        if ((Get-Date) -gt $until) { throw 'Steam did not close within a minute. Nothing was changed.' }
        Start-Sleep 1
    }
    Start-Sleep 2
}

try {
    if ($Undo) {
        $from = Get-ChildItem $backup -Directory | Sort-Object Name | Select-Object -Last 1
        if (-not $from) { throw 'There is no backup to put back.' }
        Copy-Item "$($from.FullName)\configset_*.vdf" $cfg -Force
        "Put back the layout settings from $($from.Name)."
    }
    else {
        $to = Join-Path $backup (Get-Date -Format 'yyyyMMdd-HHmmss')
        New-Item -ItemType Directory -Force $to, "$cfg\413080", "$cfg\443510" | Out-Null
        foreach ($t in $types) {
            $set = "$cfg\configset_$t.vdf"
            Copy-Item $set $to
            if (Test-Path "$cfg\413080\$t.vdf") { Copy-Item "$cfg\413080\$t.vdf" $to }
            $text = [IO.File]::ReadAllText($set)
            $text = Set-Autosave $text '413080'
            if ($t -eq 'controller_xbox360') {
                $text = Set-Autosave $text '443510'
                [IO.File]::WriteAllText("$cfg\443510\$t.vdf", $chords, $utf8)
            }
            [IO.File]::WriteAllText("$cfg\413080\$t.vdf", (Get-Layout $t), $utf8)
            [IO.File]::WriteAllText($set, $text, $utf8)
        }
        "Layout installed. Backup: $to"
    }
}
# Through Explorer, so Steam starts as if you had opened it yourself.
finally { if ($wasRunning) { explorer.exe "$steam\steam.exe" } }
