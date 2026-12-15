# Builds and installs the app, then creates its shortcuts. Close the app first.
$ErrorActionPreference = 'Stop'
cargo install --path $PSScriptRoot --locked --force
if ($LASTEXITCODE) { exit 1 }
$exe = "$env:USERPROFILE\.cargo\bin\ytm-rust.exe"
$shell = New-Object -ComObject WScript.Shell
foreach ($folder in 'Desktop', 'Programs') {
    $link = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath($folder)) 'YTM Rust.lnk'))
    $link.TargetPath = $exe
    $link.Save()
    "Shortcut: $($link.FullName)"
}
