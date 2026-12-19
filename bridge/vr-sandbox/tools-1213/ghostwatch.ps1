$end = (Get-Date).AddMinutes(110)
. "C:\Users\Enzo\.orbiters-build\night-1119\batch-1213\tools\ghosts.ps1" | Out-Null
while ((Get-Date) -lt $end) {
  $g = & "C:\Users\Enzo\.orbiters-build\night-1119\batch-1213\tools\ghosts.ps1" | Where-Object { $_ -match 'class=Ghost' -or ($_ -match 'hung=True' -and $_ -notmatch 'class=IME') }
  foreach ($line in $g) { "$(Get-Date -Format HH:mm:ss) $line" | Out-File -Append -Encoding utf8 "C:\Users\Enzo\.orbiters-build\night-1119\batch-1213\tools\ghosts.log" }
  Start-Sleep 3
}
