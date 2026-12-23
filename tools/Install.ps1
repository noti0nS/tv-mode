# Installs or updates Bigger Picture: copies it to a folder, adds a desktop shortcut and opens it.
#   -Folder <path>  where to put it (default: TVMode in your user folder)
#   -SteamLayout    install the controller buttons in Steam without asking, even if it must close Steam
#   -NoSteamLayout  leave Steam as it is
#   -NoPrompt       ask nothing (for scripts and AI assistants): the buttons go in only while Steam
#                   is closed, unless -SteamLayout is given
# The controller buttons go in by themselves when Steam is closed. When it is open, this asks first,
# because Steam has to close and reopen.
#   -NoShortcut     no desktop shortcut
#   -NoStart        do not open it at the end
param([string]$Folder = (Join-Path $env:USERPROFILE 'TVMode'), [switch]$SteamLayout, [switch]$NoSteamLayout, [switch]$NoPrompt, [switch]$NoShortcut, [switch]$NoStart)
$ErrorActionPreference = 'Stop'
$exe = Join-Path $Folder 'TV Mode.exe'

# Closing it from its icon puts the screens and sound back; ending the process would not.
if (Get-Process 'TV Mode' -ErrorAction SilentlyContinue | Where-Object { -not $_.Path -or $_.Path -eq $exe }) {
    throw 'Bigger Picture is open. Right-click its icon beside the clock, choose Quit, then run this again.'
}

New-Item -ItemType Directory -Force $Folder | Out-Null
# settings.json is never in the package, so an update keeps your choices.
foreach ($f in 'TV Mode.exe', 'TV Mode.ico', 'Apply-SteamLayout.ps1', 'AGENTS.md', 'README.md', 'THIRD-PARTY-LICENSES.txt') {
    Copy-Item (Join-Path $PSScriptRoot $f) $Folder -Force
    Unblock-File (Join-Path $Folder $f)
}
"Installed in $Folder"

$desktop = [Environment]::GetFolderPath('Desktop')
$shortcut = Join-Path $desktop 'Bigger Picture.lnk'

# Versions up to 0.6 were called TV Mode. Their shortcut gets the new name, on an update too.
$old = Join-Path $desktop 'TV Mode.lnk'
if (Test-Path $old) {
    try {
        if ((New-Object -ComObject WScript.Shell).CreateShortcut($old).TargetPath -eq $exe) {
            if (Test-Path $shortcut) { Remove-Item $old } else { Rename-Item $old 'Bigger Picture.lnk' }
        }
    }
    # A shortcut that cannot be renamed still works, so it does not stop the update.
    catch { "The shortcut kept its old name: $($_.Exception.Message)" }
}

if (-not $NoShortcut) {
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    $link.TargetPath = $exe
    $link.WorkingDirectory = $Folder
    $link.IconLocation = Join-Path $Folder 'TV Mode.ico'
    $link.Save()
    'Added Bigger Picture to the desktop.'
}

$steamOpen = [bool](Get-Process steam -ErrorAction SilentlyContinue)
if ($NoSteamLayout) { $SteamLayout = $false }
elseif (-not $SteamLayout) {
    if (-not $steamOpen) { $SteamLayout = $true }
    elseif (-not $NoPrompt) {
        $SteamLayout = (Read-Host 'Install the controller buttons in Steam now? Steam will close and reopen. (y/n)') -match '^[ys]'
    }
}
$layoutDone = $false
if ($SteamLayout) {
    # A Steam that cannot be changed now (a game is running, or it is not set up) does not stop the install.
    try { & (Join-Path $Folder 'Apply-SteamLayout.ps1'); $layoutDone = $true }
    catch { "Controller buttons not installed: $($_.Exception.Message)" }
}
if (-not $layoutDone) { 'To install the controller buttons later, open Bigger Picture and press Install beside "Steam controller layout".' }

# Through Explorer, so it starts as if you had opened it yourself.
if (-not $NoStart) { explorer.exe $exe }
