param(
    [ValidateSet("Debug", "Release")]
    [string]$Configuration = "Release"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot

try {
    Write-Host "==> [1/4] Building Rust core (portpilot-core, $Configuration)..." -ForegroundColor Cyan
    if ($Configuration -eq "Release") {
        cargo build --release -p portpilot-core
        $RustDll = Join-Path $RepoRoot "target\release\portpilot_core.dll"
    } else {
        cargo build -p portpilot-core
        $RustDll = Join-Path $RepoRoot "target\debug\portpilot_core.dll"
    }
    if ($LASTEXITCODE -ne 0) { throw "Cargo build failed" }
    if (-not (Test-Path $RustDll)) { throw "Missing $RustDll" }

    Write-Host "==> [2/4] Locating MSBuild..." -ForegroundColor Cyan
    $vsWhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    $vsPath = & $vsWhere -latest -products * -property installationPath
    if (-not $vsPath) { throw "Visual Studio installation not found" }
    $msbuild = Join-Path $vsPath "MSBuild\Current\Bin\MSBuild.exe"
    if (-not (Test-Path $msbuild)) { throw "MSBuild.exe not found at $msbuild" }

    Write-Host "==> [3/4] Building WinUI 3 native shell ($Configuration|x64)..." -ForegroundColor Cyan
    $vcxproj = Join-Path $RepoRoot "ui\PortPilot.UI\PortPilot.UI.vcxproj"
    & $msbuild $vcxproj /p:Configuration=$Configuration /p:Platform=x64 /m /v:minimal
    if ($LASTEXITCODE -ne 0) { throw "MSBuild failed" }

    Write-Host "==> [4/4] Assembling self-contained runtime & resources.pri..." -ForegroundColor Cyan
    $uiOutDir = Join-Path $RepoRoot "ui\PortPilot.UI\bin\x64\$Configuration"
    $uiObjDir = Join-Path $RepoRoot "ui\PortPilot.UI\obj\x64\$Configuration"

    Copy-Item $RustDll -Destination (Join-Path $uiOutDir "portpilot_core.dll") -Force

    # Copy app Assets (PortPilot.png, PortPilot.ico)
    $assetsSrc = Join-Path $RepoRoot "ui\PortPilot.UI\Assets"
    if (Test-Path $assetsSrc) {
        $assetsDst = Join-Path $uiOutDir "Assets"
        New-Item -ItemType Directory -Path $assetsDst -Force | Out-Null
        Copy-Item (Join-Path $assetsSrc "*") -Destination $assetsDst -Recurse -Force
    }

    # Copy extracted self-contained Windows App SDK runtime files
    $msixContent = Join-Path $uiObjDir "MsixContent"
    if (Test-Path $msixContent) {
        Get-ChildItem -Path $msixContent -Force | ForEach-Object {
            if ($_.Name -notin @("AppxManifest.xml", "AppxBlockMap.xml", "AppxSignature.p7x", "[Content_Types].xml", "AppxMetadata")) {
                Copy-Item $_.FullName -Destination (Join-Path $uiOutDir $_.Name) -Recurse -Force
            }
        }
    }

    # Copy compiled XAML (.xbf) files
    foreach ($xbf in @("App.xbf", "MainWindow.xbf")) {
        $src = Join-Path $uiObjDir $xbf
        if (Test-Path $src) {
            Copy-Item $src -Destination (Join-Path $uiOutDir $xbf) -Force
        }
    }

    # Generate merged resources.pri using Windows SDK makepri.exe
    # Must include App.xbf, MainWindow.xbf AND all Windows App SDK / WinUI .pri files (e.g. Microsoft.UI.Xaml.Controls.pri)
    $makepri = "C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\makepri.exe"
    if (Test-Path $makepri) {
        $priStaging = Join-Path $uiObjDir "PriStage"
        if (Test-Path $priStaging) { Remove-Item $priStaging -Recurse -Force }
        New-Item -ItemType Directory -Path $priStaging -Force | Out-Null
        foreach ($xbf in @("App.xbf", "MainWindow.xbf")) {
            $src = Join-Path $uiObjDir $xbf
            if (Test-Path $src) { Copy-Item $src -Destination (Join-Path $priStaging $xbf) -Force }
        }
        # Include all WinUI / WindowsAppSDK .pri files for PRI auto-merge
        Get-ChildItem -Path $uiOutDir -Filter "*.pri" -ErrorAction SilentlyContinue | ForEach-Object {
            $destName = if ($_.Name -ieq "resources.pri") { "WindowsAppRuntime.pri" } else { $_.Name }
            Copy-Item $_.FullName -Destination (Join-Path $priStaging $destName) -Force
        }
        $priCfg = Join-Path $uiObjDir "priconfig.xml"
        $priOut = Join-Path $uiOutDir "resources.pri"
        & $makepri createconfig /cf $priCfg /dq zh-CN /o | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "makepri createconfig failed" }
        # Ensure PRI auto-merge is enabled in priconfig.xml
        $cfgXml = Get-Content $priCfg -Raw
        if ($cfgXml -notmatch 'type="PRI"') {
            $cfgXml = $cfgXml -replace '</index>', '  <indexer-config type="PRI" />`r`n</index>'
            Set-Content -Path $priCfg -Value $cfgXml -Encoding UTF8
        }
        & $makepri new /pr $priStaging /cf $priCfg /of $priOut /in PortPilot /o | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "makepri new failed" }
    } else {
        Write-Warning "makepri.exe not found; using WindowsAppSDK default resources.pri"
    }

    Write-Host "==> Build complete! Output: $uiOutDir" -ForegroundColor Green
} finally {
    Pop-Location
}
