param(
    [switch]$Uninstall,
    [switch]$Elevated
)

$ErrorActionPreference = 'Stop'

$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
$build = Join-Path $root 'target\release'
$target = Join-Path $env:ProgramFiles 'uySKK'
$dll = Join-Path $target 'uyskk_windows.dll'
$server = Join-Path $target 'uyskk-server.exe'
$run = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run'
$runName = 'uySKK'

function Test-Administrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $administrator = [Security.Principal.WindowsBuiltInRole]::Administrator
    [Security.Principal.WindowsPrincipal]::new($identity).IsInRole($administrator)
}

function Invoke-Regsvr32([string[]]$Options) {
    $process = Start-Process regsvr32.exe -ArgumentList ($Options + '/s', "`"$dll`"") -Wait -PassThru
    if ($process.ExitCode -ne 0) {
        throw "regsvr32 exited with $($process.ExitCode)."
    }
}

function Stop-Server {
    Get-Process uyskk-server -ErrorAction SilentlyContinue | Where-Object Path -eq $server | ForEach-Object {
        Stop-Process -InputObject $_ -Force
        $_.WaitForExit()
    }
}

function Install-Files {
    if (-not (Test-Path $target)) {
        New-Item -ItemType Directory $target | Out-Null
    }
    Get-ChildItem $target -Filter '*.old' | Remove-Item -ErrorAction SilentlyContinue
    if (Test-Path $dll) {
        Rename-Item $dll "uyskk_windows.$(Get-Date -Format yyyyMMddHHmmssfff).old"
    }
    Copy-Item (Join-Path $build 'uyskk_windows.dll') $dll
    Stop-Server
    Copy-Item (Join-Path $build 'uyskk-server.exe') $server
    Invoke-Regsvr32 @()
    Set-ItemProperty -Path $run -Name $runName -Value "`"$server`""
}

function Uninstall-Files {
    if (Test-Path $dll) {
        Invoke-Regsvr32 '/u'
    }
    Remove-ItemProperty -Path $run -Name $runName -ErrorAction SilentlyContinue
    Stop-Server
    if (-not (Test-Path $target)) {
        return
    }
    Get-ChildItem $target | Remove-Item -ErrorAction SilentlyContinue
    if (Get-ChildItem $target -Force) {
        Write-Host "Running applications still use files in $target. Delete it after they are closed."
    } else {
        Remove-Item $target
    }
}

if (-not $Uninstall -and -not $Elevated) {
    cargo build --release --package uyskk-windows --package uyskk-server
    if ($LASTEXITCODE -ne 0) {
        throw 'The build failed.'
    }
}

if (-not (Test-Administrator)) {
    $arguments = @('-NoProfile', '-File', "`"$PSCommandPath`"", '-Elevated')
    if ($Uninstall) {
        $arguments += '-Uninstall'
    }
    $shell = (Get-Process -Id $PID).Path
    $process = Start-Process $shell -Verb RunAs -ArgumentList $arguments -Wait -PassThru
    if ($process.ExitCode -ne 0) {
        throw 'The elevated step failed.'
    }
    if ($Uninstall) {
        Write-Host 'uySKK is uninstalled. The settings and the personal dictionary are kept.'
    } else {
        Start-Process $server
        Write-Host "uySKK is installed in $target. Applications load it when they are started again."
    }
    return
}

try {
    if ($Uninstall) {
        Uninstall-Files
    } else {
        Install-Files
    }
} catch {
    if (-not $Elevated) {
        throw
    }
    Write-Host $_ -ForegroundColor Red
    Read-Host 'Press Enter to close' | Out-Null
    exit 1
}
