function Runs($name) { [bool](Get-Process $name -ErrorAction SilentlyContinue) }
# Writes into the search field of the open overlay, so that the program is in the first row.
function Find($text, $y = 293) { At 120 $y; if (InFront (Overlay)) { [Windows.Forms.SendKeys]::SendWait('^a'); Pump 100; [Windows.Forms.SendKeys]::SendWait($text); Pump 900 } else { Say 'the overlay is not in front' } }
$p = Start-Process $polite -PassThru; $s = Start-Process $stubborn -PassThru; $w = Start-Process $writer -PassThru
Start-Process notepad; Pump 3000
$shell = New-Object -ComObject WScript.Shell; Say "Notepad in front: $($shell.AppActivate('Notepad'))"; Pump 500; [Windows.Forms.SendKeys]::SendWait('not saved yet'); Pump 1000; Picture 'notepad'
[void](OpenPatiently $cpu 'cpu'); Pump 500
Find 'aapolite'; At 185 348; Picture 'polite-question'; At 68 512 $true
Say "polite program gone after the click: $(WaitFor 4 { -not (Runs 'aapolite') }) ms more"; Pump 800; Picture 'polite-after'
Find 'aastubborn'; At 185 348; At 68 512; Pump 5500; Say "stubborn program still runs: $(Runs 'aastubborn')"; Picture 'stubborn-still'
At 68 512; Say "stubborn program gone: $(WaitFor 4 { -not (Runs 'aastubborn') }) ms more"; Pump 800; Picture 'stubborn-after'
Find 'notepad'; At 185 348; At 68 512; Pump 2500; Say "Notepad still runs and asks: $(Runs 'notepad')"; Picture 'notepad-asks'
if (-not (Overlay)) { Say 'the overlay closed when Notepad came to the front'; Away; Pump 700; [void](OpenPatiently $cpu 'cpu again') }
Find 'explorer'; At 185 348; Picture 'explorer'
CloseOverlay
[void](OpenPatiently $disk 'disk'); Pump 1500; At 185 318 $false; Picture 'disk'; At 185 318; Picture 'disk-question'; At 166 512; Say "writer gone: $(WaitFor 4 { -not (Runs 'aawriter') }) ms more"; Pump 2500; Picture 'disk-after'
CloseOverlay; Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force
