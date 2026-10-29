$ErrorActionPreference = 'Stop'
$taskAppRoot = $PSScriptRoot
$taskExe = Join-Path $taskAppRoot 'src-tauri\target\release\jarvis-light.exe'
$taskInstaller = Join-Path $taskAppRoot 'src-tauri\target\release\bundle\nsis\Jarvis Light_0.1.0_x64-setup.exe'
$taskManifest = Join-Path $taskAppRoot 'dist\ui-version.json'
foreach ($taskInput in @($taskExe, $taskInstaller, $taskManifest)) {
    if (!(Test-Path -LiteralPath $taskInput -PathType Leaf)) { throw "Missing release input: $taskInput. Run npm run build first." }
}
$taskOutput = Join-Path $taskAppRoot 'release-app'
New-Item -ItemType Directory -Path $taskOutput -Force | Out-Null
Copy-Item -LiteralPath $taskExe -Destination (Join-Path $taskOutput 'jarvis-light.exe') -Force
Copy-Item -LiteralPath $taskInstaller -Destination (Join-Path $taskOutput 'Jarvis-Light-Setup.exe') -Force
Copy-Item -LiteralPath $taskManifest -Destination (Join-Path $taskOutput 'ui-version.json') -Force
$taskInfo = [ordered]@{ version='0.1.0'; platform='windows-x64'; uiHash=(Get-Content -LiteralPath $taskManifest -Raw | ConvertFrom-Json).sha256; artifacts=@() }
foreach ($taskName in @('jarvis-light.exe', 'Jarvis-Light-Setup.exe')) {
    $taskFile = Get-Item -LiteralPath (Join-Path $taskOutput $taskName)
    $taskInfo.artifacts += [ordered]@{name=$taskName;bytes=$taskFile.Length;sha256=(Get-FileHash -LiteralPath $taskFile.FullName -Algorithm SHA256).Hash.ToLowerInvariant()}
}
$taskInfo | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $taskOutput 'release-info.json') -Encoding utf8
Write-Output "Jarvis Light release copied to $taskOutput"
