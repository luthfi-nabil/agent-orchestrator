param([string]$SpecFile,[string]$Out,[string]$Mode="once",[int]$Seconds=0)
Add-Type -AssemblyName System.Speech
$ErrorActionPreference='Stop'
$spec = Get-Content $SpecFile -Raw | ConvertFrom-Json
New-Item -ItemType Directory -Force $Out | Out-Null
$fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000,[System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,[System.Speech.AudioFormat.AudioChannel]::Mono)
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
function Render($voice,$text,$path){
  $synth.SelectVoice($voice); $synth.SetOutputToWaveFile($path,$fmt); $synth.Speak($text); $synth.SetOutputToNull()
  $b=[IO.File]::ReadAllBytes($path)
  # find 'data' chunk
  $i=12; while($i -lt $b.Length-8){ $id=[Text.Encoding]::ASCII.GetString($b,$i,4); $len=[BitConverter]::ToInt32($b,$i+4); if($id -eq 'data'){ $pcm=New-Object byte[] $len; [Array]::Copy($b,$i+8,$pcm,0,$len); Remove-Item $path; return ,$pcm }; $i+=8+$len }
  throw "no data chunk"
}
$voice=@{you='Microsoft Zira Desktop'; others='Microsoft David Desktop'}
$tmp=Join-Path $Out 'tmp.wav'
# render each distinct sentence once
$pcm=@{}; $n=0
foreach($s in $spec.sentences){ $n++; $pcm[$n]=Render $voice[$s.who] $s.text $tmp }
# lay out
$items=New-Object System.Collections.ArrayList
$t=0.0; $rand=New-Object System.Random 11
$round=0
do {
  $n=0
  foreach($s in $spec.sentences){
    $n++
    $gap=[double]$s.gap; if($Mode -eq 'dense'){ $gap=3+$rand.NextDouble()*6 }
    $start=$t+$gap; $dur=$pcm[$n].Length/32000.0
    [void]$items.Add([pscustomobject]@{id=$items.Count+1;who=$s.who;kind=$s.kind;card=$s.card;text=$s.text;start=[math]::Round($start,2);end=[math]::Round($start+$dur,2);n=$n})
    $t=$start+$dur
    if($Mode -eq 'dense' -and $t -gt $Seconds){ break }
  }
  $round++
} while($Mode -eq 'dense' -and $t -lt $Seconds)
$total=[math]::Ceiling($t+8)
foreach($who in 'you','others'){
  $buf=New-Object byte[] ($total*32000)
  foreach($it in $items){ if($it.who -eq $who){ $p=$pcm[$it.n]; [Array]::Copy($p,0,$buf,[int]([math]::Round($it.start*16000))*2,$p.Length) } }
  $name= if($who -eq 'you'){'mic.wav'}else{'sys.wav'}
  $fs=[IO.File]::Create((Join-Path $Out $name)); $bw=New-Object IO.BinaryWriter $fs
  $bw.Write([Text.Encoding]::ASCII.GetBytes('RIFF')); $bw.Write([int](36+$buf.Length)); $bw.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt '))
  $bw.Write([int]16); $bw.Write([int16]1); $bw.Write([int16]1); $bw.Write([int]16000); $bw.Write([int]32000); $bw.Write([int16]2); $bw.Write([int16]16)
  $bw.Write([Text.Encoding]::ASCII.GetBytes('data')); $bw.Write([int]$buf.Length); $bw.Write($buf); $bw.Close()
}
@{name=$spec.name; seconds=$total; sentences=$items; events=$spec.events; voices=$voice} | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $Out 'script.json') -Encoding utf8
"{0}: {1} sentences, {2} s" -f $spec.name,$items.Count,$total
