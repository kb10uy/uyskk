param(
    [switch]$Register,
    [switch]$Unregister
)

$ErrorActionPreference = 'Stop'

$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
$stage = Join-Path $root 'target\tsf-dev'
$x86 = 'i686-pc-windows-msvc'
$libraries = @(
    @{
        Name = 'uyskk_windows32'
        Source = Join-Path $root "target\$x86\debug\uyskk_windows.dll"
        Regsvr32 = Join-Path $env:SystemRoot 'SysWOW64\regsvr32.exe'
    },
    @{
        Name = 'uyskk_windows'
        Source = Join-Path $root 'target\debug\uyskk_windows.dll'
        Regsvr32 = Join-Path $env:SystemRoot 'System32\regsvr32.exe'
    }
)
$server = Join-Path $stage 'uyskk-server.exe'
$applicationPackages = '*S-1-15-2-1'

function Invoke-Regsvr32([string[]]$Options) {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $administrator = [Security.Principal.WindowsBuiltInRole]::Administrator
    if (-not [Security.Principal.WindowsPrincipal]::new($identity).IsInRole($administrator)) {
        throw 'Run this from an elevated shell.'
    }
    foreach ($library in $libraries) {
        $dll = Join-Path $stage "$($library.Name).dll"
        if (-not (Test-Path $dll)) {
            throw 'Run this script without options first.'
        }
        $process = Start-Process $library.Regsvr32 -ArgumentList ($Options + '/s', "`"$dll`"") -Wait -PassThru
        if ($process.ExitCode -ne 0) {
            throw "regsvr32 exited with $($process.ExitCode) for $dll."
        }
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
cargo build --target $x86 --package uyskk-windows
if ($LASTEXITCODE -ne 0) {
    throw "The 32-bit build failed. It needs: rustup target add $x86"
}

if (-not (Test-Path $stage)) {
    New-Item -ItemType Directory $stage | Out-Null
    icacls $stage /grant "${applicationPackages}:(OI)(CI)(RX)" | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw 'Could not grant access to application packages.'
    }
}
Get-ChildItem $stage -Filter '*.old' | Remove-Item -ErrorAction SilentlyContinue
foreach ($library in $libraries) {
    $dll = Join-Path $stage "$($library.Name).dll"
    if (Test-Path $dll) {
        Rename-Item $dll "$($library.Name).$(Get-Date -Format yyyyMMddHHmmssfff).old"
    }
    Copy-Item $library.Source $dll
}

Get-Process uyskk-server -ErrorAction SilentlyContinue | Where-Object Path -eq $server | ForEach-Object {
    Stop-Process -InputObject $_ -Force
    $_.WaitForExit()
}
Copy-Item (Join-Path $root 'target\debug\uyskk-server.exe') $server
