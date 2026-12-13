# SPDX-License-Identifier: GPL-2.0-or-later
<#
.SYNOPSIS
  OpenDM858 on a Rigol DM858 over the network: backup, install, restore, status.

.DESCRIPTION
  Talks to the meter's stock (Rigol/Android) system over adb (TCP port 55555). The install writes
  ONLY the recovery slot p10 - the stock loader, boot image, system, calibration and licence stay
  as they are, so the meter keeps booting the Rigol software; OpenDM858 starts on demand.

    dm858.ps1 status                      which system runs, what is in the recovery slot
    dm858.ps1 backup  [-IncludeUserData]  everything needed to bring the meter back, verified
    dm858.ps1 backup -Resume DIR           finish an interrupted backup: its verified files are kept
    dm858.ps1 install [-Boot]             firmware\opendm858-update.img into p10 (needs a backup)
    dm858.ps1 update  [-Boot]             the same image, from whichever system runs: the stock over adb,
                                          OpenDM858 over its web page (http://IP/update)
    dm858.ps1 restore [-From DIR] [-Partitions recovery,misc,boot,env,loader]
    dm858.ps1 boot-opendm858              from the stock: reboot into OpenDM858
    dm858.ps1 boot-stock                  from OpenDM858 (ssh): every power-on boots the stock again

  -Ip (default 192.168.178.41), -Port (55555), -BackupDir (default %USERPROFILE%\DM858-backups),
  -Yes skips the confirmation questions.
#>
param(
    [Parameter(Position = 0)]
    [ValidateSet('status', 'backup', 'install', 'update', 'restore', 'boot-opendm858', 'boot-stock')]
    [string]$Command = 'status',
    [string]$Ip = '192.168.178.41',
    [int]$Port = 55555,
    [int]$WebPort = 80,
    [string]$BackupDir = (Join-Path $env:USERPROFILE 'DM858-backups'),
    [string]$Image = '',
    [switch]$IncludeUserData,
    [switch]$Boot,
    [ValidateSet('stock', 'dhcp', 'keep')]
    [string]$Network = 'stock',
    [string]$From = '',
    [string[]]$Partitions = @('recovery'),
    [switch]$NoBackupCheck,
    [string]$Resume = '',
    [switch]$Yes
)

$ErrorActionPreference = 'Stop'
$Repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$Serial = "${Ip}:$Port"
$Tmp = '/data/local/tmp/opendm858'

function Say([string]$msg) { Write-Host "dm858: $msg" }
function Fail([string]$msg) { Write-Host "dm858: $msg" -ForegroundColor Red; exit 1 }
function Warn([string]$msg) { Write-Host "dm858: $msg" -ForegroundColor Yellow }

# ---------------------------------------------------------------- adb plumbing

$Adb = (Get-Command adb -ErrorAction SilentlyContinue).Source
if (-not $Adb) { Fail 'adb not found - install the Android platform tools (winget install Google.PlatformTools)' }

# adb without the device selector (connect, disconnect); stderr is text, not an error
function AdbRaw([string[]]$a) {
    $ErrorActionPreference = 'Continue'
    return (& $Adb @a 2>&1 | Out-String).Trim()
}

# adb, its output as text; throws on a failed command (Windows PowerShell turns any stderr line of
# a native program into an error under 'Stop' - hence the local 'Continue')
function Adb([string[]]$a) {
    $ErrorActionPreference = 'Continue'
    $out = & $Adb -s $Serial @a 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0) { throw "adb $($a -join ' '): $($out.Trim())" }
    return $out.Trim()
}

# a shell command on the meter, its output as text
function Sh([string]$cmd) { return Adb @('shell', $cmd) }

# an informational command: its output, whatever its exit status (a listing that does not match
# this meter's layout must not stop a backup)
function Sh-Info([string]$cmd) {
    try { return Sh "$cmd; true" } catch { return "($cmd failed: $_)" }
}

