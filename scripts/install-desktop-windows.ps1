<#
.SYNOPSIS
  Install or check Jarvis Desktop on Windows.

.DESCRIPTION
  Idempotent: every step checks before it acts, so the script can be re-run at any time
  (also to upgrade after `git pull`). Each line starts with one of:
    OK              already in place
    FIXED           was missing or outdated, and this script set it up
    ACTION NEEDED   the user (or the agent driving this script) must do something; the line says what
    INFO            for information only

  Steps:
    1. Prerequisites: Windows 11 x64, Visual Studio C++ tools, Rust, Node.js, CMake, LLVM 20, Docker, OpenCode
    2. Build the app and jarvis-setup (release)
    3. Install the app for this user (%LOCALAPPDATA%\Jar-vis)
    4. Set up Jar-vis with jarvis-setup: data and projects folders, config, memory in Docker,
       speech models, agents and memory tools in OpenCode
    5. Smoke test (jarvis-setup check): config, memory, models, OpenCode, a speech round trip
    6. Launch, and list what is left for the user

  The same numbered steps exist in scripts/install-desktop-macos.sh. Keep both scripts,
  INSTALL.md and the smoke test in step with each other (see AGENTS.md).

.PARAMETER DataDir
  The Jar-vis data folder (notes, memory database, models). Default: the folder already
  configured, else <projects>\jar-vis-data. An existing data folder is reused as it is.

.PARAMETER ProjectsDir
  Where new voice sessions start, usually where your repositories are. Default: the folder
  already configured, else ~\projects or C:\projects.

.PARAMETER NoMemory
  Leave memory (Docker) off. Jarvis then keeps notes only.

.PARAMETER NoLaunch
  Do not start Jar-vis at the end.

.PARAMETER CheckOnly
  Report only; change nothing. scripts/doctor-desktop-windows.ps1 runs this.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install-desktop-windows.ps1
.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install-desktop-windows.ps1 -DataDir D:\jarvis-data -ProjectsDir D:\code
#>
[CmdletBinding()]
param(
    [string]$DataDir,
    [string]$ProjectsDir,
    [switch]$NoMemory,
    [switch]$NoLaunch,
    [switch]$CheckOnly
)

$ErrorActionPreference = 'Stop'
$script:Failures = 0

# whisper-rs-sys pins bindgen 0.71, which turns some whisper.cpp structs into empty
# placeholders with libclang 23 ("attempt to compute 1_usize - 264_usize"). Keep LLVM
# on a release line that bindgen 0.71 supports until whisper-rs moves to a newer bindgen.
$LlvmVersion = '20.1.8'

function Write-Result {
    param([ValidateSet('OK', 'FIXED', 'ACTION NEEDED', 'INFO')][string]$Status, [string]$Name, [string]$Detail = '')
    $color = @{ 'OK' = 'Green'; 'FIXED' = 'Cyan'; 'ACTION NEEDED' = 'Yellow'; 'INFO' = 'Gray' }[$Status]
    if ($Status -eq 'ACTION NEEDED') { $script:Failures++ }
    $line = "{0,-14} {1}" -f $Status, $Name
    if ($Detail) { $line += " - $Detail" }
    Write-Host $line -ForegroundColor $color
}

# winget installs change PATH in the registry; reload it so later checks see the new tools.
function Update-SessionPath {
    $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $user = [Environment]::GetEnvironmentVariable('Path', 'User')
    $cargo = Join-Path $env:USERPROFILE '.cargo\bin'
    $env:Path = (@($machine, $user, $cargo) | Where-Object { $_ }) -join ';'
}

# Run a native command and capture stdout+stderr as text. Windows PowerShell 5.1 turns a
# native command's stderr into terminating errors under ErrorActionPreference 'Stop'.
function Invoke-Quiet {
    param([scriptblock]$Command)
    $saved = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try { return (& $Command 2>&1 | ForEach-Object { "$_" }) -join "`n" }
    finally { $ErrorActionPreference = $saved }
}

