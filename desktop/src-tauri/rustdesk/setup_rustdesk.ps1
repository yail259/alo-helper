# Alo's one administrator step, run by Alo-Setup.exe (Windows asks "Yes" once): installs RustDesk if it's
# missing and the switch that keeps it off (gate.ps1) with its two scheduled tasks.
param(
    [string]$Owner = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name,
    [string]$Msi = ""
)
$ErrorActionPreference = "Stop"
# Alo's installer is a 32-bit program and starts 32-bit PowerShell; this needs the real one
if ($env:PROCESSOR_ARCHITEW6432) {
    & "$env:WINDIR\sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Owner $Owner -Msi $Msi
    exit $LASTEXITCODE
}
$dir = "C:\Program Files\Alo Remote Help"
$data = "C:\ProgramData\Alo"
$exe = "C:\Program Files\RustDesk\rustdesk.exe"
$sid = (New-Object System.Security.Principal.NTAccount $Owner).Translate([System.Security.Principal.SecurityIdentifier]).Value

# Where the password is handed over. Anyone can make a folder in ProgramData, so take it over: only
# administrators write, Alo's person reads.
if ((Test-Path $data) -and ((Get-Item $data -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "$data is a link" }
New-Item -ItemType Directory -Force -Path $data | Out-Null
$admins = New-Object System.Security.Principal.SecurityIdentifier "S-1-5-32-544"
$acl = New-Object System.Security.AccessControl.DirectorySecurity
$acl.SetOwner($admins)
$acl.SetAccessRuleProtection($true, $false)
foreach ($rule in @(@("S-1-5-18", "FullControl"), @("S-1-5-32-544", "FullControl"), @($sid, "ReadAndExecute"))) {
    $acl.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule((New-Object System.Security.Principal.SecurityIdentifier $rule[0]), $rule[1], "ContainerInherit,ObjectInherit", "None", "Allow")))
}
Set-Acl -Path $data -AclObject $acl
# from older versions: a file with a RustDesk password that never changed
Remove-Item "$data\rustdesk.json", "$data\setup.log" -Force -ErrorAction SilentlyContinue

New-Item -ItemType Directory -Force -Path $dir | Out-Null
$ours = -not (Test-Path $exe)
if (Test-Path "$dir\config.json") { $ours = [bool](Get-Content "$dir\config.json" -Raw | ConvertFrom-Json).ours }
Copy-Item (Join-Path $PSScriptRoot "gate.ps1") "$dir\gate.ps1" -Force
@{ owner = $sid; msi = $Msi; ours = $ours } | ConvertTo-Json | Set-Content "$dir\config.json" -Encoding UTF8

# Run as SYSTEM; Alo's person may start them (and nothing else)
foreach ($t in @("open", "close")) {
    $action = New-ScheduledTaskAction -Execute "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" -Argument "-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$dir\gate.ps1`" -Do $t"
    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances IgnoreNew -ExecutionTimeLimit (New-TimeSpan -Hours 3) -Hidden
    $principal = New-ScheduledTaskPrincipal -UserId "S-1-5-18" -LogonType ServiceAccount -RunLevel Highest
    Register-ScheduledTask -TaskName "Alo remote help $t" -Description "Alo's remote help: RustDesk is off unless the family has been let in." -Action $action -Settings $settings -Principal $principal -Force | Out-Null
    $svc = New-Object -ComObject Schedule.Service
    $svc.Connect()
    $svc.GetFolder("\").GetTask("Alo remote help $t").SetSecurityDescriptor("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;$sid)", 0)
}

& "$dir\gate.ps1" -Do setup