# binary-safe: the output of a meter command straight into a file. adb's stdout stream is copied
# byte for byte by .NET - no shell in between (cmd and Windows PowerShell both mangle the quoting
# of such a command line, and PowerShell's own pipeline would treat the bytes as text).
function Pull-Stream([string]$cmd, [string]$file) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Adb
    $psi.Arguments = "-s $Serial exec-out `"$cmd`""
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    $p = [System.Diagnostics.Process]::Start($psi)
    $err = $p.StandardError.ReadToEndAsync()
    $fs = [System.IO.File]::Create($file)
    try { $p.StandardOutput.BaseStream.CopyTo($fs, 1048576) } finally { $fs.Close() }
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "reading '$cmd' failed: $($err.Result.Trim())" }
}

function Md5-File([string]$file) { return (Get-FileHash -Algorithm MD5 -LiteralPath $file).Hash.ToLower() }
function Md5-Device([string]$cmd) { return ((Sh "$cmd | md5sum").Split(' ')[0]).ToLower() }

function Connect-Stock {
    Say "connecting to the meter at $Serial"
    $r = AdbRaw @('connect', $Serial)
    if ($r -notmatch 'connected') { Fail "no adb at ${Serial}: $r. Is the meter on and running its stock (Rigol) software?" }
    $state = AdbRaw @('-s', $Serial, 'get-state')
    if ($state -ne 'device') { Fail "adb state of ${Serial}: $state" }
    if ((Sh 'id -u') -ne '0') {
        Warn 'adb is not root - trying adb root'
        AdbRaw @('-s', $Serial, 'root') | Out-Null
        Start-Sleep -Seconds 3
        AdbRaw @('connect', $Serial) | Out-Null
        if ((Sh 'id -u') -ne '0') { Fail 'adb on this meter is not root - the partitions cannot be read or written' }
    }
    if ((Sh '[ -b /dev/block/mmcblk0p10 ] && [ -d /rigol ] && echo ok || echo no') -ne 'ok') {
        Fail 'this does not look like a stock DM858 (no /rigol, no mmcblk0p10)'
    }
    $ini = Sh 'f=$(find /rigol -name productconfig.ini 2>/dev/null | head -n 1); [ -n "$f" ] && cat "$f"'
    $model = ''; $sn = ''
    foreach ($l in ($ini -split "`n")) {
        if ($l -match '^\s*MODEL\s*=\s*(\S.*)$') { $model = $Matches[1].Trim() }
        if ($l -match '^\s*SN\s*=\s*(\S+)') { $sn = $Matches[1].Trim() }
    }
    if ($model -notmatch '845[89]') { Fail "productconfig.ini names MODEL '$model' - not a DM858/DM858E" }
    if (-not $sn) { $sn = (Sh 'getprop ro.serialno') }
    if (-not $sn) { $sn = 'unknown' }
    Say "meter: MODEL $model, serial $sn, stock system, adb root"
    return [pscustomobject]@{ Model = $model; Serial = $sn }
}

function Confirm([string]$question) {
    if ($Yes) { return }
    $a = Read-Host "$question [y/N]"
    if ($a -notmatch '^(y|yes|j|ja)$') { Fail 'stopped - nothing was changed' }
}

function Part-Size([string]$dev) {
    $n = Sh "cat /sys/class/block/$(Split-Path $dev -Leaf)/size 2>/dev/null || echo 0"
    return [int64]$n * 512
}

# ---------------------------------------------------------------- what a backup holds

# Name, block device, MiB to read (0 = the whole device), why it matters
$Raw = @(
    @{ Name = 'loader-0-36MiB'; Dev = '/dev/block/mmcblk0'; MiB = 36; Why = 'MBR, boot0/SPL and the stock U-Boot (before p2)' },
    @{ Name = 'mmcblk0boot0'; Dev = '/dev/block/mmcblk0boot0'; MiB = 0; Why = 'eMMC hardware boot partition 0' },
    @{ Name = 'mmcblk0boot1'; Dev = '/dev/block/mmcblk0boot1'; MiB = 0; Why = 'eMMC hardware boot partition 1' },
    @{ Name = 'p2-bootloader'; Dev = '/dev/block/mmcblk0p2'; MiB = 0; Why = 'FAT16 "Volumn": boot logo, loader files' },
    @{ Name = 'p5-env'; Dev = '/dev/block/mmcblk0p5'; MiB = 0; Why = 'the stock U-Boot environment' },
    @{ Name = 'p6-boot'; Dev = '/dev/block/mmcblk0p6'; MiB = 0; Why = 'the stock boot image (kernel, ramdisk)' },
    @{ Name = 'p9-misc'; Dev = '/dev/block/mmcblk0p9'; MiB = 0; Why = 'the boot command (boot-recovery)' },
    @{ Name = 'p10-recovery'; Dev = '/dev/block/mmcblk0p10'; MiB = 0; Why = 'the recovery slot (OpenDM858 goes here)' },
    @{ Name = 'p12-metadata'; Dev = '/dev/block/mmcblk0p12'; MiB = 0; Why = 'Android metadata' },
    @{ Name = 'p13-private'; Dev = '/dev/block/mmcblk0p13'; MiB = 0; Why = 'Allwinner private data' },
    @{ Name = 'p14-frp'; Dev = '/dev/block/mmcblk0p14'; MiB = 0; Why = 'factory reset protection' },
    @{ Name = 'p15-rigol'; Dev = '/dev/block/mmcblk0p15'; MiB = 0; Why = 'Rigol app, CALIBRATION, licence, productconfig' },
    @{ Name = 'p16-empty'; Dev = '/dev/block/mmcblk0p16'; MiB = 0; Why = 'unnamed' },
    @{ Name = 'p7-system'; Dev = '/dev/block/mmcblk0p7'; MiB = 0; Why = 'the Android system (1.5 GiB)' }
)
$UserData = @(
    @{ Name = 'p8-data'; Dev = '/dev/block/mmcblk0p8'; MiB = 0; Why = 'Android /data (16 GiB)' },
    @{ Name = 'p11-cache'; Dev = '/dev/block/mmcblk0p11'; MiB = 0; Why = 'Android /cache' },
    @{ Name = 'p17-alog'; Dev = '/dev/block/mmcblk0p17'; MiB = 0; Why = 'logs' },
    @{ Name = 'p1-udisk'; Dev = '/dev/block/mmcblk0p1'; MiB = 0; Why = 'the UDISK user volume (10 GiB)' }
)

