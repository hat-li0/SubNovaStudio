param(
    [switch]$Fast,
    [switch]$Launch,
    [switch]$Pause,
    [switch]$SkipNpmInstall,
    [switch]$CleanDebug,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$RootDir = $PSScriptRoot
$FrontendDir = Join-Path $RootDir 'frontend'
$TauriCmd = Join-Path $FrontendDir 'node_modules\.bin\tauri.cmd'
$ExePath = Join-Path $RootDir 'target\release\subnova-studio.exe'
$BundleDir = Join-Path $RootDir 'target\release\bundle'

$BuildArgs = @('build')
if ($Fast) {
    $BuildArgs += '--no-bundle'
}

try {
    Write-Host '=== SubNova Studio 2.0 Rebuild ===' -ForegroundColor Cyan

    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw 'cargo not found on PATH. Please install Rust (rustup).'
    }
    if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
        throw 'npm not found on PATH. Please install Node.js 18+.'
    }
    if (-not (Test-Path -LiteralPath $FrontendDir)) {
        throw "Frontend directory not found: $FrontendDir"
    }

    if ($DryRun) {
        Write-Host "RootDir     : $RootDir"
        Write-Host "FrontendDir : $FrontendDir"
        Write-Host "TauriCmd    : $TauriCmd"
        if (Test-Path -LiteralPath $TauriCmd) {
            Push-Location -LiteralPath $RootDir
            try {
                $tauriVer = (& $TauriCmd --version) 2>&1
                Write-Host "TauriCLI    : $tauriVer"
            } finally {
                Pop-Location
            }
        } else {
            Write-Host 'TauriCLI    : missing (would run npm install)'
        }
        Write-Host "ExePath     : $ExePath"
        Write-Host "Command     : `"$TauriCmd`" $($BuildArgs -join ' ')"
        Write-Host "CleanDebug  : $CleanDebug"
        Write-Host 'DryRun complete. No processes stopped and no build executed.' -ForegroundColor Green
        exit 0
    }

    $runningProcs = Get-Process -Name 'subnova-studio', 'subnova-server' -ErrorAction SilentlyContinue
    if ($runningProcs) {
        Write-Host 'Stopping running SubNova processes...' -ForegroundColor Yellow
        $runningProcs | Stop-Process -Force
        Start-Sleep -Milliseconds 500
    }

    $sw = [System.Diagnostics.Stopwatch]::StartNew()

    if (-not (Test-Path -LiteralPath $TauriCmd)) {
        if ($SkipNpmInstall) {
            throw "Local Tauri CLI not found at $TauriCmd and -SkipNpmInstall was set."
        }
        Push-Location -LiteralPath $FrontendDir
        try {
            Write-Host 'Installing frontend dependencies (npm install)...' -ForegroundColor Yellow
            & npm install
            if ($LASTEXITCODE -ne 0) {
                throw "npm install failed with exit code $LASTEXITCODE"
            }
        } finally {
            Pop-Location
        }
    }

    Push-Location -LiteralPath $RootDir
    try {
        Write-Host "Running: tauri $($BuildArgs -join ' ')" -ForegroundColor Cyan
        & $TauriCmd @BuildArgs
        if ($LASTEXITCODE -ne 0) {
            throw "tauri build failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }

    $sw.Stop()
    Write-Host ''
    Write-Host ("Rebuild succeeded in {0:mm\:ss}." -f $sw.Elapsed) -ForegroundColor Green
    if (Test-Path -LiteralPath $ExePath) {
        Write-Host "Executable  : $ExePath"
    }
    if ((-not $Fast) -and (Test-Path -LiteralPath $BundleDir)) {
        $installers = Get-ChildItem -LiteralPath $BundleDir -Recurse -File -ErrorAction SilentlyContinue |
            Where-Object { $_.Extension -in @('.exe', '.msi') }
        foreach ($inst in $installers) {
            Write-Host "Installer   : $($inst.FullName)"
        }
    }

    if ($CleanDebug) {
        Write-Host 'Cleaning dev debug artifacts (cargo clean --profile dev)...' -ForegroundColor Yellow
        Push-Location -LiteralPath $RootDir
        try {
            & cargo clean --profile dev
            if ($LASTEXITCODE -ne 0) {
                Write-Warning "cargo clean --profile dev exited with code $LASTEXITCODE"
            }
        } finally {
            Pop-Location
        }
    }

    if ($Launch) {
        if (Test-Path -LiteralPath $ExePath) {
            Write-Host 'Launching SubNova Studio...' -ForegroundColor Cyan
            Start-Process -FilePath $ExePath -WorkingDirectory $RootDir | Out-Null
        } else {
            Write-Warning "Executable not found at $ExePath"
        }
    } elseif ($Pause) {
        $answer = Read-Host 'Launch SubNova Studio now? [Y/N]'
        if ($answer -match '^[Yy]$') {
            if (Test-Path -LiteralPath $ExePath) {
                Start-Process -FilePath $ExePath -WorkingDirectory $RootDir | Out-Null
            } else {
                Write-Warning "Executable not found at $ExePath"
            }
        }
    }

    exit 0
} catch {
    Write-Host ''
    Write-Host "ERROR: $($_.Exception.Message)" -ForegroundColor Red
    if ($Pause -and (-not $DryRun)) {
        [void](Read-Host 'Press Enter to close')
    }
    exit 1
}
