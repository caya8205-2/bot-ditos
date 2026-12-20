param(
    [switch]$Build,
    [switch]$NoRestart
)

Set-Location $PSScriptRoot

$bin = Join-Path $PSScriptRoot 'target\release\bot-ditos.exe'

if ($Build -or -not (Test-Path $bin)) {
    if (Get-Command link.exe -ErrorAction SilentlyContinue) {
        cargo build --release
    } else {
        $vcvarsCandidates = @(
            'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat',
            'C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\VC\Auxiliary\Build\vcvars64.bat'
        )
        $vcvars = $vcvarsCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
        if (-not $vcvars) {
            Write-Error 'link.exe tidak ditemukan dan vcvars64.bat VS BuildTools tidak ada.'
            exit 1
        }
        $cmdLine = 'call "' + $vcvars + '" >nul && set "CMAKE_GENERATOR=NMake Makefiles" && cargo build --release'
        cmd /c $cmdLine
    }

    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
}

while ($true) {
    & $bin
    $code = $LASTEXITCODE

    if ($NoRestart -or $code -eq 0) {
        exit $code
    }

    Write-Host "[start.ps1] bot-ditos berhenti (exit code: $code). Restart dalam 5 detik..." -ForegroundColor Yellow
    Start-Sleep -Seconds 5
}