# A partition (or the first MiB of the eMMC) into a file, in chunks of $ChunkMiB: each chunk is
# compared with an MD5 the meter computes of the same bytes and read again (3 tries) when it
# differs - one long adb stream lost its last bytes on a 1.5 GiB partition.
$ChunkMiB = 128
function Pull-Verified($p, [string]$file, [int64]$size) {
    $mib = [int64][math]::Ceiling($size / 1MB)
    $part = "$file.part"
    $out = [System.IO.File]::Create($file)
    try {
        for ($skip = 0; $skip -lt $mib; $skip += $ChunkMiB) {
            $count = [math]::Min($ChunkMiB, $mib - $skip)
            $cmd = "dd if=$($p.Dev) bs=1048576 skip=$skip count=$count 2>/dev/null"
            $want = Md5-Device $cmd
            $ok = $false
            for ($try = 1; $try -le 3 -and -not $ok; $try++) {
                Pull-Stream $cmd $part
                if ((Md5-File $part) -eq $want) { $ok = $true } else { Warn ("{0}: chunk at {1} MiB differs, reading it again ({2}/3)" -f $p.Name, $skip, $try) }
            }
            if (-not $ok) { throw "$($p.Name): the chunk at $skip MiB does not come over intact" }
            $in = [System.IO.File]::OpenRead($part)
            try { $in.CopyTo($out) } finally { $in.Close() }
            if ($mib -gt $ChunkMiB) { Write-Host ("        {0:N0} / {1:N0} MiB" -f [math]::Min($skip + $count, $mib), $mib) }
        }
    } finally {
        $out.Close()
        Remove-Item -LiteralPath $part -ErrorAction SilentlyContinue
    }
}

function Dd-Cmd($p) {
    if ($p.MiB -gt 0) { return "dd if=$($p.Dev) bs=1048576 count=$($p.MiB) 2>/dev/null" }
    return "dd if=$($p.Dev) bs=1048576 2>/dev/null"
}

# ---------------------------------------------------------------- commands

