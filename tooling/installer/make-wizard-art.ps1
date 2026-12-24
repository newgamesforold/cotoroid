# SPDX-License-Identifier: GPL-3.0-or-later
<#
.SYNOPSIS
    Draws the installer's wizard images from Cotoroid's own brand art (frontends/godot/brand).

.DESCRIPTION
    Writes PNG files into -OutDir and returns an object with two comma-separated lists,
    Large and Small, ready for Inno Setup's WizardImageFile and WizardSmallImageFile.

    Large (164:314, the Welcome/Finished page column): a portrait crop of splash.png around the
    emblem, with the COTOROID word mark from the same splash scaled to fit under it. Drawn once
    at 564x1080 and resized to each size Inno Setup 6.7 picks between for 100-250% DPI.
    Small (square, the page header): icon.png on a transparent background at the same steps.

    Only System.Drawing is used: no download, no Python. Nothing it writes is committed; the
    packaging script calls it at build time.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)] [string]$BrandDir,
    [Parameter(Mandatory = $true)] [string]$OutDir
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

# Image area sizes from the Inno Setup 6.7 help (WizardImageFile, WizardSmallImageFile) at
# 100, 125, 150, 175, 200, 225 and 250% DPI.
$largeSizes = @(@(202, 386), @(269, 515), @(336, 643), @(403, 772), @(430, 824), @(498, 953), @(534, 1022))
$smallSizes = @(58, 77, 97, 116, 124, 143, 159)

$splashPath = Join-Path $BrandDir 'splash.png'
$iconPath = Join-Path $BrandDir 'icon.png'
foreach ($p in @($splashPath, $iconPath)) {
    if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { throw "make-wizard-art: missing $p" }
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

function New-Canvas([int]$W, [int]$H) {
    $bmp = New-Object System.Drawing.Bitmap($W, $H, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
    return @($bmp, $g)
}

function Get-Bytes([System.Drawing.Bitmap]$Bmp) {
    $rect = New-Object System.Drawing.Rectangle(0, 0, $Bmp.Width, $Bmp.Height)
    $data = $Bmp.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadWrite, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $bytes = New-Object byte[] ($data.Stride * $Bmp.Height)
    [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)
    return @($data, $bytes)
}

function Save-Resized([System.Drawing.Bitmap]$Source, [int]$W, [int]$H, [string]$Path) {
    $canvas = New-Canvas $W $H
    $wrap = New-Object System.Drawing.Imaging.ImageAttributes
    $wrap.SetWrapMode([System.Drawing.Drawing2D.WrapMode]::TileFlipXY)
    $canvas[1].DrawImage($Source, (New-Object System.Drawing.Rectangle(0, 0, $W, $H)),
        0, 0, $Source.Width, $Source.Height, [System.Drawing.GraphicsUnit]::Pixel, $wrap)
    $canvas[1].Dispose()
    $canvas[0].Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    $canvas[0].Dispose()
}

$splash = [System.Drawing.Bitmap]::FromFile($splashPath)
$icon = [System.Drawing.Bitmap]::FromFile($iconPath)
try {
    if ($splash.Width -ne 1920 -or $splash.Height -ne 1080) {
        throw "make-wizard-art: splash.png is $($splash.Width)x$($splash.Height); the crop boxes below assume 1920x1080."
    }

    # Master large image, 564x1080 (164:314). Background: the centre column of the splash,
    # which holds the emblem; the cut-off word mark is covered with a plain starfield band.
    $W = 564; $H = 1080
    $master = New-Canvas $W $H
    $g = $master[1]
    $colX = (1920 - $W) / 2
    $g.DrawImage($splash, (New-Object System.Drawing.Rectangle(0, 0, $W, $H)),
        $colX, 0, $W, $H, [System.Drawing.GraphicsUnit]::Pixel)
    $g.Dispose()

    # Cover rows 730-930 (the cut-off word mark) with the column's own starfield from the bottom
    # of the splash (rows 880-1080), feathered over 50 rows at each edge so no seam shows.
    $bandTop = 730; $bandH = 200; $feather = 50
    $band = New-Canvas $W $bandH
    $band[1].DrawImage($splash, (New-Object System.Drawing.Rectangle(0, 0, $W, $bandH)),
        $colX, 1080 - $bandH, $W, $bandH, [System.Drawing.GraphicsUnit]::Pixel)
    $band[1].Dispose()
    $dst = Get-Bytes $master[0]
    $src = Get-Bytes $band[0]
    $ds = $dst[0].Stride; $ss = $src[0].Stride
    $db = $dst[1]; $sb = $src[1]
    for ($y = 0; $y -lt $bandH; $y++) {
        $edge = [Math]::Min($y, $bandH - 1 - $y)
        $t = [Math]::Min(1.0, $edge / $feather)
        $a = $t * $t * (3 - 2 * $t)
        $drow = ($bandTop + $y) * $ds
        $srow = $y * $ss
        for ($i = 0; $i -lt $W * 4; $i++) {
            if (($i % 4) -eq 3) { continue }
            $db[$drow + $i] = [byte][Math]::Round($db[$drow + $i] * (1 - $a) + $sb[$srow + $i] * $a)
        }
    }
    [System.Runtime.InteropServices.Marshal]::Copy($db, 0, $dst[0].Scan0, $db.Length)
    $master[0].UnlockBits($dst[0])
    $band[0].UnlockBits($src[0])
    $band[0].Dispose()

    # Word mark: the splash's COTOROID line and its rule (x 600-1320, y 770-895), scaled to fit
    # the column with a margin and lightened onto the background, so its dark surround and stars
    # leave no seam.
    $markW = 720; $markH = 125
    $scale = ($W - 64) / $markW
    $mw = [int]($markW * $scale); $mh = [int]($markH * $scale)
    $mark = New-Canvas $mw $mh
    $mark[1].DrawImage($splash, (New-Object System.Drawing.Rectangle(0, 0, $mw, $mh)),
        600, 770, $markW, $markH, [System.Drawing.GraphicsUnit]::Pixel)
    $mark[1].Dispose()

    $mx = [int](($W - $mw) / 2); $my = 790
    $dst = Get-Bytes $master[0]
    $src = Get-Bytes $mark[0]
    $ds = $dst[0].Stride; $ss = $src[0].Stride
    $db = $dst[1]; $sb = $src[1]
    for ($y = 0; $y -lt $mh; $y++) {
        $drow = ($my + $y) * $ds + $mx * 4
        $srow = $y * $ss
        for ($i = 0; $i -lt $mw * 4; $i++) {
            if (($i % 4) -eq 3) { continue }
            $v = $sb[$srow + $i]
            if ($v -gt $db[$drow + $i]) { $db[$drow + $i] = $v }
        }
    }
    [System.Runtime.InteropServices.Marshal]::Copy($db, 0, $dst[0].Scan0, $db.Length)
    $master[0].UnlockBits($dst[0])
    $mark[0].UnlockBits($src[0])
    $mark[0].Dispose()

    $large = @()
    foreach ($s in $largeSizes) {
        $path = Join-Path $OutDir ("wizard-{0}x{1}.png" -f $s[0], $s[1])
        Save-Resized $master[0] $s[0] $s[1] $path
        $large += $path
    }
    $master[0].Dispose()

    $small = @()
    foreach ($s in $smallSizes) {
        $path = Join-Path $OutDir ("small-{0}.png" -f $s)
        Save-Resized $icon $s $s $path
        $small += $path
    }
} finally {
    $splash.Dispose()
    $icon.Dispose()
}

[pscustomobject]@{
    Large = $large -join ','
    Small = $small -join ','
}
