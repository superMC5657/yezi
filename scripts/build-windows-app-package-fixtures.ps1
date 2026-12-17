# Build inert test inputs for native acceptance in a Windows SDK developer shell.
# Does not access a signing key, trust a certificate, install, or launch an app.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$CoffFixture,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$Publisher = 'CN=YeZi048Fixture',
    [ValidateSet('1.0.0.0','2.0.0.0')][string]$Version = '1.0.0.0'
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$makeappx = (Get-Command MakeAppx.exe -CommandType Application).Source
$root = [IO.Path]::GetFullPath($OutputDirectory)
if (Test-Path -LiteralPath $root) { throw 'Choose a new output directory' }
$null = [IO.Directory]::CreateDirectory($root)
$stage = Join-Path $root payloads
$null = [IO.Directory]::CreateDirectory($stage)
$publisherXml = [Security.SecurityElement]::Escape($Publisher)
Add-Type -AssemblyName System.Drawing
foreach ($arch in 'x86','x64','arm64') {
    $input = Join-Path $CoffFixture $arch
    $source = Join-Path $root ('layout-' + $arch)
    $assets = Join-Path $source Assets
    $null = [IO.Directory]::CreateDirectory($assets)
    Copy-Item -LiteralPath (Join-Path $input 'windows.exe') -Destination (Join-Path $source 'Fixture.exe')
    foreach ($dll in 'middle.dll','leaf.dll') {
        Copy-Item -LiteralPath (Join-Path $input $dll) -Destination (Join-Path $source $dll)
    }
    foreach ($size in 44,50,150) {
        $bitmap = [Drawing.Bitmap]::new($size,$size)
        try {
            $graphics = [Drawing.Graphics]::FromImage($bitmap)
            try { $graphics.Clear([Drawing.Color]::DarkGreen) } finally { $graphics.Dispose() }
            $bitmap.Save((Join-Path $assets ("logo$size.png")), [Drawing.Imaging.ImageFormat]::Png)
        } finally { $bitmap.Dispose() }
    }
    $manifest = @"
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10" xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities" IgnorableNamespaces="uap rescap">
 <Identity Name="YeZi048.LocalFixture" Publisher="$publisherXml" Version="$Version" ProcessorArchitecture="$arch"/>
 <Properties><DisplayName>YeZi 048 Fixture</DisplayName><PublisherDisplayName>YeZi Fixture</PublisherDisplayName><Logo>Assets\logo50.png</Logo></Properties>
 <Resources><Resource Language="en-US"/></Resources>
 <Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.16299.0" MaxVersionTested="10.0.19041.0"/></Dependencies>
 <Applications><Application Id="Fixture" Executable="Fixture.exe" EntryPoint="Windows.FullTrustApplication"><uap:VisualElements DisplayName="YeZi 048 Fixture" Description="Local test program" BackgroundColor="transparent" Square150x150Logo="Assets\logo150.png" Square44x44Logo="Assets\logo44.png"/></Application></Applications>
 <Capabilities><rescap:Capability Name="runFullTrust"/></Capabilities>
</Package>
"@
    [IO.File]::WriteAllText((Join-Path $source 'AppxManifest.xml'), $manifest, [Text.UTF8Encoding]::new($false))
    & $makeappx pack /d $source /p (Join-Path $stage "Fixture-$arch.msix")
    if ($LASTEXITCODE -ne 0) { throw "MakeAppx pack failed for $arch" }
}
& $makeappx bundle /d $stage /bv $Version /p (Join-Path $root "Fixture-$Version.msixbundle")
if ($LASTEXITCODE -ne 0) { throw 'MakeAppx bundle failed' }
Write-Output "Unsigned files created in $root. An unsigned file is a rejection case. For a positive run, the lab must separately sign its own test package/bundle with its already trusted test identity."