function Get-ToolVersion {
    param([string]$Command, [string[]]$Arguments = @('--version'))
    $cmd = Get-Command $Command -ErrorAction SilentlyContinue
    if (-not $cmd) { return $null }
    $out = Invoke-Quiet { & $cmd.Source @Arguments }
    if ($LASTEXITCODE -ne 0 -or -not $out) { return $null }
    return $out.Split("`n")[0].Trim()
}

function Install-WingetPackage {
    param([string]$Id, [string]$Name, [string]$Version)
    Write-Host "  installing $Name with winget ($Id$(if ($Version) { " $Version" }))..." -ForegroundColor Gray
    $versionArgs = if ($Version) { @('--version', $Version, '--force') } else { @() }
    & winget install --id $Id --exact --silent --accept-source-agreements --accept-package-agreements @versionArgs | Out-Host
    # -1978335189: already installed (winget reports it as an error code).
    if ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne -1978335189) {
        throw "winget install $Id failed with exit code $LASTEXITCODE"
    }
    Update-SessionPath
}

# Check a tool; install it with winget when missing (unless -CheckOnly).
function Confirm-Tool {
    param([string]$Name, [scriptblock]$Probe, [string]$WingetId, [string]$Hint, [string]$Version)
    $found = & $Probe
    if ($found) { Write-Result OK $Name $found; return $true }
    if ($CheckOnly -or -not $WingetId) { Write-Result 'ACTION NEEDED' $Name $Hint; return $false }
    try {
        Install-WingetPackage -Id $WingetId -Name $Name -Version $Version
    } catch {
        Write-Result 'ACTION NEEDED' $Name "$($_.Exception.Message). $Hint"
        return $false
    }
    $found = & $Probe
    if ($found) { Write-Result FIXED $Name $found; return $true }
    Write-Result 'ACTION NEEDED' $Name "installed, but not found yet. Open a new terminal and re-run. $Hint"
    return $false
}

