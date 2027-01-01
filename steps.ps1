# First look: where things are.
$p = Start-Process $polite -PassThru; $s = Start-Process $stubborn -PassThru; $w = Start-Process $writer -PassThru; Pump 6000
[void](OpenPatiently $cpu 'cpu'); Size 'cpu'; Pump 1500; Picture 'cpu'
At 120 420 $false; Picture 'cpu-hover'; CloseOverlay
[void](OpenPatiently $disk 'disk'); Size 'disk'; Pump 2500; Picture 'disk'
At 120 420 $false; Picture 'disk-hover'; CloseOverlay