function Do-Backup {
    $m = Connect-Stock
    if ($Resume) {
        $dir = (Resolve-Path -LiteralPath $Resume).Path
        if ((Split-Path $dir -Leaf) -notlike "DM858-$($m.Serial)-*") { Fail "$dir is not a backup folder of meter $($m.Serial)" }
        Say "finishing the backup in $dir (verified files are kept)"
    } else {
        $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
        $dir = Join-Path $BackupDir "DM858-$($m.Serial)-$stamp"
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        Say "backup to $dir"
    }
    $list = @($Raw)
    if ($IncludeUserData) { $list += $UserData }
    $entries = @()
    $i = 0
    foreach ($p in $list) {
        $i++
        if ((Sh "[ -b $($p.Dev) ] && echo y || echo n") -ne 'y') { Say ("[{0}/{1}] {2}: not on this meter, skipped" -f $i, $list.Count, $p.Name); continue }
        $file = Join-Path $dir "$($p.Name).img"
        $size = if ($p.MiB -gt 0) { [int64]$p.MiB * 1MB } else { Part-Size $p.Dev }
        Write-Host ("dm858: [{0}/{1}] {2} ({3:N1} MiB) - {4}" -f $i, $list.Count, $p.Name, ($size / 1MB), $p.Why)
        $cmd = Dd-Cmd $p
        $md5 = ''
        if ($Resume -and (Test-Path -LiteralPath $file) -and (Get-Item -LiteralPath $file).Length -eq $size) {
            # an earlier run's file: kept when the meter still has exactly these bytes
            $md5 = Md5-File $file
            if ($md5 -eq (Md5-Device $cmd)) { Say "        kept (matches the meter)" } else { Warn '        differs from the meter: reading it again'; $md5 = '' }
        }
        if (-not $md5) {
            # every chunk is checked against the meter's own MD5 while it comes over
            Pull-Verified $p $file $size
            $md5 = Md5-File $file
        }
        $got = (Get-Item -LiteralPath $file).Length
        if ($size -gt 0 -and $got -ne $size) { Fail "$($p.Name): got $got bytes, the meter has $size" }
        $entries += [pscustomobject]@{ name = $p.Name; device = $p.Dev; mib = $p.MiB; bytes = $got; md5 = $md5; why = $p.Why }
    }
    # the text side: partition table, properties, the rigol files one by one
    Set-Content -LiteralPath (Join-Path $dir 'partitions.txt') -Value (Sh-Info 'cat /proc/partitions; echo; ls -l /dev/block/by-name/ /dev/block/platform/*/by-name/ 2>/dev/null')
    Set-Content -LiteralPath (Join-Path $dir 'getprop.txt') -Value (Sh-Info 'getprop')
    Set-Content -LiteralPath (Join-Path $dir 'rigol-files.txt') -Value (Sh-Info 'ls -lR /rigol 2>/dev/null')
    try { Pull-Stream 'tar -cf - -C /rigol data 2>/dev/null' (Join-Path $dir 'rigol-data.tar') } catch { Warn 'no tar on the meter: rigol-data.tar skipped (p15-rigol.img holds the same files)' }
    $manifest = [pscustomobject]@{
        tool = 'OpenDM858 dm858.ps1'; created = (Get-Date).ToString('s'); meter_model = $m.Model; meter_serial = $m.Serial
        address = $Serial; partitions = $entries
    }
    $manifest | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $dir 'manifest.json')
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'RESTORE.txt') -Destination (Join-Path $dir 'RESTORE.txt') -ErrorAction SilentlyContinue
    $total = ($entries | Measure-Object -Property bytes -Sum).Sum
    Say ("backup complete and verified: {0} partitions, {1:N0} MiB in {2}" -f $entries.Count, ($total / 1MB), $dir)
    Say 'it holds the meter''s calibration and licence: keep it, and keep it private'
}

# the newest verified backup of this meter, or $null
function Find-Backup([string]$sn) {
    if (-not (Test-Path -LiteralPath $BackupDir)) { return $null }
    $dirs = Get-ChildItem -LiteralPath $BackupDir -Directory | Sort-Object Name -Descending
    foreach ($d in $dirs) {
        $mf = Join-Path $d.FullName 'manifest.json'
        if (-not (Test-Path -LiteralPath $mf)) { continue }
        $j = Get-Content -Raw -LiteralPath $mf | ConvertFrom-Json
        if ($j.meter_serial -ne $sn) { continue }
        $names = @($j.partitions | ForEach-Object { $_.name })
        if (($names -contains 'p10-recovery') -and ($names -contains 'p15-rigol') -and ($names -contains 'loader-0-36MiB')) { return $d.FullName }
    }
    return $null
}

function Read-Net {
    # the stock's own network: the interface carrying $Ip, its prefix, the default gateway, DNS
    $addr = Sh 'ip -o -4 addr show 2>/dev/null'
    $prefix = 24
    foreach ($l in ($addr -split "`n")) {
        if ($l -match "inet\s+$([regex]::Escape($Ip))/(\d+)") { $prefix = [int]$Matches[1] }
    }
    $routes = Sh 'ip route show table all 2>/dev/null; ip route 2>/dev/null'
    $gw = ''
    foreach ($l in ($routes -split "`n")) { if (-not $gw -and $l -match '^default via (\d+\.\d+\.\d+\.\d+)') { $gw = $Matches[1] } }
    $dns = (Sh 'getprop net.dns1').Trim()
    if (-not $dns) { $dns = $gw }
    $bits = ('1' * $prefix).PadRight(32, '0')
    $mask = (0..3 | ForEach-Object { [convert]::ToInt32($bits.Substring($_ * 8, 8), 2) }) -join '.'
    return [pscustomobject]@{ Ip = $Ip; Mask = $mask; Gw = $gw; Dns = $dns }
}

