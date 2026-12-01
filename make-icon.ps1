Add-Type -AssemblyName System.Drawing

$size = 1024
$r = 230
$bmp = New-Object System.Drawing.Bitmap($size, $size)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
$g.Clear([System.Drawing.Color]::Transparent)

# Rounded-square background with diagonal gradient
$path = New-Object System.Drawing.Drawing2D.GraphicsPath
$d = 2 * $r
$path.AddArc(0, 0, $d, $d, 180, 90)
$path.AddArc($size - $d, 0, $d, $d, 270, 90)
$path.AddArc($size - $d, $size - $d, $d, $d, 0, 90)
$path.AddArc(0, $size - $d, $d, $d, 90, 90)
$path.CloseFigure()

$rect = New-Object System.Drawing.Rectangle -ArgumentList 0, 0, $size, $size
$colorA = [System.Drawing.Color]::FromArgb(255, 37, 99, 235)   # blue-600
$colorB = [System.Drawing.Color]::FromArgb(255, 99, 102, 241)  # indigo-500
$brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush($rect, $colorA, $colorB, 45.0)
$g.FillPath($brush, $path)

# Soft highlight ellipse (top-left glow)
$hl = New-Object System.Drawing.Drawing2D.GraphicsPath
$hl.AddEllipse(-150, -250, 900, 700)
$hlBrush = New-Object System.Drawing.Drawing2D.LinearGradientBrush($rect, [System.Drawing.Color]::FromArgb(60, 255, 255, 255), [System.Drawing.Color]::FromArgb(0, 255, 255, 255), [System.Drawing.Drawing2D.LinearGradientMode]::Vertical)
$g.FillPath($hlBrush, $hl)

# Paper plane (lucide "send" scaled 1024/24)
function P([double]$x, [double]$y) { New-Object System.Drawing.PointF((1024.0 * $x / 24.0), (1024.0 * $y / 24.0)) }
$plane = [System.Drawing.PointF[]]@((P 21.5 2.5), (P 14.5 21.5), (P 11 12.5), (P 2.5 9))
$white = [System.Drawing.Brushes]::White
$g.FillPolygon($white, $plane)

# Inner fold line
$pen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(200, 219, 234, 254), 14)
$pen.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
$pen.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
$g.DrawLine($pen, (P 21.5 2.5), (P 11 12.5))

$g.Dispose()
$out = Join-Path $PSScriptRoot "app-icon.png"
$bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Host "saved $out"
