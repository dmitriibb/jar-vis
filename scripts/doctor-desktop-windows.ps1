<#
.SYNOPSIS
  Check a Jarvis Desktop installation on Windows without changing anything.
#>
& (Join-Path $PSScriptRoot 'install-desktop-windows.ps1') -CheckOnly
exit $LASTEXITCODE
