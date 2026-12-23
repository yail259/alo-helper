# Alo's remote-help switch. RustDesk stays off (service disabled, nothing running) except while a family
# member has been let in. It lives in Program Files, so only an administrator can change it, and two
# scheduled tasks run it as SYSTEM with a fixed argument: Alo can ask for "open" and "close", nothing else.
#   open    start RustDesk with a new random password, hand it to Alo, switch off again when it's over
#   close   forget that password and switch RustDesk off
#   setup   once, from setup_rustdesk.ps1 (administrator)
#   remove  from Alo's uninstaller (administrator)
param([ValidateSet("open", "close", "setup", "remove")][string]$Do = "close")
$ErrorActionPreference = "Stop"
if ($env:PROCESSOR_ARCHITEW6432) {   # started by the 32-bit uninstaller: use the real PowerShell
    & "$env:WINDIR\sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Do $Do
    exit $LASTEXITCODE
}

$dir = "C:\Program Files\Alo Remote Help"
$data = "C:\ProgramData\Alo"
$exe = "C:\Program Files\RustDesk\rustdesk.exe"
$session = "$data\help.json"
$openTask = "Alo remote help open"
$closeTask = "Alo remote help close"
$maxMinutes = 120      # a visit never lasts longer than this
$emptyMinutes = 15     # nobody connected for this long: over

function Write-Log([string]$text) {
    $log = "$dir\gate.log"
    if ((Test-Path $log) -and (Get-Item $log).Length -gt 200KB) { Move-Item $log "$log.1" -Force }
    Add-Content -Path $log -Value ("{0:yyyy-MM-dd HH:mm:ss} {1}: {2}" -f (Get-Date), $Do, $text)
}

function Read-Config { Get-Content "$dir\config.json" -Raw | ConvertFrom-Json }

# 24 random characters from an unambiguous alphabet
function New-Secret {
    $alphabet = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789"
    $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
    $b = New-Object byte[] 1
    $out = ""
    while ($out.Length -lt 24) {
        $rng.GetBytes($b)
        if ($b[0] -lt 224) { $out += $alphabet[$b[0] % 56] }   # 224 = 4 x 56: every character equally likely
    }
    $out
}

# Runs a RustDesk command and returns what it printed; never hangs.
function Invoke-Rd([string]$arguments) {
    $i = New-Object System.Diagnostics.ProcessStartInfo $exe, $arguments
    $i.UseShellExecute = $false; $i.RedirectStandardOutput = $true; $i.CreateNoWindow = $true
    $p = [System.Diagnostics.Process]::Start($i)
    $read = $p.StandardOutput.ReadToEndAsync()
    if (-not $p.WaitForExit(20000)) { try { $p.Kill() } catch { }; return "" }
    if ($read.Wait(3000)) { return "$($read.Result)".Trim() }
    ""
}

function Test-Running { $s = Get-Service RustDesk -ErrorAction SilentlyContinue; $s -and $s.Status -eq "Running" }

function Stop-Rd {
    Remove-Item $session -Force -ErrorAction SilentlyContinue
    if (-not (Get-Service RustDesk -ErrorAction SilentlyContinue)) { return }
    # the password just used stops working even if RustDesk is started by hand later
    if (Test-Running) { try { Invoke-Rd "--password $(New-Secret)" | Out-Null } catch { } }
    Set-Service RustDesk -StartupType Disabled
    Stop-Service RustDesk -Force -ErrorAction SilentlyContinue
    for ($n = 0; $n -lt 10; $n++) {
        Get-Process rustdesk -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 500
        if (-not (Test-Running) -and -not (Get-Process rustdesk -ErrorAction SilentlyContinue)) { Write-Log "off"; return }
    }
    Write-Log "WARNING: RustDesk did not stop"
}

# Starts RustDesk, makes sure it only lets in someone with the password, and returns its ID and a new password.
function Start-Rd {
    Set-Service RustDesk -StartupType Manual
    Start-Service RustDesk
    $id = ""
    for ($n = 0; $n -lt 20 -and -not $id; $n++) { Start-Sleep -Seconds 1; $id = Invoke-Rd "--get-id" }
    if ($id -notmatch '^\d{6,16}$') { throw "RustDesk gave no ID" }
    $options = [ordered]@{
        "verification-method" = "use-permanent-password"   # no one-time codes to read out to a caller
        "approve-mode" = "password"                        # its default also lets anyone in on one Accept click
        "allow-remote-config-modification" = "N"
        "enable-lan-discovery" = "N"
        "direct-server" = "N"
        "enable-tunnel" = "N"
        "enable-terminal" = "N"
        "enable-camera" = "N"
    }
    for ($n = 0; $n -lt 8; $n++) {
        foreach ($o in $options.Keys) { Invoke-Rd "--option $o $($options[$o])" | Out-Null }
        if ((Invoke-Rd "--option approve-mode") -eq "password" -and (Invoke-Rd "--option verification-method") -eq "use-permanent-password") { break }
        Start-Sleep -Seconds 1
    }
    if ((Invoke-Rd "--option approve-mode") -ne "password") { throw "RustDesk did not take the password-only setting" }
    $password = New-Secret
    for ($n = 0; $n -lt 8; $n++) {
        if ((Invoke-Rd "--password $password") -match "Done") { return @{ id = $id; password = $password } }
        Start-Sleep -Seconds 1
    }
    throw "RustDesk did not take the new password"
}

