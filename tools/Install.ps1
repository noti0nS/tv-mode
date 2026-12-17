# Installs or updates TV Mode: copies it to a folder, adds a desktop shortcut and opens it.
#   -Folder <path>  where to put it (default: TVMode in your user folder)
#   -SteamLayout    also install the controller buttons; closes and reopens Steam
#   -NoPrompt       ask nothing (for scripts and AI assistants)
#   -NoShortcut     no desktop shortcut
#   -NoStart        do not open it at the end
param([string]$Folder = (Join-Path $env:USERPROFILE 'TVMode'), [switch]$SteamLayout, [switch]$NoPrompt, [switch]$NoShortcut, [switch]$NoStart)
$ErrorActionPreference = 'Stop'
$exe = Join-Path $Folder 'TV Mode.exe'

# Closing it from its icon puts the screens and sound back; ending the process would not.
if (Get-Process 'TV Mode' -ErrorAction SilentlyContinue | Where-Object { -not $_.Path -or $_.Path -eq $exe }) {
    throw 'TV Mode is open. Right-click its icon beside the clock, choose Quit, then run this again.'
}

New-Item -ItemType Directory -Force $Folder | Out-Null
# settings.json is never in the package, so an update keeps your choices.
foreach ($f in 'TV Mode.exe', 'TV Mode.ico', 'Apply-SteamLayout.ps1', 'AGENTS.md', 'README.md', 'THIRD-PARTY-LICENSES.txt') {
    Copy-Item (Join-Path $PSScriptRoot $f) $Folder -Force
    Unblock-File (Join-Path $Folder $f)
}
"Installed in $Folder"

if (-not $NoShortcut) {
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path ([Environment]::GetFolderPath('Desktop')) 'TV Mode.lnk'))
    $link.TargetPath = $exe
    $link.WorkingDirectory = $Folder
    $link.IconLocation = Join-Path $Folder 'TV Mode.ico'
    $link.Save()
    'Added TV Mode to the desktop.'
}

if (-not $SteamLayout -and -not $NoPrompt) {
    $SteamLayout = (Read-Host 'Install the controller buttons in Steam now? Steam will close and reopen. (y/n)') -match '^[ys]'
}
if ($SteamLayout) { & (Join-Path $Folder 'Apply-SteamLayout.ps1') }
else { 'Controller buttons not installed. To do it later, run Apply-SteamLayout.ps1 from that folder.' }

# Through Explorer, so it starts as if you had opened it yourself.
if (-not $NoStart) { explorer.exe $exe }