function Step-Prerequisites {
    Write-Host "`n[1] Prerequisites" -ForegroundColor White

    # Windows 11 x64
    $os = Get-CimInstance Win32_OperatingSystem
    $build = [int]$os.BuildNumber
    if ($build -ge 22000 -and [Environment]::Is64BitOperatingSystem) {
        Write-Result OK 'Windows 11 x64' "build $build"
    } else {
        Write-Result 'ACTION NEEDED' 'Windows 11 x64' "found build $build; Jarvis Desktop supports Windows 11 x64"
    }

    # whisper.cpp's CMake build writes MSBuild logs about 185 characters below the checkout, and
    # MSBuild's file tracker fails past Windows' 260-character path limit.
    $repo = Split-Path -Parent $PSScriptRoot
    if ($repo.Length -le 70) {
        Write-Result OK 'checkout path length' "$($repo.Length) characters"
    } else {
        Write-Result 'ACTION NEEDED' 'checkout path length' "$repo is $($repo.Length) characters; the build needs 70 or fewer. Clone to a shorter path such as C:\src\jar-vis"
    }

    if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
        Write-Result 'ACTION NEEDED' 'winget' 'install "App Installer" from the Microsoft Store, then re-run'
        return
    }
    Write-Result OK 'winget' (Get-ToolVersion winget)
    Update-SessionPath

    # Visual Studio C++ build tools and a Windows SDK (needed by Rust's MSVC target, whisper.cpp and sherpa-onnx)
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $vs = if (Test-Path $vswhere) {
        & $vswhere -products * -latest -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property displayName
    }
    if ($vs) {
        Write-Result OK 'Visual Studio C++ tools' $vs
    } else {
        Write-Result 'ACTION NEEDED' 'Visual Studio C++ tools' 'install Visual Studio or Build Tools with the "Desktop development with C++" workload'
    }
    $sdk = Get-ChildItem (Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\Include') -ErrorAction SilentlyContinue |
        Sort-Object Name | Select-Object -Last 1 -ExpandProperty Name
    if ($sdk) { Write-Result OK 'Windows SDK' $sdk } else { Write-Result 'ACTION NEEDED' 'Windows SDK' 'add a Windows 10/11 SDK in the Visual Studio Installer' }

    # Rust (MSVC toolchain)
    $rustOk = Confirm-Tool 'Rust (rustup)' { Get-ToolVersion rustup } 'Rustlang.Rustup' 'install from https://rustup.rs'
    if ($rustOk) {
        $toolchain = (Invoke-Quiet { rustup default }).Trim()
        if ($toolchain -match 'stable-x86_64-pc-windows-msvc') {
            Write-Result OK 'Rust stable MSVC toolchain' (Get-ToolVersion rustc)
        } elseif ($CheckOnly) {
            Write-Result 'ACTION NEEDED' 'Rust stable MSVC toolchain' "default is '$toolchain'; run: rustup default stable-x86_64-pc-windows-msvc"
        } else {
            & rustup default stable-x86_64-pc-windows-msvc | Out-Host
            Write-Result FIXED 'Rust stable MSVC toolchain' (Get-ToolVersion rustc)
        }
    }

    # Node.js 22+
    $null = Confirm-Tool 'Node.js 22+' {
        $v = Get-ToolVersion node
        if ($v -and [int]($v.TrimStart('v').Split('.')[0]) -ge 22) { $v }
    } 'OpenJS.NodeJS.LTS' 'install Node.js 22 or newer from https://nodejs.org'

    # CMake (whisper.cpp)
    $null = Confirm-Tool 'CMake' { Get-ToolVersion cmake } 'Kitware.CMake' 'install from https://cmake.org/download'

    # LLVM / libclang (bindgen for whisper-rs) and LIBCLANG_PATH
    $llvmBin = Join-Path $env:ProgramFiles 'LLVM\bin'
    $llvmMajor = $LlvmVersion.Split('.')[0]
    $llvmOk = Confirm-Tool "LLVM $llvmMajor (libclang)" {
        if (Test-Path (Join-Path $llvmBin 'libclang.dll')) {
            $v = Get-ToolVersion (Join-Path $llvmBin 'clang.exe')
            if ($v -match "clang version $llvmMajor\.") { $v }
        }
    } 'LLVM.LLVM' "install LLVM ${LlvmVersion}: winget install LLVM.LLVM --version $LlvmVersion --force" $LlvmVersion
    if ($llvmOk) {
        $current = [Environment]::GetEnvironmentVariable('LIBCLANG_PATH', 'User')
        if (-not $current) { $current = [Environment]::GetEnvironmentVariable('LIBCLANG_PATH', 'Machine') }
        if ($current -and (Test-Path (Join-Path $current 'libclang.dll'))) {
            Write-Result OK 'LIBCLANG_PATH' $current
        } elseif ($CheckOnly) {
            Write-Result 'ACTION NEEDED' 'LIBCLANG_PATH' "set the user variable LIBCLANG_PATH to $llvmBin"
        } else {
            [Environment]::SetEnvironmentVariable('LIBCLANG_PATH', $llvmBin, 'User')
            Write-Result FIXED 'LIBCLANG_PATH' "$llvmBin (new terminals pick it up)"
        }
        $env:LIBCLANG_PATH = $llvmBin
    }

    # Docker Desktop (memory services). Not installed automatically: the user chooses its backend
    # (the per-user default, Docker VMM, needs no admin rights or WSL) and accepts its licence.
    $docker = Get-ToolVersion docker
    if (-not $docker) {
        Write-Result 'ACTION NEEDED' 'Docker Desktop' 'install Docker Desktop (per-user with Docker VMM is fine), start it, then re-run'
    } else {
        $null = Invoke-Quiet { docker info --format '{{.ServerVersion}}' }
        if ($LASTEXITCODE -eq 0) { Write-Result OK 'Docker Desktop' $docker }
        else { Write-Result 'ACTION NEEDED' 'Docker Desktop' "$docker is installed but the engine is not running; start Docker Desktop" }
    }

    # OpenCode 2.x, its background service and a signed-in provider
    $opencode = Get-ToolVersion opencode
    if (-not $opencode) {
        Write-Result 'ACTION NEEDED' 'OpenCode 2.x' 'install OpenCode 2.x from https://opencode.ai, then run: opencode auth login'
    } elseif ($opencode -notmatch 'v?2\.') {
        Write-Result 'ACTION NEEDED' 'OpenCode 2.x' "found '$opencode'; Jarvis needs OpenCode 2.x"
    } else {
        Write-Result OK 'OpenCode 2.x' $opencode
        $service = Join-Path $env:USERPROFILE '.local\state\opencode\service.json'
        if (Test-Path $service) { Write-Result OK 'OpenCode background service' 'service.json found' }
        else { Write-Result INFO 'OpenCode background service' 'not started yet; Jarvis starts it on launch (or run: opencode service start)' }
    }
}

