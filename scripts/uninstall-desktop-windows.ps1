<#
.SYNOPSIS
  Uninstall Jarvis Desktop on Windows.

.DESCRIPTION
  Undoes scripts/install-desktop-windows.ps1, but keeps your data:
    1. Quit Jar-vis
    2. jarvis-setup uninstall: a last memory backup, the memory containers stopped and removed,
       and Jar-vis's agents, skills and memory tools taken out of OpenCode's global config
    3. Remove the app (%LOCALAPPDATA%\Jar-vis) with its own uninstaller
  The data folder (notes, memory database and backups, models) and the settings folder
  (%APPDATA%\jarvis) stay; the last lines say where they are. Delete them by hand if you
  no longer want them. Re-running the installer later picks them up again.

  Each line starts with OK, FIXED, ACTION NEEDED or INFO, like the installer.
  scripts/uninstall-desktop-macos.sh does the same on macOS.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\uninstall-desktop-windows.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$script:Failures = 0

function Write-Result {
    param([ValidateSet('OK', 'FIXED', 'ACTION NEEDED', 'INFO')][string]$Status, [string]$Name, [string]$Detail = '')
    if ($Status -eq 'ACTION NEEDED') { $script:Failures++ }
    $color = @{ 'OK' = 'Green'; 'FIXED' = 'Cyan'; 'ACTION NEEDED' = 'Yellow'; 'INFO' = 'Gray' }[$Status]
    $line = '{0,-14} {1}' -f $Status, $Name
    if ($Detail) { $line += " - $Detail" }
    Write-Host $line -ForegroundColor $color
}

$RepoRoot = Split-Path -Parent $PSScriptRoot
$InstallDir = Join-Path $env:LOCALAPPDATA 'Jar-vis'
$InstalledExe = Join-Path $InstallDir 'jar-vis.exe'
$Uninstaller = Join-Path $InstallDir 'uninstall.exe'
# The installed copy goes away in step 3, so prefer the one built in the clone.
$SetupExe = @(
    (Join-Path $RepoRoot 'assistant\app\src-tauri\target\release\jarvis-setup.exe'),
    (Join-Path $InstallDir 'jarvis-setup.exe')
) | Where-Object { Test-Path $_ } | Select-Object -First 1

function Step-Quit {
    Write-Host "`n[1] Quit Jar-vis" -ForegroundColor White
    $running = @(Get-Process jar-vis -ErrorAction SilentlyContinue)
    if ($running.Count -eq 0) { Write-Result OK 'Jar-vis' 'not running'; return $true }
    foreach ($p in $running) {
        $p.CloseMainWindow() | Out-Null
        if (-not $p.WaitForExit(5000)) {
            Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
            $p.WaitForExit(5000) | Out-Null
        }
    }
    # A process that was just stopped can stay listed for a moment.
    for ($i = 0; $i -lt 10; $i++) {
        $left = @(Get-Process jar-vis -ErrorAction SilentlyContinue | Where-Object { -not $_.HasExited })
        if ($left.Count -eq 0) { Write-Result FIXED 'Jar-vis' 'closed'; return $true }
        Start-Sleep -Seconds 1
    }
    Write-Result 'ACTION NEEDED' 'Jar-vis' 'it is still running; quit it from the tray and re-run'
    return $false
}

function Step-Setup {
    Write-Host "`n[2] Memory and OpenCode (jarvis-setup uninstall)" -ForegroundColor White
    if (-not $SetupExe) {
        Write-Result 'ACTION NEEDED' 'jarvis-setup' ('not found; build it with: cargo build --release --bin jarvis-setup ' +
            '(in assistant\app\src-tauri), or follow the manual steps under Uninstall in INSTALL.md')
        return $false
    }
    $saved = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try { & $SetupExe uninstall 2>&1 | ForEach-Object { "$_" } | Out-Host }
    finally { $ErrorActionPreference = $saved }
    if ($LASTEXITCODE -ne 0) { $script:Failures++; return $false }
    return $true
}

function Step-RemoveApp {
    Write-Host "`n[3] Remove the app" -ForegroundColor White
    if (-not (Test-Path $InstalledExe) -and -not (Test-Path $Uninstaller)) {
        Remove-Item (Join-Path $InstallDir '.installed-from') -Force -ErrorAction SilentlyContinue
        if ((Test-Path $InstallDir) -and -not (Get-ChildItem -Force $InstallDir)) { Remove-Item $InstallDir -Force }
        Write-Result OK 'app' 'not installed'
        return
    }
    if (-not (Test-Path $Uninstaller)) {
        Write-Result 'ACTION NEEDED' 'app' "no uninstaller in $InstallDir; remove Jar-vis in Settings > Apps"
        return
    }
    # OpenCode may still run the work tools from the install folder, which would keep their file there.
    Get-Process jarvis-work -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and $_.Path.StartsWith($InstallDir, [StringComparison]::OrdinalIgnoreCase) } |
        ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
    # The NSIS uninstaller copies itself to a temporary folder and returns at once; wait for the files to go.
    Start-Process -FilePath $Uninstaller -ArgumentList '/S' -Wait | Out-Null
    for ($i = 0; $i -lt 30 -and (Test-Path $InstalledExe); $i++) { Start-Sleep -Seconds 1 }
    if (Test-Path $InstalledExe) {
        Write-Result 'ACTION NEEDED' 'app' "still in $InstallDir; remove Jar-vis in Settings > Apps"
        return
    }
    # The installer script's stamp is not the NSIS uninstaller's to remove.
    Remove-Item (Join-Path $InstallDir '.installed-from') -Force -ErrorAction SilentlyContinue
    if (-not (Get-ChildItem -Force $InstallDir -ErrorAction SilentlyContinue)) { Remove-Item $InstallDir -Force -ErrorAction SilentlyContinue }
    Write-Result FIXED 'app' "removed from $InstallDir"
}

Write-Host 'Jarvis Desktop uninstaller for Windows' -ForegroundColor White
if (Step-Quit) {
    # The app goes even if memory or OpenCode need a hand, so the steps can be finished one at a time.
    Step-Setup | Out-Null
    Step-RemoveApp
}

if ($script:Failures -gt 0) {
    Write-Host "`n$($script:Failures) item(s) need action. Fix them and re-run this script." -ForegroundColor Yellow
    exit 1
}
Write-Host "`nJarvis Desktop is uninstalled. Your data and settings are kept (see the INFO lines above)." -ForegroundColor Green
exit 0
