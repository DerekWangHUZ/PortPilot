param(
    [string]$Version = "0.26.1226.0"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot

try {
    & (Join-Path $PSScriptRoot "build-all.ps1") -Configuration Release

    $uiOutDir = Join-Path $RepoRoot "ui\PortPilot.UI\bin\x64\Release"
    $distDir = Join-Path $RepoRoot "dist"
    $stageName = "PortPilot-v$Version-win-x64-portable"
    $stageDir = Join-Path $distDir $stageName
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

    $hash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash
    $sizeMB = [Math]::Round((Get-Item $zipPath).Length / 1MB, 2)
    Write-Host "==> Portable package ready!" -ForegroundColor Green
    Write-Host "    Path   : $zipPath"
    Write-Host "    Size   : $sizeMB MB"
    Write-Host "    SHA256 : $hash"
} finally {
    Pop-Location
}