$RepoRoot = Split-Path -Parent $PSScriptRoot
$AppDir = Join-Path $RepoRoot 'assistant\app'
$TauriDir = Join-Path $AppDir 'src-tauri'
$ReleaseDir = Join-Path $TauriDir 'target\release'
$SetupExe = Join-Path $ReleaseDir 'jarvis-setup.exe'
$InstallDir = Join-Path $env:LOCALAPPDATA 'Jar-vis'
$InstalledExe = Join-Path $InstallDir 'jar-vis.exe'

# Run a native command with its output shown; throw when it fails.
function Invoke-Native {
    param([string]$What, [scriptblock]$Command)
    $saved = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try { & $Command 2>&1 | ForEach-Object { "  $_" } | Out-Host }
    finally { $ErrorActionPreference = $saved }
    if ($LASTEXITCODE -ne 0) { throw "$What failed with exit code $LASTEXITCODE" }
}

# True when any file under $Paths is newer than $Target (or $Target is missing).
function Test-Outdated {
    param([string]$Target, [string[]]$Paths)
    if (-not (Test-Path $Target)) { return $true }
    $built = (Get-Item $Target).LastWriteTimeUtc
    foreach ($path in $Paths) {
        $newer = Get-ChildItem $path -Recurse -File -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -notmatch '\\(target|node_modules|dist)\\' -and $_.LastWriteTimeUtc -gt $built } |
            Select-Object -First 1
        if ($newer) { return $true }
    }
    return $false
}

function Step-Build {
    Write-Host "`n[2] Build" -ForegroundColor White
    $sources = @(
        (Join-Path $AppDir 'src'), (Join-Path $AppDir 'package.json'), (Join-Path $AppDir 'package-lock.json'),
        (Join-Path $TauriDir 'src'), (Join-Path $TauriDir 'Cargo.toml'), (Join-Path $TauriDir 'Cargo.lock'),
        (Join-Path $TauriDir 'resources'), (Join-Path $TauriDir 'tauri.conf.json'),
        (Join-Path $RepoRoot 'assistant\agents'), (Join-Path $RepoRoot 'assistant\skills'), (Join-Path $RepoRoot 'assistant\pets')
    )
    $installer = Get-ChildItem (Join-Path $ReleaseDir 'bundle\nsis') -Filter '*-setup.exe' -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime | Select-Object -Last 1
    $outdated = (-not $installer) -or (-not (Test-Path $SetupExe)) -or (Test-Outdated $installer.FullName $sources)
    if (-not $outdated) { Write-Result OK 'app build' $installer.Name; return $true }
    if ($CheckOnly) { Write-Result 'ACTION NEEDED' 'app build' 'missing or older than the sources; run the installer'; return $false }
    try {
        Push-Location $AppDir
        $lock = Join-Path $AppDir 'node_modules\.package-lock.json'
        if (-not (Test-Path $lock) -or ((Get-Item $lock).LastWriteTimeUtc -lt (Get-Item (Join-Path $AppDir 'package-lock.json')).LastWriteTimeUtc)) {
            Write-Host '  npm ci...' -ForegroundColor Gray
            Invoke-Native 'npm ci' { npm ci --no-audit --no-fund }
        }
        # Cargo 1.100 no longer creates deps before build scripts run; sherpa-rs-sys copies DLLs there.
        New-Item -ItemType Directory -Force (Join-Path $ReleaseDir 'deps') | Out-Null
        # The installer bundles sherpa-onnx's DLLs from target\release, and tauri build checks they exist
        # before it compiles. Only the first build lacks them; it compiles once more to put them there.
        if (-not (Test-Path (Join-Path $ReleaseDir 'sherpa-onnx-c-api.dll'))) {
            Write-Host '  first build: compiling the speech libraries...' -ForegroundColor Gray
            Push-Location $TauriDir
            try { Invoke-Native 'cargo build' { cargo build --release --bins } } finally { Pop-Location }
        }
        # tauri build builds the frontend, the app and jarvis-setup, then the installer, in one compile.
        # (A separate `cargo build` every time compiled the app twice: tauri builds with other settings.)
        Write-Host '  building the app and jarvis-setup, then the installer (about 10 minutes the first time)...' -ForegroundColor Gray
        Invoke-Native 'tauri build' { npx tauri build --bundles nsis --config src-tauri/bundle.windows.json }
    } catch {
        Write-Result 'ACTION NEEDED' 'app build' "$($_.Exception.Message). Fix the error above and re-run"
        return $false
    } finally { Pop-Location }
    $installer = Get-ChildItem (Join-Path $ReleaseDir 'bundle\nsis') -Filter '*-setup.exe' | Sort-Object LastWriteTime | Select-Object -Last 1
    Write-Result FIXED 'app build' $installer.Name
    return $true
}

