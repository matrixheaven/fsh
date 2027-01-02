#requires -Version 7.0
param([string]$MakeNSIS = "makensis.exe", [string]$PreviousSetup)
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true
$repo = (Resolve-Path "$PSScriptRoot\..\..").Path
$id = [Guid]::NewGuid().ToString('N')
$key = "HKCU:\Software\fsh-test-$id"
$stage = "$repo\target\setup-$id"
$dir = "$stage\安装 test"
function Assert-Result($value, $message) { if (!$value) { throw $message } }
function Invoke-Setup([string]$flags = "", [int]$expected = 0) {
    $p = Start-Process "$stage\setup.exe" -ArgumentList "/S $flags /D=$dir" -WindowStyle Hidden -Wait -PassThru
    Assert-Result ($p.ExitCode -eq $expected) "setup $flags returned $($p.ExitCode)"
}
function Invoke-Maintenance([string]$options) {
    # NSIS relaunches uninstall.exe from TEMP. Check the resulting files as
    # well as the bootstrap process, whose status alone is not authoritative.
    $p = Start-Process -FilePath "$dir\uninstall.exe" -ArgumentList "/S $options" -WindowStyle Hidden -Wait -PassThru
    Assert-Result (Test-Path "$dir\.fsh-install") "maintenance removed the installation $options"
}
function Invoke-Uninstall {
    $p = Start-Process "$dir\uninstall.exe" -ArgumentList "/S" -WindowStyle Hidden -Wait -PassThru
    Assert-Result ($p.ExitCode -eq 0) "uninstaller failed"
    for ($n=0; $n -lt 50 -and (Test-Path "$dir\uninstall.exe"); $n++) { Start-Sleep -Milliseconds 100 }
    Assert-Result (!(Test-Path "$dir\uninstall.exe") -and !(Test-Path "$key\Apps")) 'uninstaller left behind'
}
# Sum actual file lengths once per hard-linked payload, including metadata.
function Measure-Selection([string]$label) {
    $sum = (Get-ChildItem -LiteralPath $dir -File | Measure-Object -Property Length -Sum).Sum
    $seen = @{}
    if (Test-Path "$dir\bin") {
        foreach ($f in Get-ChildItem "$dir\bin" -File) {
            $id = $f.LinkType
            $key = if ($id -eq 'HardLink') { (Get-FileHash $f.FullName).Hash } else { $f.Name }
            if (!$seen.ContainsKey($key)) { $seen[$key] = $true; $sum += $f.Length }
        }
    }
    Write-Output "Installed $label bytes $sum"
}
function Read-TestPath {
    (Get-Item "$key\Environment").GetValue("Path", $null, 'DoNotExpandEnvironmentNames')
}
& "$repo\packaging\build-setup.ps1" -MakeNSIS $MakeNSIS -SandboxId $id -SkipBuild
New-Item "$key\Environment" -Force | Out-Null
$initial = '%USERPROFILE%\my tools;C:\other'
New-ItemProperty "$key\Environment" -Name Path -Value $initial -PropertyType ExpandString | Out-Null
$oldPath = $env:PATH
try {
    # Exercise the actual helper with a valid 950-character list and a
    # 951-character list. The UI passes a file, independent of this legacy limit.
    $boundary = "$stage\boundary"
    New-Item -ItemType Directory $boundary | Out-Null
    Copy-Item "$stage\Install.exe" $boundary
    $fixture = @(0..94 | ForEach-Object { 't{0:d8}' -f $_ })
    foreach ($length in 950,951) {
        $fixture[-1] += 'x'
        $value = $fixture -join ','
        Assert-Result ($value.Length -eq $length) 'invalid boundary fixture'
        $fixture | ForEach-Object { "$_|fsh-tools|unused" } | Set-Content "$boundary\payloads.txt" -Encoding ascii
        $probe = Start-Process "$boundary\Install.exe" -ArgumentList ('install "' + $boundary + '\root" =' + $value + ' portable') -WindowStyle Hidden -Wait -PassThru -RedirectStandardOutput "$boundary\result"
        $message = Get-Content "$boundary\result" -Raw
        # At exactly 950 the validated list reaches staging (no fsh.exe in this fixture).
        Assert-Result ($probe.ExitCode -eq 1 -and (($length -eq 950 -and $message.Contains('fsh.exe')) -or
            ($length -eq 951 -and $message.Contains('Invalid selection')))) "selection boundary $length $message"
    }
    Invoke-Setup
    Measure-Selection 'default'
    Assert-Result (!(Test-Path "$dir/rsync-source.tar.xz")) 'default installed rsync source'
    Write-Output "Setup SHA256 $((Get-FileHash "$stage\setup.exe").Hash)"
    foreach ($file in 'NOTICE','THIRD_PARTY_LICENSE_TEXTS.txt') {
        Assert-Result ((Get-FileHash "$dir\$file").Hash -eq (Get-FileHash "$repo\$file").Hash) "incorrect installed $file"
    }
    $credits = Get-Content "$dir\THIRD_PARTY_LICENSE_TEXTS.txt" -Raw
    Assert-Result ($credits.Contains('https://github.com/microsoft/windows-rs') -and
        $credits.Contains('https://github.com/rust-lang/flate2-rs')) 'missing upstream credits'
    Assert-Result ((Read-TestPath) -ceq "$initial;$dir;$dir\bin") 'unexpected PATH'
    Assert-Result ((Get-ItemPropertyValue "$key\Apps" UninstallString) -eq ('"'+$dir+'\uninstall.exe"')) 'uninstall entry'
    $env:PATH = "$dir\bin"
    $exe = "$dir\fsh.exe"
    $info = (Get-Command $exe).FileVersionInfo
    Assert-Result ($info.ProductName -eq 'fsh' -and $info.OriginalFilename -eq 'fsh.exe') 'missing file resources'
    Assert-Result ((Get-ItemPropertyValue "$key\Apps" DisplayVersion) -ceq $info.ProductVersion) 'installed version'
    Assert-Result ((Get-Command $exe).Version.ToString() -eq $info.FileVersionRaw.ToString()) 'Get-Command version'
    $names = Get-Content "$stage\tools.txt"
    Assert-Result ((& "$repo\packaging\Get-Selection.ps1" $dir) -ceq (($names | Sort-Object) -join ',')) 'export full'
    foreach ($name in $names) {
        $result = @(& "$dir\bin\$name.exe" --help)
        Assert-Result ($result[0] -like "Usage: $name*") "$name --help"
    }
    Push-Location $dir
    try {
        $result = & $exe -c @'
awk 'BEGIN{system("echo awk")}'
echo 'echo sed' | sed e
env awk 'BEGIN{print "env"}'
find fsh.exe -exec echo find \;
echo xargs | xargs echo
timeout 3 awk 'BEGIN{print "timeout"}'
'@
    } finally { Pop-Location }
    Assert-Result (($result -join ',') -eq "awk,sed,env,find,xargs,timeout") "nested commands $result"
    $env:PATH = $oldPath
    Invoke-Setup '/TOOLS=awk,sed'
    Assert-Result ((Get-ChildItem "$dir\bin" -File).Count -eq 3) 'partial selection'
    Assert-Result ((Read-TestPath) -ceq "$initial;$dir;$dir\bin") 'duplicate PATH'
    $choice = & "$repo\packaging\Get-Selection.ps1" $dir
    Assert-Result ($choice -ceq 'awk,sed') 'export partial selection'
    $settings = Get-ItemProperty "$key\Apps"
    Assert-Result ($settings.ModifyPath -like '*/MODIFY' -and $settings.NoModify -eq 0 -and
        $settings.SetupPath -eq "$stage\setup.exe") 'missing maintenance registration'
    $expected = (Get-FileHash "$dir\fsh.exe").Hash
    Remove-Item -LiteralPath "$dir\fsh.exe","$dir\bin\awk.exe","$dir\commands.txt"
    Invoke-Maintenance '/REPAIR'
    Assert-Result ((Get-FileHash "$dir\fsh.exe").Hash -eq $expected -and
        (Test-Path "$dir\bin\awk.exe") -and (Get-Content "$dir\commands.txt").Count -eq 2 -and
        (Get-Item "$dir\bin\awk.exe").LinkType -eq 'HardLink') 'repair incomplete'
    Invoke-Maintenance '/REPAIR /ADD=tar,awk'
    Assert-Result ((& "$repo\packaging\Get-Selection.ps1" $dir) -ceq 'awk,sed,tar') 'add lost prior commands'
    Invoke-Maintenance '/REPAIR /ADD=unknowncommand'
    Assert-Result ((& "$repo\packaging\Get-Selection.ps1" $dir) -ceq 'awk,sed,tar') 'invalid addition changed selection'
    Set-Content -LiteralPath "$dir\NOTICE" 'keep this edit'
    Invoke-Maintenance '/REPAIR'
    Assert-Result ((Get-Content "$dir\NOTICE") -eq 'keep this edit') 'repair replaced user edits'
    Remove-Item -LiteralPath "$dir\NOTICE"
    Set-ItemProperty "$key\Apps" SetupHash 'mismatch'
    Invoke-Maintenance '/REPAIR'
    Assert-Result (!(Test-Path "$dir\NOTICE")) 'reused unverified setup'
    Invoke-Maintenance ('/REPAIR /SETUP="' + $stage + '\setup.exe"')
    Assert-Result ((Test-Path "$dir\NOTICE") -and (Read-TestPath) -ceq "$initial;$dir;$dir\bin") 'repair from alternate setup'
    Write-Output 'Repair, additive selection, file protection and source validation passed'
    Invoke-Setup '/TOOLS=awk,sed'
    $before = Get-FileHash "$dir\fsh.exe"
    $stream = [System.IO.File]::OpenRead("$dir\bin\sed.exe")
    try { Invoke-Setup '/TOOLS=none' 1 } finally { $stream.Dispose() }
    Assert-Result ((Get-FileHash "$dir\fsh.exe").Hash -eq $before.Hash -and
        (& "$repo\packaging\Get-Selection.ps1" $dir) -eq $choice) 'rollback after locked file'
    Invoke-Setup
    Assert-Result ((& "$repo\packaging\Get-Selection.ps1" $dir) -eq $choice) 'lost upgrade selection'
    foreach ($failure in 'full','interrupt') {
        $env:FSH_SETUP_TEST = $failure
        try { Invoke-Setup '/TOOLS=all' 1 } finally { Remove-Item Env:\FSH_SETUP_TEST }
        Assert-Result ((& "$repo\packaging\Get-Selection.ps1" $dir) -eq $choice -and
            (Test-Path "$dir\bin\sed.exe") -and !(Test-Path "$dir\bin\truncate.exe") -and
            (Read-TestPath) -ceq "$initial;$dir;$dir\bin") "failed rollback $failure"
    }
    Invoke-Setup '/TOOLS=all'
    $delivered = @(Get-Content "$stage\payloads.txt" | ForEach-Object { $_.Split('|')[0] })
    Assert-Result ((& "$repo\packaging\Get-Selection.ps1" $dir) -ceq (($delivered | Sort-Object) -join ',')) 'export all'
    Measure-Selection 'all'
    foreach ($tool in $delivered) {
        $help = & "$dir\bin\$tool.exe" --help
        if ($tool -in 'rg','fd','bat','rsync') {
            Assert-Result ($help.Count -gt 10) "upstream help $tool"
            Assert-Result (Select-String -SimpleMatch "$tool | " -Path "$dir\SOURCES.txt" -Quiet) "upstream $tool"
        } elseif ($tool -eq 'less') {
            Assert-Result ((($help -join " ") -replace ".`b","") -match "SUMMARY OF LESS COMMANDS") 'less upstream help'
            Assert-Result (Select-String -SimpleMatch 'Mark Nudelman' -Path "$dir\SOURCES.txt" -Quiet) 'less license'
        } else {
            Assert-Result ($help[0] -like "Usage: $tool*") "missing help $tool"
        }
        Assert-Result (Select-String -SimpleMatch "$tool | " -Path "$dir\SOURCES.txt" -Quiet) "missing source $tool"
    }
    Assert-Result ($credits.Contains('Copyright © WHATWG') -and
        (Select-String -SimpleMatch 'MIT AND BSD-3-Clause' -Path "$dir\SOURCES.txt" -Quiet)) 'encoding_rs terms'
    $probe = Join-Path $stage '原文.bin'
    [IO.File]::WriteAllBytes($probe, [byte[]](0..255))
    foreach ($pair in 'xz:xz','lzma:lzma','bzip2:bz2','gzip:gz','zstd:zst') {
        $codec, $suffix = $pair.Split(':')
        & "$dir\bin\$codec.exe" -kc $probe > "$probe.$suffix"
    }
    Assert-Result (Select-String -SimpleMatch 'PCRE2 10.45' "$dir\SOURCES.txt" -Quiet) 'PCRE2 notice'
    $archive = "$dir/rsync-source.tar.xz"
    $hash = (Get-FileHash "$repo/tools/target/rsync-source.tar.xz").Hash.ToLowerInvariant()
    $version = (Get-Item "$dir/fsh.exe").VersionInfo.ProductVersion
    $url = "https://github.com/matrixheaven/fsh/releases/download/rsync-source-$version-$($hash.Substring(0,16))/rsync-source.tar.xz"
    $rsyncCredits = Get-Content "$dir/SOURCES.txt" -Raw
    Assert-Result ($rsyncCredits.Contains($url) -and $rsyncCredits.Contains("rsync-source.tar.xz SHA-256 $hash") -and
        $rsyncCredits.Contains("GNU GENERAL PUBLIC LICENSE")) 'missing rsync source or license'
    Assert-Result (!(Test-Path $archive) -and (Get-Item "$stage/setup.exe").Length -lt 40MB) 'embedded source'
    Invoke-Setup '/TOOLS=rsync'
    Assert-Result (!(Test-Path $archive) -and (Get-ChildItem "$dir/bin" -File).Count -eq 1) 'rsync only'
    # Simulate a managed legacy source, then a locally modified copy.
    Set-Content $archive 'legacy'
    $digest = (Get-FileHash $archive).Hash -replace '(..)(?=.)','$1-'
    $entry = "rsync-source.tar.xz|$digest"
    Add-Content "$dir/.fsh-install" $entry
    Invoke-Setup
    Assert-Result (!(Test-Path $archive)) 'legacy source retained'
    Add-Content "$dir/.fsh-install" $entry
    Set-Content $archive 'edited'
    Invoke-Setup
    Assert-Result ((Get-Content $archive) -eq 'edited') 'edited source lost'
    Remove-Item -LiteralPath $archive,"$dir/bin/rsync.exe"
    Invoke-Maintenance '/REPAIR'
    Assert-Result (!(Test-Path $archive) -and (Test-Path "$dir/bin/rsync.exe")) 'rsync repair'
    python -B -X utf8 "$repo/tests/windows/sync28.py" "$dir/bin/rsync.exe"
    Invoke-Setup '/TOOLS=rg,fd,bat,patch'
    Assert-Result (!(Test-Path "$dir/rsync-source.tar.xz") -and !(Test-Path "$dir/bin/rsync.exe")) 'rsync not removed'
    Assert-Result ((& "$repo\packaging\Get-Selection.ps1" $dir) -ceq 'bat,fd,patch,rg') 'standalone selection'
    foreach ($name in 'rg','fd','bat','patch') {
        Assert-Result ((Get-FileHash "$dir\bin\$name.exe").Hash -eq (Get-FileHash "$stage\$name.exe").Hash) "payload mismatch $name"
    }
    Measure-Selection 'standalone'
    Invoke-Setup '/TOOLS=tar'
    Assert-Result (!(Test-Path "$dir\bin\rg.exe")) 'upstream left behind'
    Measure-Selection 'tar'
    Assert-Result ((& "$repo\packaging\Get-Selection.ps1" $dir) -ceq 'tar' -and !(Test-Path "$dir\bin\zstd.exe")) 'tar only'
    try {
        $env:PATH = ''
        & "$dir\bin\tar.exe" -cf "$probe.tar.zst" -C $stage '原文.bin'
        & "$dir\bin\tar.exe" -xf "$probe.tar.zst" -C "$stage\extract"
        Assert-Result ((Get-FileHash "$stage\extract\原文.bin").Hash -eq (Get-FileHash $probe).Hash) 'tar.zst without zstd CLI'
    } finally { $env:PATH = $oldPath }
    Invoke-Setup '/TOOLS=column,file,iconv,xxd'
    Assert-Result ((Get-ChildItem "$dir\bin" -File).Count -eq 4 -and
        (& "$repo\packaging\Get-Selection.ps1" $dir) -ceq 'column,file,iconv,xxd') 'text selection'
    Invoke-Setup '/TOOLS=iconv'
    Assert-Result ((Get-ChildItem "$dir\bin" -File).Count -eq 1 -and (Test-Path "$dir\bin\iconv.exe")) 'iconv only'
    Assert-Result ($credits.Contains('Apache License') -and $credits.Contains('Julian R Seward')) 'codec terms'
    Compress-Archive -LiteralPath $probe -DestinationPath "$probe.zip"
    Invoke-Setup '/TOOLS=unzip'
    Assert-Result ((& "$repo\packaging\Get-Selection.ps1" $dir) -ceq 'unzip' -and !(Test-Path "$dir\bin\zip.exe")) 'unzip only'
    & "$dir\bin\unzip.exe" "$probe.zip" -d "$probe.extracted"
    Assert-Result ($LASTEXITCODE -eq 0 -and (Get-FileHash "$probe.extracted\$(Split-Path $probe -Leaf)").Hash -eq (Get-FileHash $probe).Hash) 'unzip content'
    foreach ($alias in 'unxz','xzcat','unlzma','lzcat','bunzip2','bzcat','zcat','unzstd','zstdcat') {
        Invoke-Setup "/TOOLS=$alias"
        Assert-Result ((& "$repo\packaging\Get-Selection.ps1" $dir) -ceq $alias) "alias-only $alias"
        Assert-Result ((& "$dir\bin\$alias.exe" --help)[0] -like "Usage: $alias*") "launch $alias"
        $suffix = switch ($alias) {
            'unxz' {'xz'}
            'xzcat' {'xz'}
            'unlzma' {'lzma'}
            'lzcat' {'lzma'}
            'bunzip2' {'bz2'}
            'bzcat' {'bz2'}
            'zcat' {'gz'}
            'unzstd' {'zst'}
            'zstdcat' {'zst'}
        }
        if ($suffix -eq "zst") { Measure-Selection $alias }
        $flags = @(if ($alias.StartsWith('un') -or $alias -eq 'bunzip2') { '-c' })
        & "$dir\bin\$alias.exe" @flags "$probe.$suffix" > "$probe.out"
        Assert-Result ((Get-FileHash "$probe.out").Hash -eq (Get-FileHash $probe).Hash) "decode $alias"
    }
    Invoke-Setup '/TOOLS=less,free,ps'
    Assert-Result ((Get-ChildItem "$dir\bin" -File).Count -eq 4 -and
        !(Test-Path "$dir\bin\df.exe") -and (Test-Path "$dir\bin\less.exe") -and
        (Get-Item "$dir\bin\ps.exe").LinkType -eq 'HardLink') 'system subset'
    Invoke-Setup '/TOOLS=gawk'
    Assert-Result ((Get-ChildItem "$dir\bin" -File).Count -eq 2 -and !(Test-Path "$dir\bin\awk.exe")) 'alias only'
    Invoke-Setup '/TOOLS=sha1sum,base32,truncate'
    Assert-Result ((Get-ChildItem "$dir\bin" -File).Count -eq 4 -and
        (Get-Item "$dir\bin\base32.exe").LinkType -eq 'HardLink') 'shared vs standalone'
    Invoke-Setup '/TOOLS=base32'
    Assert-Result ((Get-ChildItem "$dir\bin" -File).Count -eq 2) 'shared dependency lost'
    Invoke-Setup '/TOOLS=truncate'
    Assert-Result ((Get-ChildItem "$dir\bin" -File).Count -eq 1) 'last link retained'
    Invoke-Setup '/TOOLS=unknown' 1
    Invoke-Setup ('/TOOLS=' + ('x'*950)) 1
    Invoke-Setup ('/TOOLS=' + ('x'*951)) 1
    Invoke-Setup '/TOOLS=awk,awk' 1
    Invoke-Setup '/TOOLS=none'
    Assert-Result ((& "$repo\packaging\Get-Selection.ps1" $dir) -eq 'none') 'export core only'
    Measure-Selection 'shell'
    Invoke-Setup "/TOOLS=$choice"
    Assert-Result ((Get-ChildItem "$dir\bin" -File).Count -eq 3) 'import selection'
    Set-Content "$dir\bin\jq.exe" 'foreign'
    Invoke-Setup '/TOOLS=jq' 1
    Assert-Result ((Get-Content "$dir\bin\jq.exe") -eq 'foreign') 'overwrote foreign file'
    Invoke-Setup '/TOOLS=none'
    Assert-Result ((Read-TestPath) -ceq "$initial;$dir") 'stale tool directory'
    Assert-Result (!(Test-Path "$dir\bin\awk.exe")) 'deselected command'
    Set-Content "$dir\NOTICE" 'edited'
    Invoke-Uninstall
    Assert-Result ((Read-TestPath) -ceq $initial) 'PATH was not restored'
    Assert-Result ((Get-Content "$dir\bin\jq.exe") -eq 'foreign' -and (Get-Content "$dir\NOTICE") -eq 'edited') 'lost user files'
    $dir = "$stage\clean"
    Invoke-Setup '/TOOLS=none'
    Assert-Result (!(Test-Path "$dir\bin")) 'shell-only payload'
    Invoke-Uninstall
    Assert-Result (!(Test-Path $dir)) 'installation leftovers'
    Set-ItemProperty "$key\Environment" Path "$initial;$dir"
    Invoke-Setup '/TOOLS=awk'
    Invoke-Uninstall
    Assert-Result ((Read-TestPath) -ceq "$initial;$dir") 'removed preexisting PATH entry'
    Remove-ItemProperty "$key\Environment" Path
    New-Item -ItemType Directory "$dir\bin" -Force | Out-Null
    Invoke-Setup '/TOOLS=awk'
    Invoke-Uninstall
    Assert-Result ((Test-Path "$dir\bin") -and $null -eq (Read-TestPath)) 'preexisting bin or missing PATH'
    if ($PreviousSetup) {
        $dir = "$stage\legacy"
        $p = Start-Process -FilePath $PreviousSetup -ArgumentList "/S /PORTABLE /TOOLS=gawk,sed /D=$dir" -WindowStyle Hidden -Wait -PassThru
        Assert-Result ($p.ExitCode -eq 0) "previous setup failed"
        Invoke-Setup '/PORTABLE'
        Assert-Result ((& "$repo\packaging\Get-Selection.ps1" $dir) -eq 'gawk,sed') 'previous version selection lost'
        Remove-Item -LiteralPath "$dir\bin\sed.exe"
        Invoke-Maintenance ('/REPAIR /ADD=tar /SETUP="' + $stage + '\setup.exe"')
        Assert-Result ((Test-Path "$dir\bin\sed.exe") -and (Test-Path "$dir\bin\tar.exe") -and
            !(Test-Path "$key\Apps")) 'portable maintenance'
        Invoke-Setup '/PORTABLE /TOOLS=all'
        Invoke-Uninstall
        Assert-Result (!(Test-Path $dir)) 'portable leftovers'
        $p = Start-Process -FilePath $PreviousSetup -ArgumentList "/S /PORTABLE /TOOLS=gawk,sed /D=$dir" -WindowStyle Hidden -Wait -PassThru
        Assert-Result ($p.ExitCode -eq 0) 'downgrade failed'
        Invoke-Uninstall
        Write-Output "Portable upgrade and clean downgrade passed"
    }
    Write-Output "Passed $($names.Count) defaults, $($delivered.Count) delivered, nested execution, setup, changes and uninstall"
} finally {
    $env:PATH = $oldPath
    foreach ($sub in @('\Environment','\Apps','')) {
        [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKey("Software\fsh-test-$id$sub",$false)
    }
}