function Do-Install {
    $img = if ($Image) { $Image } else { Join-Path $Repo 'firmware\opendm858-update.img' }
    $inst = Join-Path $Repo 'firmware\emmc-install.sh'
    if (-not (Test-Path -LiteralPath $img)) { Fail "no $img - build the firmware first (tools/dm858/build-firmware.sh)" }
    if (-not (Test-Path -LiteralPath $inst)) { $inst = Join-Path $Repo 'kernel\sunxi\emmc-install.sh' }
    $bytes = [System.IO.File]::ReadAllBytes($img)
    if ([System.Text.Encoding]::ASCII.GetString($bytes, 0, 8) -ne 'ANDROID!') { Fail "$img is not an Android boot image" }
    $m = Connect-Stock
    $slot = Part-Size '/dev/block/mmcblk0p10'
    if ($bytes.Length -gt $slot) { Fail "the image ($($bytes.Length) bytes) does not fit the recovery slot ($slot bytes)" }
    if ($bytes.Length % 2048 -ne 0) { Fail 'the image is not a whole number of 2 KiB pages' }
    if (-not $NoBackupCheck) {
        $bk = Find-Backup $m.Serial
        if (-not $bk) { Fail "no backup of meter $($m.Serial) in $BackupDir - run dm858.ps1 backup first" }
        Say "backup of this meter: $bk"
    }
    $md5 = Md5-File $img
    $pages = $bytes.Length / 2048
    Write-Host ''
    Say "will write $(Split-Path $img -Leaf) ($([math]::Round($bytes.Length / 1MB, 1)) MiB) into the recovery slot p10 - nothing else."
    Say 'the stock loader, boot image, system, calibration and licence are not touched;'
    Say 'the meter keeps booting the Rigol software.'
    Confirm 'Install OpenDM858 into the recovery slot now?'

    Sh "mkdir -p $Tmp" | Out-Null
    Adb @('push', $img, "$Tmp/opendm858-update.img") | Out-Null
    Adb @('push', $inst, "$Tmp/emmc-install.sh") | Out-Null
    $pushed = Md5-Device "cat $Tmp/opendm858-update.img"
    if ($pushed -ne $md5) { Fail "the copy on the meter differs (PC $md5, meter $pushed) - nothing written" }
    # emmc-install.sh backs p10 up to the meter's UDISK too, then writes it
    Write-Host (Sh "sh $Tmp/emmc-install.sh install $Tmp/opendm858-update.img --yes")
    $back = Md5-Device "dd if=/dev/block/mmcblk0p10 bs=2048 count=$pages 2>/dev/null"
    if ($back -ne $md5) { Fail "VERIFY FAILED: p10 reads back $back, the image is $md5 - restore with dm858.ps1 restore" }
    Say 'p10 verified: it holds the image byte for byte'
    Sh "rm -rf $Tmp" | Out-Null

    # the network OpenDM858 starts with: only when it has no settings of its own yet
    if ($Network -ne 'keep') {
        $has = Sh '[ -f /data/opendm858/state.txt ] && echo y || echo n'
        if ($has -eq 'y') {
            Say 'OpenDM858 network: its saved settings are kept (/data/opendm858/state.txt)'
        } else {
            $n = Read-Net
            if ($Network -eq 'dhcp') {
                $text = "net_mode=dhcp`nssh_enabled=1`n"
                Say 'OpenDM858 network: DHCP'
            } else {
                $text = "net_mode=static`nnet_ip=$($n.Ip)`nnet_mask=$($n.Mask)`nnet_gw=$($n.Gw)`nnet_dns=$($n.Dns)`nssh_enabled=1`n"
                Say "OpenDM858 network: like the stock - $($n.Ip) mask $($n.Mask) gateway $($n.Gw) dns $($n.Dns)"
            }
            $tf = [System.IO.Path]::GetTempFileName()
            [System.IO.File]::WriteAllText($tf, $text, (New-Object System.Text.UTF8Encoding($false)))
            Sh 'mkdir -p /data/opendm858' | Out-Null
            Adb @('push', $tf, '/data/opendm858/state.txt') | Out-Null
            Remove-Item -LiteralPath $tf
        }
    }
    Write-Host ''
    Say 'installed. The meter still boots the Rigol software on every power-on.'
    Say 'Start OpenDM858:  dm858.ps1 boot-opendm858   (adb reboot recovery)'
    Say 'Note: after that, the loader keeps booting OpenDM858 until you switch back -'
    Say '      in OpenDM858: Menu > System > Boot Default = Stock, then Reboot (or dm858.ps1 boot-stock).'
    if ($Boot) { Do-BootOpen -Connected }
}