function Stop-InstalledApp {
    $running = Get-Process jar-vis -ErrorAction SilentlyContinue
    foreach ($p in $running) {
        if ($p.Path -and ($p.Path -ieq $InstalledExe)) {
            Write-Result INFO 'Jar-vis' 'closing the running app to update it'
            $p.CloseMainWindow() | Out-Null
            if (-not $p.WaitForExit(5000)) {
                Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
                $p.WaitForExit(5000) | Out-Null
            }
        }
    }
    # A process that was just stopped can stay listed for a moment without a path.
    $other = $null
    for ($i = 0; $i -lt 10; $i++) {
        $other = @(Get-Process jar-vis -ErrorAction SilentlyContinue | Where-Object { -not $_.HasExited })
        if ($other.Count -eq 0) { break }
        Start-Sleep -Seconds 1
    }
    if ($other.Count -gt 0) {
        Write-Result 'ACTION NEEDED' 'Jar-vis' "another copy is running ($($other[0].Path)); quit it and re-run"
        return $false
    }
    Stop-WorkTools
    return $true
}

# OpenCode keeps the work tools (jarvis-work.exe) running, which would lock the file the installer replaces.
# They hold no state; OpenCode starts them again when jarvis-setup reloads it.
function Stop-WorkTools {
    $work = @(Get-Process jarvis-work -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($InstallDir, [StringComparison]::OrdinalIgnoreCase) })
    foreach ($p in $work) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; $p.WaitForExit(5000) | Out-Null }
    if ($work.Count -gt 0) { Write-Result INFO 'work tools' "stopped $($work.Count) running jarvis-work process(es) for the update" }
}

function Step-Install {
    Write-Host "`n[3] Install" -ForegroundColor White
    # The bundler patches the exe it packages, so compare installers: the stamp holds the hash
    # of the installer that was last run.
    $installer = Get-ChildItem (Join-Path $ReleaseDir 'bundle\nsis') -Filter '*-setup.exe' -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime | Select-Object -Last 1
    $stamp = Join-Path $InstallDir '.installed-from'
    $hash = if ($installer) { (Get-FileHash $installer.FullName).Hash } else { '' }
    if ((Test-Path $InstalledExe) -and $hash -and (Test-Path $stamp) -and ((Get-Content $stamp -Raw).Trim() -eq $hash)) {
        Write-Result OK 'app installed' $InstalledExe
        return $true
    }
    if ($CheckOnly) {
        if (Test-Path $InstalledExe) { Write-Result 'ACTION NEEDED' 'app installed' 'an older build is installed; run the installer' }
        else { Write-Result 'ACTION NEEDED' 'app installed' 'not installed; run the installer' }
        return $false
    }
    if (-not (Stop-InstalledApp)) { return $false }
    $proc = Start-Process -FilePath $installer.FullName -ArgumentList '/S' -Wait -PassThru
    if ($proc.ExitCode -ne 0 -or -not (Test-Path $InstalledExe)) {
        Write-Result 'ACTION NEEDED' 'app installed' "the installer exited with $($proc.ExitCode); run $($installer.FullName) by hand"
        return $false
    }
    Set-Content -Path $stamp -Value $hash -NoNewline
    Write-Result FIXED 'app installed' $InstalledExe
    return $true
}

