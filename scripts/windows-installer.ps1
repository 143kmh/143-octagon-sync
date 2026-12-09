$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:OS -ne 'Windows_NT') { throw 'Windows runner required' }
Set-Location (Join-Path $PSScriptRoot '..')
$root = (Get-Location).Path
$iscc = Join-Path ([Environment]::GetEnvironmentVariable('ProgramFiles(x86)')) 'Inno Setup 6\ISCC.exe'
if (-not (Test-Path -LiteralPath $iscc)) { throw 'Install Inno Setup 6 before building the Windows installer' }
$version = python -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["package"]["version"])'
if ($LASTEXITCODE -ne 0 -or $version -notmatch '^\d+\.\d+\.\d+
$binary = Join-Path $root 'target\release\octagon-sync.exe'
if (-not (Test-Path -LiteralPath $binary)) { throw 'Build the production GUI first' }
$binaryText = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($binary))
if (-not $binaryText.Contains('https://143aim.club/api/octagon/desktop') -or
    $binaryText.Contains('http://127.0.0.1:14380/api/octagon/desktop')) { throw 'Wrong client endpoint' }
& $iscc "/DReleaseVersion=$version" 'installer\windows\octagon-sync.iss'
if ($LASTEXITCODE -ne 0) { throw "Inno Setup compiler failed: $LASTEXITCODE" }
$setup = Join-Path $root 'dist\release\octagon-sync-windows-x64-setup.exe'
if ((Get-AuthenticodeSignature -FilePath $setup).Status -ne 'NotSigned') {
    throw 'Unexpected signing status. Review and document any Authenticode changes before distribution.'
}
$fixture = Join-Path ([IO.Path]::GetTempPath()) ('octagon-installer-' + [guid]::NewGuid().ToString('N'))
$install = Join-Path $env:LOCALAPPDATA 'Programs\143 Octagon Sync'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) '143 Octagon Sync.lnk'
$registry = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{6B8664B4-1FCD-4AF4-BE25-D11E989226D8}_is1'
$startup = Join-Path ([Environment]::GetFolderPath('Startup')) '143 Octagon Sync.lnk'
if ((Test-Path $install) -or (Test-Path "HKCU:\$registry") -or (Test-Path $menu)) {
    throw 'Run the installer smoke test only on a clean Windows test user'
}
try {
    $normal = Join-Path $fixture 'Steam\steamapps\common\Aimbeast\Aimbeast\Trainer\Statistics\Normal'
    New-Item -ItemType Directory -Path $normal -Force | Out-Null
    $r = Start-Process -FilePath $setup -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART' -Wait -PassThru
    if ($r.ExitCode -ne 0) { throw "Installer exit code: $($r.ExitCode)" }
    $installed = Join-Path $install 'octagon-sync.exe'
    $uninstaller = Join-Path $install 'unins000.exe'
    if ((Get-FileHash $binary).Hash -ne (Get-FileHash $installed).Hash) { throw 'Installed executable hash mismatch' }
    if (!(Test-Path "HKCU:\$registry") -or (Test-Path "HKLM:\$registry")) { throw 'Expected only a per-user uninstall entry' }
    if (!(Test-Path $menu) -or (Test-Path $startup)) { throw 'Unexpected Start Menu or Startup state' }
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($menu)
    if ($shortcut.TargetPath -ne $installed) { throw 'Broken Start Menu shortcut' }
    $located = & $installed locate (Join-Path $fixture 'Steam')
    if ($LASTEXITCODE -ne 0 -or (Get-Item -LiteralPath $located).FullName -ne (Get-Item -LiteralPath $normal).FullName) {
        throw 'Installed executable failed to discover synthetic Aimbeast'
    }
    $r = Start-Process -FilePath $uninstaller -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART' -Wait -PassThru
    if ($r.ExitCode -ne 0 -or (Test-Path $installed) -or (Test-Path $menu) -or (Test-Path "HKCU:\$registry")) {
        throw 'Uninstall did not remove all installed entry points'
    }
    if (!(Test-Path $normal)) { throw 'User game fixture was touched' }
    $hash = (Get-FileHash -Algorithm SHA256 $setup).Hash.ToLowerInvariant()
    Set-Content -Encoding ascii -Path "$setup.sha256" -Value "$hash  octagon-sync-windows-x64-setup.exe"
    Write-Output "Verified Windows installer installation, installed binary, Steam discovery, and uninstall. SHA-256: $hash"
}
finally {
    if (Test-Path $fixture) { Remove-Item -Recurse -Force -LiteralPath $fixture }
}
) { throw 'Expected a stable package version' }
$binary = Join-Path $root 'target\release\octagon-sync.exe'
if (-not (Test-Path -LiteralPath $binary)) { throw 'Build the production GUI first' }
$binaryText = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($binary))
if (-not $binaryText.Contains('https://143aim.club/api/octagon/desktop') -or
    $binaryText.Contains('http://127.0.0.1:14380/api/octagon/desktop')) { throw 'Wrong client endpoint' }
