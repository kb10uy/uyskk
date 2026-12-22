param(
    [switch]$Register,
    [switch]$Unregister
)

$ErrorActionPreference = 'Stop'

$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
$stage = Join-Path $root 'target\tsf-dev'
$dll = Join-Path $stage 'uyskk_windows.dll'
$server = Join-Path $stage 'uyskk-server.exe'
$applicationPackages = '*S-1-15-2-1'

function Invoke-Regsvr32([string[]]$Options) {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $administrator = [Security.Principal.WindowsBuiltInRole]::Administrator
    if (-not [Security.Principal.WindowsPrincipal]::new($identity).IsInRole($administrator)) {
        throw 'Run this from an elevated shell.'
    }
    if (-not (Test-Path $dll)) {
        throw 'Run this script without options first.'
    }
    $process = Start-Process regsvr32.exe -ArgumentList ($Options + '/s', "`"$dll`"") -Wait -PassThru
    if ($process.ExitCode -ne 0) {
        throw "regsvr32 exited with $($process.ExitCode)."
    }
}

if ($Unregister) {
    Invoke-Regsvr32 '/u'
    return
}

if ($Register) {
    Invoke-Regsvr32 @()
    return
}

cargo build --package uyskk-windows --package uyskk-server
if ($LASTEXITCODE -ne 0) {
    throw 'The build failed.'
}

if (-not (Test-Path $stage)) {
    New-Item -ItemType Directory $stage | Out-Null
    icacls $stage /grant "${applicationPackages}:(OI)(CI)(RX)" | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw 'Could not grant access to application packages.'
    }
}
Get-ChildItem $stage -Filter '*.old' | Remove-Item -ErrorAction SilentlyContinue
if (Test-Path $dll) {
    Rename-Item $dll "uyskk_windows.$(Get-Date -Format yyyyMMddHHmmssfff).old"
}
Copy-Item (Join-Path $root 'target\debug\uyskk_windows.dll') $dll

Get-Process uyskk-server -ErrorAction SilentlyContinue | Where-Object Path -eq $server | ForEach-Object {
    Stop-Process -InputObject $_ -Force
    $_.WaitForExit()
}
Copy-Item (Join-Path $root 'target\debug\uyskk-server.exe') $server
