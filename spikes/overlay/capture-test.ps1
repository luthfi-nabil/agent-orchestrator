# M11-F01 capture test: runs the spike in hold mode (overlay shown at 300,300 over the main window),
# then grabs the primary monitor with 4 capture paths and reads 3 pixels from each picture.
param([string]$Out = "$env:TEMP\m11-cap")
Add-Type -AssemblyName System.Drawing
New-Item -ItemType Directory -Force $Out | Out-Null
$bin = "D:\Koding\AgentMonitor\app\target-m11fe\release"
function Px($file) {
  $b = [System.Drawing.Bitmap]::FromFile($file)
  $r = @(); foreach ($p in @(@(320,460),@(340,362),@(285,360))) { $c = $b.GetPixel($p[0],$p[1]); $r += ('#{0:x2}{1:x2}{2:x2}' -f $c.R,$c.G,$c.B) }
  $b.Dispose(); "bg=$($r[0]) bar=$($r[1]) outside=$($r[2])  (bg red-mix=overlay visible; #1933b2 = main window only)"
}
foreach ($mode in 'visible','hidden') {
  $p = Start-Process "$bin\spike-overlay.exe" -ArgumentList '--hold',$mode -PassThru
  Start-Sleep 6
  & "$bin\grab.exe" wgc "$Out\$mode-wgc.png" | Out-Null
  & "$bin\grab.exe" dxgi "$Out\$mode-dxgi.png" | Out-Null
  & ffmpeg -v error -y -f gdigrab -framerate 5 -i desktop -frames:v 1 "$Out\$mode-gdigrab-all.png"
  & ffmpeg -v error -y -f lavfi -i "ddagrab=output_idx=1:framerate=5,hwdownload,format=bgra" -frames:v 1 "$Out\$mode-ddagrab1.png"
  & ffmpeg -v error -y -f lavfi -i "ddagrab=output_idx=0:framerate=5,hwdownload,format=bgra" -frames:v 1 "$Out\$mode-ddagrab0.png"
  # a short video through gdigrab of just the overlay area, then a frame from it
  & ffmpeg -v error -y -f gdigrab -framerate 10 -offset_x 260 -offset_y 260 -video_size 400x280 -t 1 -i desktop "$Out\$mode-gdi.mp4"
  & ffmpeg -v error -y -ss 0.5 -i "$Out\$mode-gdi.mp4" -frames:v 1 "$Out\$mode-gdi-frame.png"
  Write-Output "== $mode"
  foreach ($f in "$mode-wgc","$mode-dxgi") { if (Test-Path "$Out\$f.png") { "$f : " + (Px "$Out\$f.png") } else { "$f : no file" } }
  # gdigrab 'desktop' origin is the virtual screen left (-1080): shift by 1080
  if (Test-Path "$Out\$mode-gdigrab-all.png") { $b=[System.Drawing.Bitmap]::FromFile("$Out\$mode-gdigrab-all.png"); $r=@(); foreach($q in @(@(320,460),@(340,362),@(285,360))){$c=$b.GetPixel($q[0]+1080,$q[1]); $r+=('#{0:x2}{1:x2}{2:x2}' -f $c.R,$c.G,$c.B)}; $b.Dispose(); "$mode-gdigrab-all : bg=$($r[0]) bar=$($r[1]) outside=$($r[2])" }
  foreach ($f in "$mode-ddagrab1","$mode-ddagrab0") { if (Test-Path "$Out\$f.png") { "$f : " + (Px "$Out\$f.png") } else { "$f : no file" } }
  if (Test-Path "$Out\$mode-gdi-frame.png") { $b=[System.Drawing.Bitmap]::FromFile("$Out\$mode-gdi-frame.png"); $r=@(); foreach($q in @(@(60,200),@(80,102),@(25,100))){$c=$b.GetPixel($q[0],$q[1]); $r+=('#{0:x2}{1:x2}{2:x2}' -f $c.R,$c.G,$c.B)}; $b.Dispose(); "$mode-gdigrab-video-frame : bg=$($r[0]) bar=$($r[1]) outside=$($r[2])" }
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  Start-Sleep 1
}