# A file only SYSTEM, administrators and Alo's person can read. Locked before anything goes in.
function Write-Session($content) {
    Remove-Item $session -Force -ErrorAction SilentlyContinue
    New-Item -ItemType File -Path $session | Out-Null
    $acl = New-Object System.Security.AccessControl.FileSecurity
    $acl.SetAccessRuleProtection($true, $false)
    foreach ($sid in "S-1-5-18", "S-1-5-32-544") {
        $acl.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule((New-Object System.Security.Principal.SecurityIdentifier $sid), "FullControl", "Allow")))
    }
    $acl.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule((New-Object System.Security.Principal.SecurityIdentifier (Read-Config).owner), "Read", "Allow")))
    Set-Acl -Path $session -AclObject $acl
    $content["at"] = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    $content | ConvertTo-Json | Set-Content -Path $session -Encoding ASCII
}

function Get-RdEntry {
    Get-ItemProperty HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\* -ErrorAction SilentlyContinue |
        Where-Object { $_.PSObject.Properties["DisplayName"] -and $_.DisplayName -eq "RustDesk" } | Select-Object -First 1
}

function Get-MsiVersion([string]$path) {
    $call = { param($o, $name, $kind, $a) $o.GetType().InvokeMember($name, $kind, $null, $o, $a) }
    $db = & $call (New-Object -ComObject WindowsInstaller.Installer) "OpenDatabase" "InvokeMethod" @($path, 0)
    $view = & $call $db "OpenView" "InvokeMethod" @("SELECT Value FROM Property WHERE Property='ProductVersion'")
    & $call $view "Execute" "InvokeMethod" $null | Out-Null
    $v = & $call (& $call $view "Fetch" "InvokeMethod" $null) "StringData" "GetProperty" @(1)
    & $call $view "Close" "InvokeMethod" $null | Out-Null
    [version]$v
}

# Installs RustDesk from Alo's folder if it's missing or older. That folder is the person's own, so the file
# is copied here first and must be signed by RustDesk's maker.
function Install-Rd {
    $msi = (Read-Config).msi
    if (-not $msi -or -not (Test-Path $msi)) { return }
    $f = Get-Item $msi
    $stamp = "$($f.Length) $($f.LastWriteTimeUtc.Ticks)"
    $have = Test-Path $exe
    if ($have -and (Test-Path "$dir\msi.seen") -and (Get-Content "$dir\msi.seen" -Raw).Trim() -eq $stamp) { return }
    $copy = "$dir\rustdesk.msi"
    try {
        Copy-Item $msi $copy -Force
        $sig = Get-AuthenticodeSignature $copy
        if ($sig.Status -ne "Valid" -or $sig.SignerCertificate.Subject -notmatch '(^|, )O=Purslane(,|$)') { throw "the RustDesk installer isn't signed by its maker" }
        $entry = Get-RdEntry
        if (-not $have -or ($entry -and (Get-MsiVersion $copy) -gt [version]$entry.DisplayVersion)) {
            $p = Start-Process msiexec.exe -ArgumentList "/i", "`"$copy`"", "/qn", "/norestart", "CREATESTARTMENUSHORTCUTS=`"N`"", "CREATEDESKTOPSHORTCUTS=`"N`"", "INSTALLPRINTER=`"N`"" -Wait -PassThru
            if ($p.ExitCode -notin 0, 3010) { throw "RustDesk install failed: $($p.ExitCode)" }
            for ($n = 0; $n -lt 30 -and -not (Get-Service RustDesk -ErrorAction SilentlyContinue); $n++) { Start-Sleep -Seconds 1 }
            Write-Log "RustDesk installed"
        }
        Set-Content "$dir\msi.seen" $stamp
    } finally { Remove-Item $copy -Force -ErrorAction SilentlyContinue }
}

switch ($Do) {
    "setup" {
        Install-Rd
        if (-not (Test-Path $exe)) { throw "RustDesk isn't installed" }
        try { Start-Rd | Out-Null; Write-Log "set up" } finally { Stop-Rd }
    }
    "open" {
        try {
            Write-Session (Start-Rd)
            Write-Log "on"
        } catch {
            Write-Log "couldn't open: $_"
            Stop-Rd
            Write-Session @{ error = "$_" }
            Start-Sleep -Seconds 20
            Remove-Item $session -Force -ErrorAction SilentlyContinue
            exit 1
        }
        try {
            $start = Get-Date; $seen = $start; $n = 0
            while (((Get-Date) - $start).TotalMinutes -lt $maxMinutes -and ((Get-Date) - $seen).TotalMinutes -lt $emptyMinutes) {
                Start-Sleep -Seconds 1
                if (-not (Test-Running)) { break }     # "close" ran, or RustDesk stopped
                if (++$n -eq 20) { Remove-Item $session -Force -ErrorAction SilentlyContinue }   # Alo has read it by now
                # RustDesk shows its connection window (--cm) while somebody is connected
                if ($n % 10 -eq 0 -and (Get-CimInstance Win32_Process -Filter "Name='rustdesk.exe'" | Where-Object { $_.CommandLine -match '--cm' })) { $seen = Get-Date }
            }
        } finally { Stop-Rd }
    }
    "close" {
        Stop-Rd
        # a newer RustDesk that came with an Alo update; installing it can switch the service on again
        try { Install-Rd } catch { Write-Log "RustDesk not updated: $_" } finally { Stop-Rd }
    }
    "remove" {
        Stop-Rd
        foreach ($t in $openTask, $closeTask) { Unregister-ScheduledTask -TaskName $t -Confirm:$false -ErrorAction SilentlyContinue }
        if ((Read-Config).ours) {
            $entry = Get-RdEntry
            if ($entry -and $entry.PSChildName -match '^\{[0-9A-Fa-f-]+\}$') { Start-Process msiexec.exe -ArgumentList "/x", $entry.PSChildName, "/qn", "/norestart" -Wait }
        }
        Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue
        Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
