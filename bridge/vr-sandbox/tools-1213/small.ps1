param([string]$src,[string]$dst,[int]$w=1000,[int]$x=0,[int]$y=0,[int]$cw=0,[int]$ch=0)
Add-Type -AssemblyName System.Drawing
$im=[System.Drawing.Image]::FromFile($src)
if($cw -eq 0){$cw=$im.Width;$ch=$im.Height}
$h=[int]($w*$ch/$cw)
$b=New-Object System.Drawing.Bitmap $w,$h
$g=[System.Drawing.Graphics]::FromImage($b);$g.InterpolationMode='HighQualityBicubic'
$g.DrawImage($im,(New-Object System.Drawing.Rectangle 0,0,$w,$h),(New-Object System.Drawing.Rectangle $x,$y,$cw,$ch),'Pixel')
$b.Save($dst,[System.Drawing.Imaging.ImageFormat]::Jpeg);$im.Dispose()
