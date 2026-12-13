<#
.SYNOPSIS
  Ressources graphiques du launcher StarHome : fond (JPEG) et icône (ICO multi-tailles, entrées PNG).
.PARAMETER Background
  Image de fond fournie par l'utilisateur (« Background StarHome.png »).
.PARAMETER Logo
  Logo PNG facultatif (fond transparent). Sans logo, un emblème provisoire est dessiné (étoile sur disque).
#>
param(
    [Parameter(Mandatory)] [string]$Background,
    [string]$Logo
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$Assets = Join-Path (Split-Path -Parent $PSScriptRoot) 'Launcher\assets'
New-Item -ItemType Directory -Force $Assets | Out-Null

function Save-Jpeg([Drawing.Image]$img, [string]$path, [long]$quality) {
    $codec = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/jpeg' }
    $params = New-Object Drawing.Imaging.EncoderParameters 1
    $params.Param[0] = New-Object Drawing.Imaging.EncoderParameter ([Drawing.Imaging.Encoder]::Quality), $quality
    $img.Save($path, $codec, $params)
}

# --- fond ----------------------------------------------------------------------
$bg = [Drawing.Image]::FromFile((Resolve-Path $Background))
Save-Jpeg $bg (Join-Path $Assets 'fond.jpg') 88
Write-Host "fond.jpg : $($bg.Width)x$($bg.Height)"
$bg.Dispose()

# --- emblème -------------------------------------------------------------------
function New-Emblem([int]$size) {
    $bmp = New-Object Drawing.Bitmap $size, $size, ([Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.InterpolationMode = 'HighQualityBicubic'
    $g.Clear([Drawing.Color]::Transparent)
    if ($Logo) {
        $src = [Drawing.Image]::FromFile((Resolve-Path $Logo))
        $g.DrawImage($src, 0, 0, $size, $size)
        $src.Dispose()
    } else {
        $m = $size * 0.04
        $rect = New-Object Drawing.RectangleF $m, $m, ($size - 2 * $m), ($size - 2 * $m)
        $path = New-Object Drawing.Drawing2D.GraphicsPath
        $path.AddEllipse($rect)
        $brush = New-Object Drawing.Drawing2D.PathGradientBrush $path
        $brush.CenterColor = [Drawing.Color]::FromArgb(255, 70, 40, 140)
        $brush.SurroundColors = @([Drawing.Color]::FromArgb(255, 14, 12, 40))
        $g.FillEllipse($brush, $rect)
        $pen = New-Object Drawing.Pen ([Drawing.Color]::FromArgb(255, 60, 220, 255)), ([single]($size * 0.045))
        $g.DrawEllipse($pen, $rect)
        # étoile à cinq branches
        $cx = $size / 2.0; $cy = $size / 2.0 + $size * 0.02
        $outer = $size * 0.36; $inner = $outer * 0.42
        $pts = New-Object 'Drawing.PointF[]' 10
        for ($i = 0; $i -lt 10; $i++) {
            $r = if ($i % 2 -eq 0) { $outer } else { $inner }
            $a = -[Math]::PI / 2 + $i * [Math]::PI / 5
            $pts[$i] = New-Object Drawing.PointF ([single]($cx + $r * [Math]::Cos($a))), ([single]($cy + $r * [Math]::Sin($a)))
        }
        $starRect = New-Object Drawing.RectangleF ([single]($cx - $outer)), ([single]($cy - $outer)), ([single](2 * $outer)), ([single](2 * $outer))
        $starBrush = New-Object Drawing.Drawing2D.LinearGradientBrush $starRect, ([Drawing.Color]::FromArgb(255, 255, 214, 90)), ([Drawing.Color]::FromArgb(255, 255, 120, 20)), 90
        $g.FillPolygon($starBrush, $pts)
        $g.DrawPolygon((New-Object Drawing.Pen ([Drawing.Color]::FromArgb(200, 120, 40, 0)), ([single]([Math]::Max(1, $size * 0.012)))), $pts)
    }
    $g.Dispose()
    return $bmp
}

$png = @{}
foreach ($s in 16, 24, 32, 48, 64, 128, 256) {
    $b = New-Emblem $s
    $ms = New-Object IO.MemoryStream
    $b.Save($ms, [Drawing.Imaging.ImageFormat]::Png)
    $png[$s] = $ms.ToArray()
    if ($s -eq 256) { $b.Save((Join-Path $Assets 'logo-256.png'), [Drawing.Imaging.ImageFormat]::Png) }
    $b.Dispose()
}
$big = New-Emblem 512
$big.Save((Join-Path $Assets 'logo-512.png'), [Drawing.Imaging.ImageFormat]::Png)
$big.Dispose()

# ICO : en-tête, répertoire, puis les PNG (format accepté par Windows Vista et suivants)
$sizes = 16, 24, 32, 48, 64, 128, 256
$out = New-Object IO.MemoryStream
$w = New-Object IO.BinaryWriter $out
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
foreach ($s in $sizes) {
    $dim = if ($s -ge 256) { 0 } else { $s }
    $w.Write([byte]$dim); $w.Write([byte]$dim); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$png[$s].Length); $w.Write([uint32]$offset)
    $offset += $png[$s].Length
}
foreach ($s in $sizes) { $w.Write($png[$s]) }
$w.Flush()
[IO.File]::WriteAllBytes((Join-Path $Assets 'starhome.ico'), $out.ToArray())
Write-Host "starhome.ico, logo-256.png, logo-512.png générés dans $Assets"