# jarvis-setup prints its own OK / FIXED / ACTION NEEDED lines.
function Invoke-Setup {
    param([string[]]$Arguments)
    $saved = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try { & $SetupExe @Arguments 2>&1 | ForEach-Object { "$_" } | Out-Host }
    finally { $ErrorActionPreference = $saved }
    if ($LASTEXITCODE -ne 0) { $script:Failures++ }
}

function Step-Setup {
    Write-Host "`n[4] Jar-vis setup" -ForegroundColor White
    if (-not (Stop-InstalledApp)) { return }
    $arguments = @('setup')
    if ($DataDir) { $arguments += @('--data-dir', $DataDir) }
    if ($ProjectsDir) { $arguments += @('--projects-dir', $ProjectsDir) }
    if ($NoMemory) { $arguments += '--no-memory' }
    Invoke-Setup $arguments
}

function Step-SmokeTest {
    Write-Host "`n[5] Smoke test" -ForegroundColor White
    if (-not (Test-Path $SetupExe)) { Write-Result 'ACTION NEEDED' 'smoke test' 'jarvis-setup is not built yet; run the installer'; return }
    Invoke-Setup @('check')
}

function Step-Launch {
    Write-Host "`n[6] Launch" -ForegroundColor White
    $mic = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone' -ErrorAction SilentlyContinue
    if ($mic -and $mic.Value -eq 'Deny') {
        Write-Result 'ACTION NEEDED' 'microphone' 'Settings > Privacy & security > Microphone: turn on "Let desktop apps access your microphone"'
    } else {
        Write-Result OK 'microphone' 'desktop apps may use it'
    }
    if ($CheckOnly -or $NoLaunch) { return }
    if (Get-Process jar-vis -ErrorAction SilentlyContinue) { Write-Result OK 'Jar-vis' 'running'; return }
    Start-Process -FilePath $InstalledExe
    Write-Result FIXED 'Jar-vis' 'started; the pet appears on the desktop'
}

Write-Host "Jarvis Desktop installer for Windows$(if ($CheckOnly) { ' (check only)' })" -ForegroundColor White
Step-Prerequisites
$prerequisitesOk = $script:Failures -eq 0
if (-not $prerequisitesOk -and -not $CheckOnly) {
    Write-Host "`n$($script:Failures) prerequisite(s) need action. Fix them and re-run this script." -ForegroundColor Yellow
    exit 1
}
$built = Step-Build
$installed = $false
if ($built) { $installed = Step-Install }
if ($CheckOnly) {
    Step-SmokeTest
} elseif ($installed) {
    Step-Setup
    if ($script:Failures -eq 0) { Step-SmokeTest }
}
if ($installed) { Step-Launch }

Write-Host ''
if ($script:Failures -gt 0) {
    Write-Host "$($script:Failures) item(s) need action. Fix them and re-run this script; finished steps are skipped." -ForegroundColor Yellow
    exit 1
}
Write-Host 'Jar-vis is installed. Hold Right Ctrl, speak, and let go.' -ForegroundColor Green
if (-not $CheckOnly) {
    Write-Host 'Optional: add your work tools (Confluence, Jira) as MCP servers in OpenCode; see INSTALL.md.' -ForegroundColor Gray
}
exit 0
