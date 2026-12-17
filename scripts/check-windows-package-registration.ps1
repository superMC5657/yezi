# Read-only acceptance: compare a local release's declared identity to
# registrations visible to THIS user. Does not stage, install, activate or erase.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Archive)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
function Read-PackageXml($Zip, [string]$Name) {
    $members = @($Zip.Entries | Where-Object { $_.FullName -ieq $Name })
    if ($members.Count -ne 1 -or $members[0].Length -gt 2MB) { throw "Missing, duplicate or oversized $Name" }
    $settings = [Xml.XmlReaderSettings]::new()
    $settings.DtdProcessing = [Xml.DtdProcessing]::Prohibit
    $settings.XmlResolver = $null
    $settings.MaxCharactersInDocument = 2MB
    $stream = $members[0].Open()
    try {
        $reader = [Xml.XmlReader]::Create($stream, $settings)
        try {
            $doc = [Xml.XmlDocument]::new()
            $doc.XmlResolver = $null
            $doc.Load($reader)
            return $doc
        } finally { $reader.Dispose() }
    } finally { $stream.Dispose() }
}
function Assert-Identity($Node) {
    foreach ($k in 'Name','Publisher','Version') {
        if (-not $Node.HasAttribute($k) -or !$Node.GetAttribute($k).Trim()) { throw "Incomplete manifest $k" }
    }
}
$zip = [IO.Compression.ZipFile]::OpenRead((Get-Item -LiteralPath $Archive).FullName)
try {
    $single = @($zip.Entries | Where-Object { $_.FullName -ieq 'AppxManifest.xml' })
    $bundle = @($zip.Entries | Where-Object { $_.FullName -ieq 'AppxMetadata/AppxBundleManifest.xml' })
    if ($single.Count + $bundle.Count -ne 1) { throw 'Missing or ambiguous package manifest' }
    $isBundle = $bundle.Count -eq 1
    $manifest = if ($isBundle) { Read-PackageXml $zip 'AppxMetadata/AppxBundleManifest.xml' } else { Read-PackageXml $zip 'AppxManifest.xml' }
    $root = $manifest.DocumentElement
    $kind = if ($isBundle) { 'Bundle' } else { 'Package' }
    if ($root.LocalName -cne $kind) { throw 'Unexpected package root' }
    $identities = @($root.ChildNodes | Where-Object { $_.LocalName -ceq 'Identity' -and $_.NamespaceURI -ceq $root.NamespaceURI })
    if ($identities.Count -ne 1) { throw 'Missing or ambiguous package identity' }
    $id = $identities[0]
    Assert-Identity $id
    $name = $id.GetAttribute('Name')
    $publisher = $id.GetAttribute('Publisher')
    $version = [Version]$id.GetAttribute('Version')
    $arch = $id.GetAttribute('ProcessorArchitecture')
    $resource = $id.GetAttribute('ResourceId')
} finally { $zip.Dispose() }

# No -AllUsers, -User or provisioned-package lookup: another user's installed
# copy or an image provisioned for future users is not this user's registration.
$type = if ($isBundle) { 'Bundle' } else { 'Main' }
$hits = @(Get-AppxPackage -PackageTypeFilter $type | Where-Object {
    $_.Name -ceq $name -and $_.Publisher -ceq $publisher -and [Version]$_.Version -eq $version -and
    ($isBundle -or (($_.Architecture.ToString() -ieq $arch -or (!$arch -and $_.Architecture.ToString() -ieq 'Neutral')) -and $_.ResourceId -ceq $resource))
})
if ($hits.Count -ne 1) { throw "Exact $type registrations for current user: $($hits.Count). Do not infer deployment from filename or display name." }
$hit = $hits[0]
if ($hit.Status -ne 'Ok') { throw "Package status: $($hit.Status)" }
# Print the actual registered family. A bundle match does not prove that a
# particular nested payload was selected, launched or successfully upgraded.
[pscustomobject]@{
    CurrentUserSid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    PackageType = $type
    PackageFamilyName = $hit.PackageFamilyName
    PackageFullName = $hit.PackageFullName
    RegisteredArchitecture = [string]$hit.Architecture
    InstallLocation = $hit.InstallLocation
    Evidence = 'Current-user identity match only; not signature, byte or launch verification'
}
