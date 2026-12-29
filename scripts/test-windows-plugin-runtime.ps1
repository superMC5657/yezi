# PowerShell 7.3+. Requires the audited Windows x64 release and a populated SDK tool cache.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BunZip,
    [Parameter(Mandatory)][string]$BunExe
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$env:YEZI_TEST_BUN_ZIP = (Resolve-Path -LiteralPath $BunZip).Path
$env:YEZI_TEST_BUN_EXE = (Resolve-Path -LiteralPath $BunExe).Path
$work = Join-Path ([IO.Path]::GetTempPath()) ("yezi-plugins-" + [guid]::NewGuid())
$env:YEZI_TEST_PACKAGES = Join-Path $work packages
$null = New-Item -ItemType Directory -Path $work
Set-Location -LiteralPath (Join-Path $PSScriptRoot '..')

function Get-PluginTestBinary([string]$Package, [string]$Target) {
    $artifacts = cargo test -p $Package $Target --no-run --message-format=json-render-diagnostics
    $binary = @($artifacts | ForEach-Object { ConvertFrom-Json -InputObject $_ } |
        Where-Object { $_.executable -and $_.profile.test } | ForEach-Object { $_.executable })
    if ($binary.Count -ne 1) { throw "Expected one test binary for $Package" }
    return $binary[0]
}

$pin = bun -e "console.log(JSON.stringify(Bun.TOML.parse(await Bun.file('config/yezi.toml').text()).plugins['windows-x86_64']))" | ConvertFrom-Json
if ((Get-FileHash $env:YEZI_TEST_BUN_EXE).Hash -ne $pin.binary -or
    (Get-FileHash $env:YEZI_TEST_BUN_ZIP).Hash -ne $pin.sha256) {
    throw 'The test release does not match the compile lock'
}
cargo test -p yezi-plugins
Push-Location crates/yezi-plugins/host
try {
    $rebuilt = Join-Path $work host.js
    & $env:YEZI_TEST_BUN_EXE build host.ts --target=bun --outfile=$rebuilt
    if ((Get-Content host.js -Raw).Replace("`r","") -cne (Get-Content $rebuilt -Raw).Replace("`r","")) {
        throw 'Regenerate host.js from host.ts'
    }
} finally {
    Pop-Location
}
Push-Location packages/plugin-sdk
try {
    bun install --frozen-lockfile --ignore-scripts
    bun run typecheck
    bun test
} finally {
    Pop-Location
}
cargo test -p yezi-core --test architecture_guards
cargo test -p yezi-core --lib --features test-isolated-config services::plugins -- --include-ignored
pnpm build
cargo build -p yezi-gpui -p yezi-tauri --bins --features tauri/custom-protocol
$target = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).target_directory
$tauri = Get-PluginTestBinary yezi-tauri '--lib'
$gpui = Get-PluginTestBinary yezi-gpui '--bin=yezi-gpui'
$plugins = Get-PluginTestBinary yezi-plugins '--lib'
$files = @((Join-Path $target debug/yezi.exe), (Join-Path $target debug/yezi-gpui.exe), $tauri, $gpui, $plugins)
$files += @('crates/yezi-plugins/host/host.js', 'config/yezi.toml', 'packages/plugin-sdk/src/v2.ts', 'packages/plugin-sdk/tools/manifest.ts')
$hashes = Get-FileHash -LiteralPath $files
$hashes | Format-List Path, Hash
bun packages/plugin-sdk/acceptance.ts $env:YEZI_TEST_PACKAGES
foreach ($test in @($tauri, $gpui)) {
    & $test plugin_ --nocapture
}
& $env:YEZI_TEST_BUN_EXE packages/plugin-sdk/acceptance-v2.ts (Join-Path $work v2) $tauri $gpui $plugins
foreach ($initial in $hashes) {
    if ((Get-FileHash -LiteralPath $initial.Path).Hash -ne $initial.Hash) {
        throw "Binary changed during acceptance: $($initial.Path)"
    }
}
Write-Output "Retained fixtures: $work"
