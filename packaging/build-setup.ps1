param(
    [string]$Tools = "$PSScriptRoot\..\tools",
    [string]$MakeNSIS = "makensis.exe",
    [switch]$SkipBuild,
    [string]$SandboxId,
    [ValidatePattern('^[a-fA-F0-9]{40}$')][string]$SigningThumbprint,
    [string]$SignTool
)
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true
$root = (Resolve-Path "$PSScriptRoot\..").Path
$Tools = (Resolve-Path $Tools).Path
$stage = "$root\target\setup"
$out = "$root\target\release\setup.exe"
$version = (Get-Item "$root\Cargo.toml" | Get-Content | Select-String '^version = "(\d+\.\d+\.\d+(?:[-+][0-9A-Za-z+.-]+)?)"$' | Select-Object -First 1).Matches.Groups[1].Value
if (!$version) { throw "Missing Cargo package version" }
$numeric = ($version -split '[-+]')[0] + '.0'
$defines = @("/DFSH_VERSION=$version","/DFSH_NUMERIC=$numeric")
$compiler = @()
if ($SigningThumbprint) {
    if ($SandboxId) { throw 'Signing a registry test build is not supported' }
    if (!$SignTool) { throw 'Specify the absolute path of the Windows SDK signtool.exe' }
    if ($SignTool -notmatch '^[A-Za-z]:\\[a-zA-Z0-9 ._()\\-]+\\signtool\.exe$') {
        throw 'Expected a local SDK path without command or NSIS metacharacters'
    }
    $sdk = Get-AuthenticodeSignature -LiteralPath $SignTool
    if ($sdk.Status -ne 'Valid' -or $sdk.SignerCertificate.Subject -notmatch '(^|, )O=Microsoft Corporation(,|$)') {
        throw 'Invalid Microsoft SDK signature'
    }
    $cert = Get-Item -LiteralPath "Cert:\CurrentUser\My\$SigningThumbprint"
    if (!$cert.HasPrivateKey -or $cert.NotBefore -gt (Get-Date) -or $cert.NotAfter -lt (Get-Date) -or
            '1.3.6.1.5.5.7.3.3' -notin $cert.EnhancedKeyUsageList.ObjectId) {
        throw 'Expected an in-date code signing certificate with its private key'
    }
    $defines += @("/DFSH_SIGNTOOL=$SignTool", "/DFSH_SIGNCERT=$SigningThumbprint")
} elseif ($SignTool) { throw 'Specify -SigningThumbprint with -SignTool' }
if ($SandboxId) {
    if ($SandboxId -notmatch '^[a-f0-9]{32}$') { throw "Invalid sandbox ID" }
    $stage += "-$SandboxId"
    $out = "$stage\setup.exe"
    $defines += '/DSANDBOX'
    $compiler += '/define:SANDBOX'
}
New-Item -ItemType Directory -Force -Path $stage | Out-Null
if (!$SkipBuild) {
    cargo build --manifest-path "$root\Cargo.toml" --locked --release -j 2
    python -X utf8 "$Tools\build.py"
}
python -X utf8 "$PSScriptRoot\licenses.py" --tools $Tools --check
$vendor = @(Get-Content "$Tools/components.json" -Raw | ConvertFrom-Json | Where-Object upstream | ForEach-Object { "$($_.payload).exe" })
$images = @(Get-Content "$Tools\components.json" -Raw | ConvertFrom-Json | ForEach-Object {
    if ($_.payload -cnotmatch '^[a-z][a-z0-9-]*$') { throw 'Invalid payload name' }
    "$Tools\target\$($_.payload).exe"
})
foreach ($image in @("$root\target\release\flash-sh.exe") + $images) {
    if ((Split-Path $image -Leaf) -cin $vendor) { continue } # Exact upstream digests checked by components.py
    $meta = (Get-Item -LiteralPath $image).VersionInfo
    if ($meta.ProductVersion -cne $version -or $meta.FileVersionRaw.ToString() -ne $numeric) {
        throw "Rebuild $image before packaging. Expected $version / $numeric"
    }
}
Copy-Item "$root\target\release\flash-sh.exe" "$stage\fsh.exe"
Copy-Item -LiteralPath $images -Destination $stage
Copy-Item "$Tools\tools.txt","$PSScriptRoot\setup.nsi" $stage
Copy-Item "$root\LICENSE","$root\NOTICE","$root\THIRD_PARTY_LICENSE_TEXTS.txt" $stage
(Get-Content "$PSScriptRoot\Install.cs" -Raw).Replace('APPID',"$SandboxId") |
    Set-Content "$stage\Install.cs" -Encoding utf8BOM
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe /optimize /r:System.Windows.Forms.dll /r:System.Drawing.dll @compiler "/out:$stage\Install.exe" "$stage\Install.cs" "$PSScriptRoot\Maintenance.cs"
if ($SigningThumbprint) {
    # Sign private staging copies only, before NSIS embeds them. Keep both
    # Cargo outputs and any existing installer intact if a signing step fails.
    foreach ($file in @('fsh.exe','Install.exe') + ($images | ForEach-Object { Split-Path $_ -Leaf })) {
        if ($file -cin $vendor) { continue }
        & $SignTool sign /fd SHA256 /sha1 $SigningThumbprint "$stage\$file"
    }
}
python -X utf8 "$PSScriptRoot\components.py" $Tools $stage $version
if ($SigningThumbprint) {
    $candidate = "$stage\setup.exe"
    & $MakeNSIS /V2 /INPUTCHARSET UTF8 @defines "/DOUT=$candidate" "$stage\setup.nsi"
    & $SignTool sign /fd SHA256 /sha1 $SigningThumbprint $candidate
    Copy-Item -LiteralPath $candidate -Destination $out
} else {
    & $MakeNSIS /V2 /INPUTCHARSET UTF8 @defines "/DOUT=$out" "$stage\setup.nsi"
}
if (!$SandboxId) { Copy-Item "$stage\fsh.exe" "$root\target\release\fsh.exe" }
Get-Item $out | Select-Object FullName, Length