# CRC-32 (the zlib one), to check what the meter received
Add-Type -TypeDefinition @'
public static class Dm858Crc {
    public static uint Crc32(byte[] d) {
        uint c = 0xFFFFFFFF;
        foreach (byte b in d) { c ^= b; for (int k = 0; k < 8; k++) c = (c & 1) != 0 ? (c >> 1) ^ 0xEDB88320u : c >> 1; }
        return ~c;
    }
}
'@

# a POST with the answer's status and body, also for 4xx (Windows PowerShell's Invoke-WebRequest loses those)
function Http-Post([string]$url, [byte[]]$body, [hashtable]$headers, [int]$timeoutSec) {
    $rq = [System.Net.HttpWebRequest]::Create($url)
    $rq.Method = 'POST'
    $rq.ContentType = 'application/octet-stream'
    $rq.Timeout = $timeoutSec * 1000
    $rq.ReadWriteTimeout = $timeoutSec * 1000
    foreach ($k in $headers.Keys) { $rq.Headers.Add($k, $headers[$k]) }
    if (-not $body) { $body = [byte[]]@() }
    $rq.ContentLength = $body.Length
    $s = $rq.GetRequestStream(); $s.Write($body, 0, $body.Length); $s.Close()
    try { $resp = $rq.GetResponse() } catch [System.Net.WebException] {
        $resp = $_.Exception.Response
        if (-not $resp) { throw }
    }
    $sr = New-Object System.IO.StreamReader($resp.GetResponseStream())
    $text = $sr.ReadToEnd(); $resp.Close()
    return [pscustomobject]@{ Code = [int]$resp.StatusCode; Body = $text }
}

# the meter answers on its web page: OpenDM858 runs
function Web-Up {
    try { $r = Invoke-WebRequest -Uri "http://${Ip}:$WebPort/state.json" -UseBasicParsing -TimeoutSec 4; return ($r.Content -match '"function"') }
    catch { return $false }
}

function Do-Update {
    $img = if ($Image) { $Image } else { Join-Path $Repo 'firmware\opendm858-update.img' }
    if (-not (Test-Path -LiteralPath $img)) { Fail "no $img - build the firmware first (tools/dm858/build-firmware.sh)" }
    $r = AdbRaw @('connect', $Serial)
    if ($r -match 'connected') {
        Say 'the meter runs the stock system: installing over adb'
        Do-Install
        return
    }
    if (-not (Web-Up)) { Fail "the meter answers neither adb ($Serial) nor its web page (http://$Ip/)" }
    $bytes = [System.IO.File]::ReadAllBytes($img)
    if ([System.Text.Encoding]::ASCII.GetString($bytes, 0, 8) -ne 'ANDROID!') { Fail "$img is not an Android boot image" }
    $crc = '{0:x8}' -f [Dm858Crc]::Crc32($bytes)
    Say "the meter runs OpenDM858: updating over its web page"
    Say "will write $(Split-Path $img -Leaf) ($([math]::Round($bytes.Length / 1MB, 1)) MiB, crc32 $crc) into the recovery slot p10"
    Confirm 'Update OpenDM858 on the meter now?'
    try {
        $r = Http-Post "http://${Ip}:$WebPort/update" $bytes @{ 'X-OpenDM858-Confirm' = 'install' } 180
    } catch { Fail "the upload failed: $($_.Exception.Message)" }
    if ($r.Code -eq 404) {
        Fail ("this OpenDM858 is older than the network update. Once: Menu > System > Boot Default = Stock, Reboot,`n" +
              "      then dm858.ps1 install -Boot (or the image on a USB stick: Menu > System > Install Update)")
    }
    try { $j = $r.Body | ConvertFrom-Json } catch { Fail "the meter answered $($r.Code): $($r.Body)" }
    if ($j.bytes -ne $bytes.Length -or $j.crc32 -ne $crc) { Fail "the meter received $($j.bytes) bytes, crc32 $($j.crc32) - sent $($bytes.Length), $crc. Install again before rebooting." }
    if (-not $j.ok) { Fail "the meter did not install it: $($j.message)" }
    Say "the meter received exactly the image (crc32 $crc) and verified p10: $($j.message)"
    if ($Boot) {
        try { Http-Post "http://${Ip}:$WebPort/reboot" $null @{ 'X-OpenDM858-Confirm' = 'reboot' } 10 | Out-Null } catch { }
        Say 'the meter reboots into the new version'
    } else {
        Say 'reboot the meter to start it (dm858.ps1 update -Boot, or Menu > System > Reboot)'
    }
}

