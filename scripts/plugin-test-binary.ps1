# Shared by the isolated, fixed-client Windows acceptance scripts.
function Get-PluginTestBinary([string]$Package, [string]$Target) {
    $artifacts = cargo test --locked -p $Package $Target --no-run --message-format=json-render-diagnostics
    $binary = @($artifacts | ForEach-Object { ConvertFrom-Json -InputObject $_ } |
        Where-Object { $_.executable -and $_.profile.test } | ForEach-Object { $_.executable })
    if ($binary.Count -ne 1) { throw "Expected one test binary for $Package" }
    return $binary[0]
}