& $iscc "/DReleaseVersion=$version" 'installer\windows\octagon-sync.iss'
if ($LASTEXITCODE -ne 0) { throw "Inno Setup compiler failed: $LASTEXITCODE" }
$setup = Join-Path $root 'dist\release\octagon-sync-windows-x64-setup.exe'
if ((Get-AuthenticodeSignature -FilePath $setup).Status -ne 'NotSigned') {
    throw 'Unexpected signing status. Review and document any Authenticode changes before distribution.'
}
$fixture = Join-Path ([IO.Path]::GetTempPath()) ('octagon-installer-' + [guid]::NewGuid().ToString('N'))
$install = Join-Path $env:LOCALAPPDATA 'Programs\143 Octagon Sync'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) '143 Octagon Sync.lnk'
$registry = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{6B8664B4-1FCD-4AF4-BE25-D11E989226D8}_is1'
$startup = Join-Path ([Environment]::GetFolderPath('Startup')) '143 Octagon Sync.lnk'
if ((Test-Path $install) -or (Test-Path "HKCU:\$registry") -or (Test-Path $menu)) {
    throw 'Run the installer smoke test only on a clean Windows test user'
}
try {
    $normal = Join-Path $fixture 'Steam\steamapps\common\Aimbeast\Aimbeast\Trainer\Statistics\Normal'
    New-Item -ItemType Directory -Path $normal -Force | Out-Null
    $r = Start-Process -FilePath $setup -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART' -Wait -PassThru
    if ($r.ExitCode -ne 0) { throw "Installer exit code: $($r.ExitCode)" }
    $installed = Join-Path $install 'octagon-sync.exe'
    $uninstaller = Join-Path $install 'unins000.exe'
    if ((Get-FileHash $binary).Hash -ne (Get-FileHash $installed).Hash) { throw 'Installed executable hash mismatch' }
    if (!(Test-Path "HKCU:\$registry") -or (Test-Path "HKLM:\$registry")) { throw 'Expected only a per-user uninstall entry' }
    if (!(Test-Path $menu) -or (Test-Path $startup)) { throw 'Unexpected Start Menu or Startup state' }
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($menu)
    if ($shortcut.TargetPath -ne $installed) { throw 'Broken Start Menu shortcut' }
    $located = & $installed locate (Join-Path $fixture 'Steam')
    if ($LASTEXITCODE -ne 0 -or (Get-Item -LiteralPath $located).FullName -ne (Get-Item -LiteralPath $normal).FullName) {
        throw 'Installed executable failed to discover synthetic Aimbeast'
    }
    $r = Start-Process -FilePath $uninstaller -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART' -Wait -PassThru
    if ($r.ExitCode -ne 0 -or (Test-Path $installed) -or (Test-Path $menu) -or (Test-Path "HKCU:\$registry")) {
        throw 'Uninstall did not remove all installed entry points'
    }
    if (!(Test-Path $normal)) { throw 'User game fixture was touched' }
    $hash = (Get-FileHash -Algorithm SHA256 $setup).Hash.ToLowerInvariant()
    Set-Content -Encoding ascii -Path "$setup.sha256" -Value "$hash  octagon-sync-windows-x64-setup.exe"
    Write-Output "Verified Windows installer installation, installed binary, Steam discovery, and uninstall. SHA-256: $hash"
}
finally {
    if (Test-Path $fixture) { Remove-Item -Recurse -Force -LiteralPath $fixture }
}