function Do-BootOpen([switch]$Connected) {
    if (-not $Connected) { Connect-Stock | Out-Null }
    if ((Sh 'dd if=/dev/block/mmcblk0p10 bs=8 count=1 2>/dev/null') -ne 'ANDROID!') { Fail 'the recovery slot holds no boot image - install first' }
    Say 'rebooting into OpenDM858 (adb reboot recovery)'
    AdbRaw @('-s', $Serial, 'reboot', 'recovery') | Out-Null
    AdbRaw @('disconnect', $Serial) | Out-Null
    Say "the meter restarts into OpenDM858; it shows its screen after a few seconds"
}

function Do-BootStock {
    # OpenDM858 has no adb: ssh (root, no password: press Enter at the prompt)
    $ssh = (Get-Command ssh -ErrorAction SilentlyContinue).Source
    if (-not $ssh) { Fail 'no ssh client (Windows: Settings > Apps > Optional features > OpenSSH Client)' }
    $remote = @'
set -e
D=/dev/mmcblk0
[ -b ${D}p9 ] || { echo "not OpenDM858 (no /dev/mmcblk0p9)"; exit 1; }
if dd if=$D bs=1024 skip=8 count=64 2>/dev/null | grep -q "U-Boot SPL"; then
  echo "the OpenDM858 fast loader is installed - use Menu > System > Boot Default in OpenDM858 (it restores the stock loader from its backup)"
  exit 1
fi
dd if=/dev/zero of=${D}p9 bs=512 count=1 conv=notrunc 2>/dev/null
dd if=/dev/zero of=${D}p9 bs=512 seek=32 count=1 conv=notrunc 2>/dev/null
if [ "$(dd if=${D}p6 bs=8 count=1 2>/dev/null)" = "OPEN858!" ]; then printf 'ANDROID!' | dd of=${D}p6 bs=512 conv=notrunc 2>/dev/null; fi
sync
echo "boot command cleared: the next boot is the Rigol software"
reboot
'@
    Say "connecting to OpenDM858 at $Ip over ssh (user root, no password: press Enter if asked)"
    $remote = $remote -replace "`r", ''
    $ErrorActionPreference = 'Continue'
    $remote | & $ssh -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile="$env:USERPROFILE\.ssh\known_hosts_dm858" "root@$Ip" 'sh -s'
    if ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne 255) { Fail 'switching back did not complete (see above)' }
}

