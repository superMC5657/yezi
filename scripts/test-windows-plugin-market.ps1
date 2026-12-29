# PowerShell 7.3+. All distribution inputs are local and the signing keys live in memory.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BunExe,
    [Parameter(Mandatory)][string]$Bundled,
    [Parameter(Mandatory)][string]$CatalogSamples
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$env:YEZI_TEST_BUN_EXE = (Resolve-Path -LiteralPath $BunExe).Path
$resources = (Resolve-Path -LiteralPath $Bundled).Path
$samples = (Resolve-Path -LiteralPath $CatalogSamples).Path
$work = Join-Path ([IO.Path]::GetTempPath()) ("yezi-market-" + [guid]::NewGuid())
Set-Location -LiteralPath (Join-Path $PSScriptRoot '..')
. (Join-Path $PSScriptRoot 'plugin-test-binary.ps1')

$pin = & $env:YEZI_TEST_BUN_EXE --no-install --no-env-file -e "console.log(JSON.stringify(Bun.TOML.parse(await Bun.file('config/yezi.toml').text()).plugins))" | ConvertFrom-Json
if ($pin.market.index_url -or $pin.market.root_key -or $pin.market.official_key) { throw 'Production trust must be blank' }
if ((Get-FileHash -LiteralPath $env:YEZI_TEST_BUN_EXE).Hash -ne $pin.'windows-x86_64'.binary) { throw 'Incorrect Bun' }
$files = @('crates/yezi-plugins/host/host.js', 'config/yezi.toml', 'packages/plugin-sdk/src/v2.ts',
    'packages/plugin-sdk/src/index.ts', 'packages/plugin-sdk/tools/manifest.ts', $env:YEZI_TEST_BUN_EXE)
# These are the reviewed 056-06 and 060-06 fixtures. A replacement must not silently
# change which plugin runs with the test user's privileges.
$reference = [ordered]@{
    'index.json'    = 'be6165deb746fd58db2158e93bb3504f04ee4b17a0145003373c937dd0a13e4a'
    'translate.zip' = 'be9aa61626dfb352fcb2e2f6179a2d1c6e82897719c77361542048d5a64f6835'
    'digest.zip'    = '350bd7a64b3e9da298cb092bd2359bff8bcc1478c956e5d1dac590fa7a20ce33'
    'selection.zip' = '7cf40e04721ddae30721d7a15c2843288befb790579a467fd4d8163cd9aaa715'
    'licenses.zip'  = 'c7ebbf3275230fd3a19622980c13b8710d82585269ff4722a7f39571c35fdd8a'
    'content.zip'   = '66be0efc67076519eb4d894d8bdb198daca0670dfa20deed45917e380e0b5c1a'
}
foreach ($name in $reference.Keys) {
    $official = $name -in 'index.json','translate.zip','digest.zip'
    $path = Join-Path ($official ? $resources : $samples) $name
    if ((Get-FileHash -LiteralPath $path).Hash -ne $reference[$name] -or
        ($official -and (Get-FileHash -LiteralPath (Join-Path 'assets/plugins' $name)).Hash -ne $reference[$name])) {
        throw "Incorrect reference release $path"
    }
    $files += $path
}
Push-Location packages/plugin-sdk
try {
    & $env:YEZI_TEST_BUN_EXE --no-env-file install --frozen-lockfile --ignore-scripts
    & $env:YEZI_TEST_BUN_EXE --no-install --no-env-file run typecheck
} finally {
    Pop-Location
}
pnpm build
cargo build --locked -p yezi-gpui -p yezi-tauri --bins --features tauri/custom-protocol
$target = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).target_directory
$tauri = Get-PluginTestBinary yezi-tauri '--lib'
$gpui = Get-PluginTestBinary yezi-gpui '--bin=yezi-gpui'
foreach ($client in $tauri, $gpui) {
    if (-not ((& $client --ignored --list fixed_market_packages) -match '::fixed_market_packages: test')) {
        throw "Missing market acceptance in $client"
    }
}
$files += @((Join-Path $target debug/yezi.exe), (Join-Path $target debug/yezi-gpui.exe), $tauri, $gpui)
$hashes = Get-FileHash -LiteralPath $files
$hashes | Format-List Path, Hash
& $env:YEZI_TEST_BUN_EXE --no-install --no-env-file packages/plugin-sdk/acceptance-market.ts $work $resources $samples $tauri $gpui
foreach ($initial in $hashes) {
    if ((Get-FileHash -LiteralPath $initial.Path).Hash -ne $initial.Hash) { throw "Changed during acceptance $($initial.Path)" }
}
Write-Output "Retained market fixtures: $work"
