# Alo's one administrator step, run by Alo-Setup.exe (Windows asks "Yes" once).
#   -OldAlo  removes an older Alo that was installed for all users in Program Files
#   -Msi     installs RustDesk silently (left out when RustDesk is already installed)
# Then sets a strong permanent RustDesk password and hands the ID and password to Alo, which passes
# them to the server once during pairing and deletes the file.
param(
    [string]$Owner = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name,
    [string]$Msi = "",
    [string]$OldAlo = ""
)
$ErrorActionPreference = "Stop"
$exe = "C:\Program Files\RustDesk\rustdesk.exe"
$out = "C:\ProgramData\Alo"
# A folder someone else made first could point anywhere, and this runs as administrator: start afresh
if ((Test-Path $out) -and ((Get-Item $out -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "$out is a link" }
New-Item -ItemType Directory -Force -Path $out | Out-Null
Start-Transcript -Path (Join-Path $out "setup.log") -Force | Out-Null

if ($OldAlo -and (Test-Path (Join-Path $OldAlo "unins000.exe"))) {
    Start-Process -FilePath (Join-Path $OldAlo "unins000.exe") -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -Wait
}

if ($Msi -and -not (Test-Path $exe)) {
    $p = Start-Process msiexec.exe -ArgumentList "/i", "`"$Msi`"", "/qn", "CREATESTARTMENUSHORTCUTS=`"N`"", "CREATEDESKTOPSHORTCUTS=`"N`"", "INSTALLPRINTER=`"N`"" -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "RustDesk install failed: $($p.ExitCode)" }
}
if (-not (Test-Path $exe)) { Stop-Transcript | Out-Null; exit 0 }

# Wait for the RustDesk service to come up after the silent install
for ($i = 0; $i -lt 30 -and -not (Get-Service -Name "RustDesk" -ErrorAction SilentlyContinue); $i++) {
    Start-Sleep -Seconds 2
}
Start-Sleep -Seconds 3

# 20 random characters from an unambiguous alphabet
$alphabet = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789".ToCharArray()
$bytes = New-Object byte[] 20
[System.Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$password = -join ($bytes | ForEach-Object { $alphabet[$_ % $alphabet.Length] })

& $exe --password $password | Out-String | Out-Null

# Only accept the permanent password (no one-time codes a scammer could ask her to read out).
# Option name taken from RustDesk's settings; harmless if a future version renames it.
# approve-mode matters most: RustDesk's default also lets a stranger in if she clicks Accept, with no password.
# The rest are doors the family doesn't use.
$options = [ordered]@{
    "verification-method" = "use-permanent-password"
    "approve-mode" = "password"
    "allow-remote-config-modification" = "N"
    "enable-lan-discovery" = "N"
    "direct-server" = "N"
    "enable-tunnel" = "N"
    "enable-terminal" = "N"
    "enable-camera" = "N"
}
foreach ($o in $options.Keys) { try { & $exe --option $o $options[$o] | Out-String | Out-Null } catch { } }
if ("$(& $exe --option approve-mode | Out-String)".Trim() -ne "password") { Write-Output "WARNING: approve-mode is not set" }

$id = ""
for ($i = 0; $i -lt 10 -and -not $id; $i++) {
    $id = (& $exe --get-id | Out-String).Trim()
    if (-not $id) { Start-Sleep -Seconds 2 }
}

# Only SYSTEM, administrators and the person Alo runs for may read it (not whoever typed the admin
# password). Locked before the password goes in, so there is no moment when others can read it.
$file = Join-Path $out "rustdesk.json"
Remove-Item -Path $file -Force -ErrorAction SilentlyContinue
New-Item -ItemType File -Path $file | Out-Null
$acl = New-Object System.Security.AccessControl.FileSecurity
$acl.SetAccessRuleProtection($true, $false)
foreach ($who in @("NT AUTHORITY\SYSTEM", "BUILTIN\Administrators", $Owner)) {
    try { $acl.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($who, "FullControl", "Allow"))) } catch { }
}
Set-Acl -Path $file -AclObject $acl
# ASCII: Windows PowerShell's UTF8 adds a byte-order mark
@{ rustdesk_id = $id; rustdesk_password = $password } | ConvertTo-Json | Set-Content -Path $file -Encoding ASCII
Stop-Transcript | Out-Null