function Do-Restore {
    $m = Connect-Stock
    $dir = if ($From) { $From } else { Find-Backup $m.Serial }
    if (-not $dir) { Fail "no backup of meter $($m.Serial) in $BackupDir (use -From DIR)" }
    $j = Get-Content -Raw -LiteralPath (Join-Path $dir 'manifest.json') | ConvertFrom-Json
    if ($j.meter_serial -ne $m.Serial) { Fail "the backup belongs to meter $($j.meter_serial), this is $($m.Serial)" }
    $map = @{ recovery = 'p10-recovery'; misc = 'p9-misc'; boot = 'p6-boot'; env = 'p5-env'; loader = 'loader-0-36MiB' }
    $todo = @()
    foreach ($p in $Partitions) {
        foreach ($q in ($p -split ',')) {
            $q = $q.Trim().ToLower()
            if (-not $map.ContainsKey($q)) { Fail "restore knows recovery, misc, boot, env, loader - not '$q' (see RESTORE.txt for the rest)" }
            $e = $j.partitions | Where-Object { $_.name -eq $map[$q] }
            if (-not $e) { Fail "the backup has no $($map[$q])" }
            $todo += $e
        }
    }
    Say "from $dir"
    foreach ($e in $todo) { Say ("  {0} -> {1}{2}" -f $e.name, $e.device, $(if ($e.name -eq 'loader-0-36MiB') { ' (first 4 MiB: the stock loader)' } else { '' })) }
    Confirm 'Write these back to the meter?'
    Sh "mkdir -p $Tmp" | Out-Null
    foreach ($e in $todo) {
        $file = Join-Path $dir "$($e.name).img"
        if ((Md5-File $file) -ne $e.md5) { Fail "$file does not match its checksum in the manifest - not written" }
        Adb @('push', $file, "$Tmp/part.img") | Out-Null
        if ((Md5-Device "cat $Tmp/part.img") -ne $e.md5) { Fail "the copy of $($e.name) on the meter differs - not written" }
        if ($e.name -eq 'loader-0-36MiB') {
            Sh "dd if=$Tmp/part.img of=$($e.device) bs=1048576 count=4 conv=notrunc 2>/dev/null; sync" | Out-Null
            $ok = (Md5-Device "dd if=$($e.device) bs=1048576 count=4 2>/dev/null") -eq (Md5-Device "dd if=$Tmp/part.img bs=1048576 count=4 2>/dev/null")
        } else {
            Sh "dd if=$Tmp/part.img of=$($e.device) bs=1048576 2>/dev/null; sync" | Out-Null
            $ok = (Md5-Device "dd if=$($e.device) bs=1048576 2>/dev/null") -eq $e.md5
        }
        Sh "rm -f $Tmp/part.img" | Out-Null
        if (-not $ok) { Fail "$($e.name): the read-back does not match - do not power off, run the restore again" }
        Say "$($e.name): restored and verified"
    }
    Sh "rm -rf $Tmp" | Out-Null
    Say 'restore complete'
}

function Do-Status {
    $r = AdbRaw @('connect', $Serial)
    if ($r -match 'connected') {
        $m = Connect-Stock
        $magic = Sh 'dd if=/dev/block/mmcblk0p10 bs=8 count=1 2>/dev/null'
        $misc = Sh 'dd if=/dev/block/mmcblk0p9 bs=32 count=1 2>/dev/null | tr -cd "[:print:]"'
        Say "running: the Rigol (stock) system"
        Say "misc boot command: $(if ($misc) { $misc } else { '(none) - power-on boots the stock' })"
        $img = Join-Path $Repo 'firmware\opendm858-update.img'
        if ($magic -ne 'ANDROID!') {
            Say 'recovery slot p10: no boot image'
        } elseif (Test-Path -LiteralPath $img) {
            $len = (Get-Item -LiteralPath $img).Length
            $dev = Md5-Device "dd if=/dev/block/mmcblk0p10 bs=2048 count=$($len / 2048) 2>/dev/null"
            if ($dev -eq (Md5-File $img)) { Say 'recovery slot p10: OpenDM858 - the build in firmware\ (identical)' }
            else { Say 'recovery slot p10: a boot image, but not the build in firmware\ (the stock recovery, or another OpenDM858 version)' }
        } else {
            Say 'recovery slot p10: a boot image'
        }
        $bk = Find-Backup $m.Serial
        Say "backup of this meter: $(if ($bk) { $bk } else { 'none yet - run dm858.ps1 backup' })"
        return
    }
    if (Web-Up) {
        $s = (Invoke-WebRequest -Uri "http://${Ip}:$WebPort/state.json" -UseBasicParsing -TimeoutSec 4).Content | ConvertFrom-Json
        Say "running: OpenDM858 $($s.version) - $($s.function) $($s.num) $($s.unit)$(if ($s.sim) { ' (simulated front end)' })"
        Say "web page: http://${Ip}$(if ($WebPort -ne 80) { ":$WebPort" })/"
        return
    }
    $t = New-Object System.Net.Sockets.TcpClient
    try {
        $iar = $t.BeginConnect($Ip, 22, $null, $null)
        if ($iar.AsyncWaitHandle.WaitOne(2000) -and $t.Connected) {
            Say "no adb, but ssh answers at ${Ip}: OpenDM858 is running (a version without the web page or with another port)"
            return
        }
    } catch { } finally { $t.Close() }
    Say "the meter does not answer at $Ip (adb $Port, ssh 22): off, another address, or OpenDM858 with its network set differently"
}

switch ($Command) {
    'status' { Do-Status }
    'backup' { Do-Backup }
    'install' { Do-Install }
    'update' { Do-Update }
    'restore' { Do-Restore }
    'boot-opendm858' { Do-BootOpen }
    'boot-stock' { Do-BootStock }
}
