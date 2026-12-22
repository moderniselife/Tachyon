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
Add-Type @"
using System; using System.Runtime.InteropServices;
public class Res { [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Ansi)] public struct DM { [MarshalAs(UnmanagedType.ByValTStr, SizeConst=32)] public string n; public short a,b,size,extra; public int fields,x,y,o,f; public short c,d,e,g,h; [MarshalAs(UnmanagedType.ByValTStr, SizeConst=32)] public string form; public short log; public int bpp,w,hh,flags,hz,i1,i2,i3,i4,i5,i6,i7,i8; }
[DllImport("user32.dll")] static extern int EnumDisplaySettings(string n,int m,ref DM d); [DllImport("user32.dll")] static extern int ChangeDisplaySettings(ref DM d,int f);
public static int Set(int w,int h){ DM d=new DM(); d.size=(short)Marshal.SizeOf(typeof(DM)); EnumDisplaySettings(null,-1,ref d); d.w=w; d.hh=h; d.fields=0x80000|0x100000; return ChangeDisplaySettings(ref d,0);} }
"@
"resolution: $([Res]::Set(1920,1080))"
$sum=@()
foreach ($c in 'all') {
  "`n================ $c"
  Get-ChildItem $ls -File -EA SilentlyContinue | Remove-Item -Force -EA SilentlyContinue
  Set-Content "$ls\case.txt" $c -NoNewline
  $t0=Get-Date
  Start-Process "shell:AppsFolder\$($p.PackageFamilyName)!App"
  for ($w=0; $w -lt 75; $w++) { Start-Sleep 3; if ((Get-Content "$ls\smoke.log" -Raw -EA SilentlyContinue) -match 'DONE|HARNESS') { break } }
  try { Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object Drawing.Bitmap $b.Width,$b.Height; [Drawing.Graphics]::FromImage($i).CopyFromScreen(0,0,0,0,$i.Size); $i.Save("$dumps\screen.png") } catch { "no screenshot: $_" }
  Copy-Item "$ls\shot-*.jpg","$ls\smoke.log" $dumps -EA SilentlyContinue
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
"`n================ server"; Get-Content "$env:RUNNER_TEMP\server.log" | select -Last 160
Stop-Process $srv.Id -Force
"`n================ SUMMARY"; $sum
exit 0
