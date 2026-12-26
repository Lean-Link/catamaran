# Draws the two pictures the Windows installer shows, from the icon:
#   src-tauri/installer/sidebar.bmp  164 x 314, the welcome and the finish page
#   src-tauri/installer/header.bmp   150 x 57, the top of every other page
# Run it after the icon changed (see CONTRIBUTING.md):
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/installer-images.ps1
# The installer wants plain 24-bit BMP files, which is why they are drawn here and kept in the
# repository instead of being made during the build.

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$icon = [System.Drawing.Image]::FromFile((Join-Path $root 'src-tauri\icons\icon.png'))
$out = Join-Path $root 'src-tauri\installer'
New-Item -ItemType Directory -Force $out | Out-Null

$yellow = [System.Drawing.Color]::FromArgb(0xf5, 0xbc, 0x1e)
$black = [System.Drawing.Color]::FromArgb(0x0d, 0x0d, 0x0d)

function New-Picture([int]$width, [int]$height, [System.Drawing.Color]$background, [scriptblock]$draw, [string]$name) {
    $bitmap = New-Object System.Drawing.Bitmap $width, $height, ([System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $g = [System.Drawing.Graphics]::FromImage($bitmap)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
    $g.Clear($background)
    & $draw $g
    $g.Dispose()
    $bitmap.Save((Join-Path $out $name), [System.Drawing.Imaging.ImageFormat]::Bmp)
    $bitmap.Dispose()
}

function Write-Text($g, [string]$text, [single]$size, [System.Drawing.FontStyle]$style, [single]$x, [single]$y, [bool]$centred) {
    $font = New-Object System.Drawing.Font 'Segoe UI', $size, $style, ([System.Drawing.GraphicsUnit]::Pixel)
    $brush = New-Object System.Drawing.SolidBrush $black
    $format = New-Object System.Drawing.StringFormat
    if ($centred) { $format.Alignment = [System.Drawing.StringAlignment]::Center }
    $g.DrawString($text, $font, $brush, $x, $y, $format)
    $format.Dispose(); $brush.Dispose(); $font.Dispose()
}

# The ground is the yellow of the icon's tile, so only the black shapes show. The middle of the
# icon is taken (12% to 88%), which lies inside the tile's rounded corners: drawing the whole
# icon would leave a faint outline of the tile.
New-Picture 164 314 $yellow {
    param($g)
    $from = New-Object System.Drawing.RectangleF (0.12 * $icon.Width), (0.12 * $icon.Height), (0.76 * $icon.Width), (0.76 * $icon.Height)
    $to = New-Object System.Drawing.RectangleF 18, 34, 128, 128
    $g.DrawImage($icon, $to, $from, [System.Drawing.GraphicsUnit]::Pixel)
    Write-Text $g 'Catamaran' 24 ([System.Drawing.FontStyle]::Bold) 82 172 $true
    Write-Text $g 'by Lean-Link' 13 ([System.Drawing.FontStyle]::Regular) 82 282 $true
} 'sidebar.bmp'

New-Picture 150 57 ([System.Drawing.Color]::White) {
    param($g)
    $g.DrawImage($icon, 8, 8, 41, 41)
    Write-Text $g 'Catamaran' 16 ([System.Drawing.FontStyle]::Bold) 54 17 $false
} 'header.bmp'

$icon.Dispose()
Get-ChildItem $out -Filter *.bmp | ForEach-Object { '{0}  {1} bytes' -f $_.Name, $_.Length }
