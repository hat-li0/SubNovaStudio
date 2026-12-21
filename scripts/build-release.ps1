param(
    [switch]$SkipTests,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$RootDir = Split-Path -Parent $PSScriptRoot
$FrontendDir = Join-Path $RootDir 'frontend'
$TauriCmd = Join-Path $FrontendDir 'node_modules\.bin\tauri.cmd'
$NsisBundleDir = Join-Path $RootDir 'target\release\bundle\nsis'
$ArtifactsDir = Join-Path $RootDir 'release-artifacts'
$ChecksumFile = Join-Path $ArtifactsDir 'SHA256SUMS.txt'

function Invoke-Step {
    param(
        [Parameter(Mandatory = $true)][string]$Label,
        [Parameter(Mandatory = $true)][string]$WorkingDir,
        [Parameter(Mandatory = $true)][string]$Command,
        [string[]]$Arguments = @()
    )

    Write-Host ''
    Write-Host ">>> $Label" -ForegroundColor Cyan
    if ($Arguments.Count -gt 0) {
        Write-Host "    $Command $($Arguments -join ' ')" -ForegroundColor DarkGray
    } else {
        Write-Host "    $Command" -ForegroundColor DarkGray
    }

    if ($DryRun) {
        Write-Host '    [DryRun] Skipped execution.' -ForegroundColor Yellow
        return
    }

    Push-Location -LiteralPath $WorkingDir
    try {
        & $Command @Arguments
        if ($LASTEXITCODE -ne 0) {
            throw "$Label failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

try {
    Write-Host '=== SubNova Studio Release Pipeline ===' -ForegroundColor Cyan
    if ($DryRun) {
        Write-Host 'Mode: DRY RUN (no builds, copies, or file writes will occur)' -ForegroundColor Yellow
    }

    # Step (a): Check prerequisites
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw 'cargo not found on PATH. Please install Rust (rustup).'
    }
    if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
        throw 'npm not found on PATH. Please install Node.js 18+.'
    }
    if (-not (Test-Path -LiteralPath $FrontendDir)) {
        throw "Frontend directory not found: $FrontendDir"
    }

    $HasTauriCmd = Test-Path -LiteralPath $TauriCmd
    if (-not $HasTauriCmd) {
        if ($DryRun) {
            Write-Host "Tauri CLI not found at $TauriCmd (would run: npm --prefix frontend install)" -ForegroundColor Yellow
        } else {
            Invoke-Step -Label 'Installing frontend dependencies' -WorkingDir $RootDir -Command 'npm' -Arguments @('--prefix', 'frontend', 'install')
            if (-not (Test-Path -LiteralPath $TauriCmd)) {
                throw "Tauri CLI still missing at $TauriCmd after npm install."
            }
        }
    } else {
        Write-Host 'Prerequisites OK: cargo, npm, tauri CLI found.' -ForegroundColor Green
    }

    $sw = [System.Diagnostics.Stopwatch]::StartNew()

    # Step (b): Quality gates & tests
    if (-not $SkipTests) {
        Invoke-Step -Label 'Rust clippy (warnings denied)' -WorkingDir $RootDir -Command 'cargo' -Arguments @('clippy', '--workspace', '--all-targets', '--', '-D', 'warnings')
        Invoke-Step -Label 'Rust workspace tests' -WorkingDir $RootDir -Command 'cargo' -Arguments @('test', '--workspace')
        Invoke-Step -Label 'Frontend TypeScript typecheck' -WorkingDir $RootDir -Command 'npm' -Arguments @('--prefix', 'frontend', 'run', 'typecheck')
        Invoke-Step -Label 'Frontend production build' -WorkingDir $RootDir -Command 'npm' -Arguments @('--prefix', 'frontend', 'run', 'build')
    } else {
        Write-Host ''
        Write-Host '>>> Skipping clippy, tests, typecheck, and standalone frontend build (-SkipTests).' -ForegroundColor Yellow
    }

    # Step (c): Build Tauri NSIS bundle from repo root
    Invoke-Step -Label 'Tauri NSIS bundle build' -WorkingDir $RootDir -Command $TauriCmd -Arguments @('build', '--bundles', 'nsis')

    # Step (d) & (e): Collect artifacts and generate SHA256SUMS.txt
    if ($DryRun) {
        Write-Host ''
        Write-Host '>>> [DryRun] Would create release-artifacts/ directory' -ForegroundColor Yellow
        Write-Host ">>> [DryRun] Would copy *.exe from $NsisBundleDir to $ArtifactsDir" -ForegroundColor Yellow
        Write-Host ">>> [DryRun] Would write SHA-256 hashes (lowercase hash + two spaces + filename) to $ChecksumFile" -ForegroundColor Yellow
        Write-Host ''
        Write-Host 'DryRun complete. No builds executed, no artifacts written, no git commands run.' -ForegroundColor Green
        exit 0
    }

    if (-not (Test-Path -LiteralPath $NsisBundleDir)) {
        throw "NSIS bundle directory not found: $NsisBundleDir"
    }

    $Installers = @(Get-ChildItem -LiteralPath $NsisBundleDir -Filter '*.exe' -File -ErrorAction Stop)
    if ($Installers.Count -eq 0) {
        throw "No NSIS .exe installers found in $NsisBundleDir"
    }

    if (-not (Test-Path -LiteralPath $ArtifactsDir)) {
        New-Item -ItemType Directory -Path $ArtifactsDir -Force | Out-Null
    }

    $CopiedFiles = @()
    foreach ($Installer in $Installers) {
        $DestPath = Join-Path $ArtifactsDir $Installer.Name
        Copy-Item -LiteralPath $Installer.FullName -Destination $DestPath -Force
        $CopiedFiles += (Get-Item -LiteralPath $DestPath)
    }

    $HashLines = @()
    foreach ($File in ($CopiedFiles | Sort-Object Name)) {
        $Hash = (Get-FileHash -LiteralPath $File.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        $HashLines += "$Hash  $($File.Name)"
    }
    $Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllLines($ChecksumFile, $HashLines, $Utf8NoBom)

    $sw.Stop()

    # Step (f): Summary and manual upload reminders
    Write-Host ''
    Write-Host ("=== Release Artifacts Ready ({0:mm\:ss}) ===" -f $sw.Elapsed) -ForegroundColor Green
    foreach ($File in $CopiedFiles) {
        Write-Host "  Installer : $($File.FullName)"
    }
    Write-Host "  Checksums : $ChecksumFile"
    Write-Host ''
    Write-Host 'Manual release steps (this script never runs git push, git tag, or gh release):' -ForegroundColor Cyan
    Write-Host '  1. Create and push a version tag, e.g.: git tag -a v2.0.0 -m "SubNova Studio v2.0.0" && git push origin v2.0.0'
    Write-Host '  2. Upload the installer(s) and SHA256SUMS.txt to GitHub Releases:'
    Write-Host '     https://github.com/hat-li0/SubNovaStudio/releases'
    Write-Host '  3. Example GitHub CLI command:'
    Write-Host '     gh release create v2.0.0 release-artifacts\* --title "SubNova Studio v2.0.0" --generate-notes'

    exit 0
} catch {
    Write-Host ''
    Write-Host "ERROR: $($_.Exception.Message)" -ForegroundColor Red
    exit 1
}
