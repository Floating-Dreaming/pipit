param(
    [string]$Output = (Join-Path $PSScriptRoot "..\assets\pipit.ico")
)

Add-Type -AssemblyName System.Drawing

$size = 256
$bitmap = [System.Drawing.Bitmap]::new($size, $size)
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
$graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
$graphics.Clear([System.Drawing.Color]::Transparent)

$tile = [System.Drawing.Drawing2D.GraphicsPath]::new()
$radius = 58
$diameter = $radius * 2
$tile.AddArc(16, 16, $diameter, $diameter, 180, 90)
$tile.AddArc($size - 16 - $diameter, 16, $diameter, $diameter, 270, 90)
$tile.AddArc($size - 16 - $diameter, $size - 16 - $diameter, $diameter, $diameter, 0, 90)
$tile.AddArc(16, $size - 16 - $diameter, $diameter, $diameter, 90, 90)
$tile.CloseFigure()

$tileBrush = [System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(79, 124, 255))
$graphics.FillPath($tileBrush, $tile)

$pen = [System.Drawing.Pen]::new([System.Drawing.Color]::White, 30)
$pen.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
$pen.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
$pen.LineJoin = [System.Drawing.Drawing2D.LineJoin]::Round

$graphics.DrawLine($pen, 92, 186, 92, 72)
$graphics.DrawLine($pen, 92, 72, 142, 72)
$graphics.DrawArc($pen, 98, 72, 86, 70, -90, 180)
$graphics.DrawLine($pen, 141, 142, 92, 142)

$pngStream = [System.IO.MemoryStream]::new()
$bitmap.Save($pngStream, [System.Drawing.Imaging.ImageFormat]::Png)
$png = $pngStream.ToArray()

$outputPath = [System.IO.Path]::GetFullPath($Output)
[System.IO.Directory]::CreateDirectory([System.IO.Path]::GetDirectoryName($outputPath)) | Out-Null
$stream = [System.IO.File]::Create($outputPath)
$writer = [System.IO.BinaryWriter]::new($stream)
$writer.Write([UInt16]0)
$writer.Write([UInt16]1)
$writer.Write([UInt16]1)
$writer.Write([Byte]0)
$writer.Write([Byte]0)
$writer.Write([Byte]0)
$writer.Write([Byte]0)
$writer.Write([UInt16]1)
$writer.Write([UInt16]32)
$writer.Write([UInt32]$png.Length)
$writer.Write([UInt32]22)
$writer.Write($png)
$writer.Flush()
$writer.Dispose()
$stream.Dispose()

$pen.Dispose()
$tileBrush.Dispose()
$tile.Dispose()
$graphics.Dispose()
$bitmap.Dispose()
$pngStream.Dispose()

Write-Output $outputPath
