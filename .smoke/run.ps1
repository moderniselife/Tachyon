param($Pkg)
$ErrorActionPreference='Continue'
Get-ComputerInfo OsName,OsVersion,OsArchitecture | fl
if ((Get-ComputerInfo).OsProductType -ne 'WorkStation') { Install-WindowsFeature Server-Media-Foundation | fl }
Get-ItemProperty HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System EnableLUA,FilterAdministratorToken -EA SilentlyContinue | fl EnableLUA,FilterAdministratorToken
reg add HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock /t REG_DWORD /f /v AllowAllTrustedApps /d 1 | Out-Null
reg add HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock /t REG_DWORD /f /v AllowDevelopmentWithoutDevLicense /d 1 | Out-Null
$dumps="$env:RUNNER_TEMP\dumps"; mkdir $dumps -Force | Out-Null
$k='HKLM\SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps'
reg add $k /f /v DumpFolder /t REG_EXPAND_SZ /d $dumps | Out-Null; reg add $k /f /v DumpType /t REG_DWORD /d 1 | Out-Null
Import-Certificate -FilePath (Get-ChildItem $Pkg -Recurse -Filter *.cer | select -First 1).FullName -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
$arch = if ($Pkg -match 'ARM64') {'ARM64'} else {'x64'}
$main = Get-ChildItem $Pkg -Recurse -Include *.msix,*.appx | ? { $_.FullName -notmatch '\\Dependencies\\' } | select -First 1
$deps = Get-ChildItem $Pkg -Recurse -Include *.msix,*.appx | ? { $_.FullName -match "\\Dependencies\\$arch\\" }
"main $($main.FullName)"; $deps.Name
Add-AppxPackage -Path $main.FullName -DependencyPath $deps.FullName -ForceApplicationShutdown
$p = Get-AppxPackage Tachyon.XboxNative; $p | fl PackageFullName,Status
CheckNetIsolation LoopbackExempt -a "-n=$($p.PackageFamilyName)"
$srv = Start-Process node -ArgumentList "$PSScriptRoot\server.js" -PassThru -RedirectStandardOutput "$env:RUNNER_TEMP\server.log" -NoNewWindow
$ls="$env:LOCALAPPDATA\Packages\$($p.PackageFamilyName)\LocalState"; mkdir $ls -Force | Out-Null
$sum=@()
foreach ($c in 'mp4','mkv','mkveac3','hevc','hls','broken') {
  "`n================ $c"
  Get-ChildItem $ls -File -EA SilentlyContinue | Remove-Item -Force -EA SilentlyContinue
  Set-Content "$ls\case.txt" $c -NoNewline
  $t0=Get-Date
  Start-Process "shell:AppsFolder\$($p.PackageFamilyName)!App"
  Start-Sleep 12
  if ($c -eq 'mp4') { Add-Type -AssemblyName System.Windows.Forms,System.Drawing; try { $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object Drawing.Bitmap $b.Width,$b.Height; [Drawing.Graphics]::FromImage($i).CopyFromScreen(0,0,0,0,$i.Size); $i.Save("$dumps\screen.png") } catch { "no screenshot: $_" } }
  Start-Sleep 20
  $a=Get-Process Tachyon.XboxNative -EA SilentlyContinue
  $log=Get-Content "$ls\smoke.log" -Raw -EA SilentlyContinue
  $r = if ($log -match 'DONE') {'SURVIVED'} elseif ($log) {'CRASHED'} else {'NEVER STARTED'}
  $sum += "$c : $r (process alive: $([bool]$a))"
  "$c : $r"; "--- smoke.log"; $log
  foreach ($f in 'running.txt','last-crash.json','last-background-failure.json') { "--- $f"; Get-Content "$ls\$f" -Raw -EA SilentlyContinue }
  $a | Stop-Process -Force
  Get-WinEvent -FilterHashtable @{LogName='Application';StartTime=$t0} -EA SilentlyContinue | ? { $_.ProviderName -match 'Error|\.NET' } | select -First 4 | % { "--- event $($_.ProviderName) $($_.Id)"; $_.Message }
  if (-not $log) { Get-WinEvent -FilterHashtable @{LogName='Microsoft-Windows-TWinUI/Operational';StartTime=$t0} -EA SilentlyContinue | select -First 5 | % { $_.Message } }
}
"`n================ killed while playing"
foreach ($n in 1..3) {
  Remove-Item "$ls\smoke.log" -EA SilentlyContinue; Set-Content "$ls\case.txt" 'mkv' -NoNewline
  Start-Process "shell:AppsFolder\$($p.PackageFamilyName)!App"
  Start-Sleep 10
  Get-Process Tachyon.XboxNative -EA SilentlyContinue | Stop-Process -Force
  "--- run $n, trail left behind"; Get-Content "$ls\running.txt" -Raw -EA SilentlyContinue
}
Remove-Item "$ls\case.txt" -EA SilentlyContinue
Get-Process | ? MainWindowTitle | select Name,MainWindowTitle | ft
Start-Process "shell:AppsFolder\$($p.PackageFamilyName)!App"
Start-Sleep 15
"--- report after the restart"; Get-Content "$ls\last-crash.json" -Raw -EA SilentlyContinue
Get-Process Tachyon.XboxNative -EA SilentlyContinue | Stop-Process -Force
"`n================ server"; Get-Content "$env:RUNNER_TEMP\server.log" | select -Last 160
Stop-Process $srv.Id -Force
"`n================ SUMMARY"; $sum
exit 0
