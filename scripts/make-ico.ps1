param(
    [Parameter(Mandatory=$true)][string]$SourcePng,
    [Parameter(Mandatory=$true)][string]$OutputIco
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

$sizes = @(16, 24, 32, 48, 64, 256)
$srcImg = [System.Drawing.Image]::FromFile($SourcePng)

try {
    $pngBlobs = @()
    foreach ($s in $sizes) {
        $bmp = New-Object System.Drawing.Bitmap($s, $s, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        try {
            $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
            $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
            $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
            $g.Clear([System.Drawing.Color]::Transparent)
            $g.DrawImage($srcImg, 0, 0, $s, $s)
        } finally {
            $g.Dispose()
        }
        $ms = New-Object System.IO.MemoryStream
        $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
        $bmp.Dispose()
        $pngBlobs += ,($ms.ToArray())
        $ms.Dispose()
    }

    $parent = Split-Path -Parent $OutputIco
    if ($parent -and -not (Test-Path $parent)) {
        New-Item -ItemType Directory -Path $parent -Force | Out-Null
    }

    $fs = [System.IO.File]::Create($OutputIco)
    $bw = New-Object System.IO.BinaryWriter($fs)
    try {
        # ICONDIR header: Reserved(2)=0, Type(2)=1 (ICO), Count(2)
        $bw.Write([UInt16]0)
        $bw.Write([UInt16]1)
        $bw.Write([UInt16]$sizes.Count)

        $offset = 6 + (16 * $sizes.Count)
        for ($i = 0; $i -lt $sizes.Count; $i++) {
            $s = $sizes[$i]
            $blob = $pngBlobs[$i]
            $bw.Write([Byte]($(if ($s -ge 256) { 0 } else { $s }))) # Width
            $bw.Write([Byte]($(if ($s -ge 256) { 0 } else { $s }))) # Height
            $bw.Write([Byte]0)                                      # ColorCount
            $bw.Write([Byte]0)                                      # Reserved
            $bw.Write([UInt16]1)                                    # Planes
            $bw.Write([UInt16]32)                                   # BitCount
            $bw.Write([UInt32]$blob.Length)                         # BytesInRes
            $bw.Write([UInt32]$offset)                              # ImageOffset
            $offset += $blob.Length
        }

        foreach ($blob in $pngBlobs) {
            $bw.Write($blob)
        }
    } finally {
        $bw.Dispose()
        $fs.Dispose()
    }
    Write-Host "Generated multi-size ICO: $OutputIco ($($sizes -join ', ') px)" -ForegroundColor Green
} finally {
    $srcImg.Dispose()
}
