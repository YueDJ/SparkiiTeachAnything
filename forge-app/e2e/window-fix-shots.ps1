# Composite a transparent WebView screenshot (with alpha) over a dark desktop-colored backdrop
# and report alpha stats proving there is no square backing/shadow outside the rounded window.
# Usage: powershell -ExecutionPolicy Bypass -File window-fix-shots.ps1 -Raw raw.png -Out desktop.png -Radius 22
param([string]$Raw, [string]$Out, [double]$Radius = 22)
Add-Type -AssemblyName System.Drawing -ErrorAction Stop
$src = [System.Drawing.Bitmap]::FromFile($Raw)
try {
  $w = $src.Width
  $h = $src.Height
  $r = [Math]::Max(4, [Math]::Min([int][Math]::Round($Radius), [Math]::Min($w, $h) - 4))

  $corners = @(
    $src.GetPixel(0, 0).A,
    $src.GetPixel($w - 1, 0).A,
    $src.GetPixel(0, $h - 1).A,
    $src.GetPixel($w - 1, $h - 1).A
  )
  $edges = @(
    $src.GetPixel([int]($w / 2), 0).A,
    $src.GetPixel([int]($w / 2), $h - 1).A,
    $src.GetPixel(0, [int]($h / 2)).A,
    $src.GetPixel($w - 1, [int]($h / 2)).A
  )

  $maxOutside = 0
  $opaqueOutside = 0
  for ($ly = 0; $ly -le $r; $ly++) {
    for ($lx = 0; $lx -le $r; $lx++) {
      $dx = $lx - $r
      $dy = $ly - $r
      $dist = [Math]::Sqrt($dx * $dx + $dy * $dy)
      if ($dist -le ($r + 1.5)) { continue }
      $samples = @(
        $src.GetPixel($lx, $ly).A,
        $src.GetPixel($w - 1 - $lx, $ly).A,
        $src.GetPixel($lx, $h - 1 - $ly).A,
        $src.GetPixel($w - 1 - $lx, $h - 1 - $ly).A
      )
      foreach ($a in $samples) {
        if ($a -gt $maxOutside) { $maxOutside = $a }
        if ($a -gt 8) { $opaqueOutside++ }
      }
    }
  }

  $dst = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  try {
    $g = [System.Drawing.Graphics]::FromImage($dst)
    try {
      $rect = New-Object System.Drawing.Rectangle(0, 0, $w, $h)
      $brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
        $rect,
        [System.Drawing.Color]::FromArgb(255, 8, 12, 17),
        [System.Drawing.Color]::FromArgb(255, 7, 10, 14),
        160)
      try {
        $g.FillRectangle($brush, $rect)
        $g.DrawImage($src, 0, 0, $w, $h)
      } finally { $brush.Dispose() }
    } finally { $g.Dispose() }
    $dir = Split-Path -Parent $Out
    if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
    $dst.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
  } finally { $dst.Dispose() }

  [pscustomobject]@{
    width = $w
    height = $h
    radius = $r
    corners_alpha = $corners
    edges_alpha = $edges
    corner_outside_max_alpha = $maxOutside
    corner_outside_opaque_px = $opaqueOutside
    out = $Out
  } | ConvertTo-Json -Compress
} finally {
  $src.Dispose()
}
