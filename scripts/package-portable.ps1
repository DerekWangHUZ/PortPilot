param(
    [string]$Version = "0.26.1227.0"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot

try {
    & (Join-Path $PSScriptRoot "build-all.ps1") -Configuration Release

    $uiOutDir = Join-Path $RepoRoot "ui\PortPilot.UI\bin\x64\Release"
    $distDir = Join-Path $RepoRoot "dist"
    $stageName = "PortPilot-v$Version-win-x64-portable"
    $stageDir = Join-Path $distDir "_stage_$stageName"
    $zipPath = Join-Path $distDir "$stageName.zip"

    if (Test-Path $stageDir) { Remove-Item $stageDir -Recurse -Force }
    if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
    New-Item -ItemType Directory -Path $stageDir -Force | Out-Null

    Write-Host "==> Staging portable files..." -ForegroundColor Cyan
    $excludeExt = @(".pdb", ".lib", ".exp", ".ilk", ".iobj", ".ipdb", ".winmd", ".xml")
    Get-ChildItem -Path $uiOutDir -Recurse | ForEach-Object {
        $rel = $_.FullName.Substring($uiOutDir.Length).TrimStart('\')
        $dest = Join-Path $stageDir $rel
        if ($_.PSIsContainer) {
            New-Item -ItemType Directory -Path $dest -Force | Out-Null
        } else {
            if ($excludeExt -notcontains $_.Extension.ToLowerInvariant()) {
                $parent = Split-Path -Parent $dest
                if (-not (Test-Path $parent)) { New-Item -ItemType Directory -Path $parent -Force | Out-Null }
                Copy-Item $_.FullName -Destination $dest -Force
            }
        }
    }

    Copy-Item (Join-Path $RepoRoot "README.txt") -Destination (Join-Path $stageDir "README.txt") -Force
    if (Test-Path (Join-Path $RepoRoot "LICENSE")) {
        Copy-Item (Join-Path $RepoRoot "LICENSE") -Destination (Join-Path $stageDir "LICENSE") -Force
    }
    New-Item -ItemType Directory -Path (Join-Path $stageDir "data") -Force | Out-Null

    # Verify essential files exist
    foreach ($req in @("PortPilot.exe", "portpilot_core.dll", "resources.pri")) {
        if (-not (Test-Path (Join-Path $stageDir $req))) {
            throw "Missing required portable file: $req"
        }
    }

    Write-Host "==> Creating portable ZIP archive (flat root, no nested folder)..." -ForegroundColor Cyan
    Compress-Archive -Path (Join-Path $stageDir "*") -DestinationPath $zipPath -CompressionLevel Optimal

    # Also keep the unpacked dist\<stageName>\ directory in sync (preserving its data\ folder)
    $unpackedDir = Join-Path $distDir $stageName
    $runningInTarget = Get-Process PortPilot -ErrorAction SilentlyContinue | Where-Object {
        $_.Path -and $_.Path.StartsWith($unpackedDir, [System.StringComparison]::OrdinalIgnoreCase)
    }
    if ($runningInTarget) {
        Write-Host "==> Closing running PortPilot instance in $unpackedDir before updating..." -ForegroundColor Yellow
        $runningInTarget | ForEach-Object {
            $null = $_.CloseMainWindow()
            Start-Sleep -Milliseconds 800
            if (-not $_.HasExited) { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
        }
        Start-Sleep -Milliseconds 400
    }
    $dataBackup = $null
    $existingData = Join-Path $unpackedDir "data"
    if (Test-Path $existingData) {
        $dataBackup = Join-Path $env:TEMP "portpilot_data_preserve_$([Guid]::NewGuid().ToString('N').Substring(0,8))"
        Copy-Item $existingData -Destination $dataBackup -Recurse -Force
    }
    if (Test-Path $unpackedDir) { Remove-Item $unpackedDir -Recurse -Force }
    Move-Item -Path $stageDir -Destination $unpackedDir -Force
    if ($dataBackup -and (Test-Path $dataBackup)) {
        $targetData = Join-Path $unpackedDir "data"
        New-Item -ItemType Directory -Path $targetData -Force | Out-Null
        Copy-Item (Join-Path $dataBackup "*") -Destination $targetData -Recurse -Force
        Remove-Item $dataBackup -Recurse -Force
    }

    $hash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash
    $sizeMB = [Math]::Round((Get-Item $zipPath).Length / 1MB, 2)
    Write-Host "==> Portable package ready!" -ForegroundColor Green
    Write-Host "    ZIP    : $zipPath"
    Write-Host "    Folder : $unpackedDir"
    Write-Host "    Size   : $sizeMB MB"
    Write-Host "    SHA256 : $hash"
} finally {
    Pop-Location
}
