# Builds the release zip in target\package.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root
$meta = cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
$version = ($meta.packages | Where-Object name -eq 'tv-mode').version

# RUSTFLAGS replaces the flags in .cargo\config.toml, so crt-static is repeated.
# The remaps keep this PC's user name and folders out of the program.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$env:CARGO_ENCODED_RUSTFLAGS = @('-C', 'target-feature=+crt-static', "--remap-path-prefix=$env:USERPROFILE=~", "--remap-path-prefix=$(rustc --print sysroot)=rust",
    "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$root=tv-mode") -join [char]0x1f
cargo build --release --locked --target-dir target\dist
if ($LASTEXITCODE) { throw 'The build failed.' }

# No version in the name, so the "latest" download link never changes.
$name = 'TV-Mode-windows-x64'
$out = "$root\target\package\$name"
Remove-Item "$root\target\package" -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory $out | Out-Null
Copy-Item target\dist\release\tv-mode.exe "$out\TV Mode.exe"
Copy-Item assets\bigger-picture.ico "$out\TV Mode.ico"
Copy-Item steam\Apply-SteamLayout.ps1, tools\Install.cmd, tools\Install.ps1, README.md, AGENTS.md $out

# The licences of everything compiled in.
$used = cargo tree --locked -e normal --target x86_64-pc-windows-msvc --prefix none --format '{p}' | ForEach-Object { ($_ -split ' ')[0..1] -join ' ' } | Sort-Object -Unique
$text = [Text.StringBuilder]::new("Bigger Picture includes the software and fonts below.`r`n")
$missing = @()
foreach ($p in $meta.packages | Where-Object { "$($_.name) v$($_.version)" -in $used -and $_.name -ne 'tv-mode' } | Sort-Object name) {
    $dir = Split-Path $p.manifest_path
    $files = @(Get-ChildItem $dir -File | Where-Object Name -match '^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE)')
    if (-not $files -and $p.source -like 'git+*') {
        for ($up = Split-Path $dir; $up -and -not $files -and $up -like "$cargoHome*"; $up = Split-Path $up) { $files = @(Get-ChildItem $up -File | Where-Object Name -match '^(LICEN[SC]E|COPYING|NOTICE)') }
    }
    if (-not $files) { $missing += "$($p.name) ($($p.license))" }
    [void]$text.AppendLine("`r`n======== $($p.name) $($p.version) | $($p.license) | $($p.repository)")
    foreach ($f in $files) { [void]$text.AppendLine([IO.File]::ReadAllText($f.FullName)) }
}
foreach ($f in Get-ChildItem assets\fonts\*-LICENSE.txt) { [void]$text.AppendLine("`r`n======== Font: $($f.BaseName -replace '-LICENSE')`r`n" + [IO.File]::ReadAllText($f.FullName)) }
[IO.File]::WriteAllText("$out\THIRD-PARTY-LICENSES.txt", $text.ToString())
if ($missing) { "No licence file in the package source (licence name listed instead): $($missing -join ', ')" }

$zip = "$root\target\package\$name.zip"
Compress-Archive $out $zip
"$((Get-FileHash $zip).Hash.ToLower())  $name.zip" | Set-Content "$zip.sha256"
"Version $version"
Get-Content "$zip.sha256"
