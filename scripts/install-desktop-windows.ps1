<#
.SYNOPSIS
  Install or check Jarvis Desktop on Windows.

.DESCRIPTION
  Idempotent: every step checks before it acts, so the script can be re-run at any time.
  Each step prints one of:
    OK              already in place
    FIXED           was missing and this script set it up
    ACTION NEEDED   the user (or the agent driving this script) must do something; the line says what

  The same numbered steps exist in scripts/install-desktop-macos.sh. Keep both scripts,
  INSTALL.md and the smoke test in step with each other (see AGENTS.md).

  Implemented so far (plan.jarvis-desktop-v2.md, phase P0):
    1. Prerequisites
  Later phases add: data folder, memory services, build and install, config,
  models, OpenCode registration, launch, smoke test.

.PARAMETER CheckOnly
  Report only; change nothing. scripts/doctor-desktop-windows.ps1 runs this.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install-desktop-windows.ps1
#>
[CmdletBinding()]
param(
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

Write-Host "Jarvis Desktop installer for Windows$(if ($CheckOnly) { ' (check only)' })" -ForegroundColor White
Step-Prerequisites

Write-Host ''
if ($script:Failures -gt 0) {
    Write-Host "$($script:Failures) item(s) need action. Fix them and re-run this script." -ForegroundColor Yellow
    exit 1
}
Write-Host 'All implemented steps are OK.' -ForegroundColor Green
exit 0
