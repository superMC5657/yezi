# PowerShell 7.3+, 7-Zip, and two locally built NSIS installers. Never launches an installer.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BunExe,
    [Parameter(Mandatory)][string]$V1Packages,
    [Parameter(Mandatory)][string]$TauriInstaller,
    [Parameter(Mandatory)][string]$GpuiInstaller
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$env:YEZI_TEST_BUN_EXE = (Resolve-Path -LiteralPath $BunExe).Path
$env:YEZI_TEST_PACKAGES = (Resolve-Path -LiteralPath $V1Packages).Path
$stable = (Resolve-Path -LiteralPath $TauriInstaller).Path
$preview = (Resolve-Path -LiteralPath $GpuiInstaller).Path
$work = Join-Path ([IO.Path]::GetTempPath()) ("yezi-release-" + [guid]::NewGuid())
$null = New-Item -ItemType Directory -Path $work
Set-Location -LiteralPath (Join-Path $PSScriptRoot '..')
. (Join-Path $PSScriptRoot 'plugin-test-binary.ps1')

$pin = bun --no-install --no-env-file -e "console.log(Bun.TOML.parse(await Bun.file('config/yezi.toml').text()).plugins['windows-x86_64'].binary)"
if ((Get-FileHash -LiteralPath $env:YEZI_TEST_BUN_EXE).Hash -ne $pin) { throw 'Incorrect Bun executable' }
$files = @($stable, $preview, $env:YEZI_TEST_BUN_EXE, 'crates/yezi-plugins/host/host.js', 'config/yezi.toml',
    'packages/plugin-sdk/src/v2.ts', 'packages/plugin-sdk/tools/manifest.ts')
foreach ($name in 'a.zip', 'b.zip') {
    $files += Join-Path $env:YEZI_TEST_PACKAGES $name
}
foreach ($pair in @(@($stable, 'stable', 'yezi.exe'), @($preview, 'preview', 'yezi-gpui-preview.exe'))) {
    $dir = Join-Path $work $pair[1]
    & 7z.exe x "-o$dir" $pair[0] | Out-Host
    $exe = Join-Path $dir $pair[2]
    $files += $exe
    $env:YEZI_TEST_CLIENT = $exe
    & $env:YEZI_TEST_BUN_EXE --no-install --no-env-file -e @'
const client = await Bun.file(Bun.env.YEZI_TEST_CLIENT).bytes()
const host = await Bun.file("crates/yezi-plugins/host/host.js").bytes()
const pin = Bun.TOML.parse(await Bun.file("config/yezi.toml").text()).plugins.bundled_index_sha256
const bytes = Buffer.from(client)
if (!bytes.includes(host) || !bytes.includes(pin)) throw Error("Client host or compile lock mismatch")
'@
    $resources = Join-Path $dir 'plugins'
    $originals = @(Get-ChildItem -File -LiteralPath assets/plugins)
    if (@(Get-ChildItem -LiteralPath $resources -Force).Count -ne $originals.Count) { throw "Resource count in $dir" }
    foreach ($original in $originals) {
        $path = Join-Path $resources $original.Name
        if ((Get-FileHash -LiteralPath $path).Hash -ne (Get-FileHash -LiteralPath $original.FullName).Hash) {
            throw "Incorrect release bytes in $path"
        }
        $files += $path
    }
}

$tauri = Get-PluginTestBinary yezi-tauri '--lib'
$gpui = Get-PluginTestBinary yezi-gpui '--bin=yezi-gpui'
$core = Get-PluginTestBinary yezi-core '--test=plugin_distribution'
$registry = Get-PluginTestBinary yezi-plugins '--lib'
$hashes = Get-FileHash -LiteralPath ($files + @($tauri, $gpui, $core, $registry))
$hashes | Format-List Path, Hash
& $env:YEZI_TEST_BUN_EXE --no-install --no-env-file plugins/acceptance.ts $tauri $gpui $core (Join-Path $work stable/plugins) (Join-Path $work preview/plugins)
$test = 'tests::bundles::distributed_packages_upgrade_only_on_request_and_rollback_to_the_original_bytes'
if (-not ((& $registry --list --exact $test) -match ': test$')) { throw "Missing distribution upgrade test" }
foreach ($channel in 'stable', 'preview') {
    $env:YEZI_TEST_ORIGINALS = Join-Path $work "$channel/plugins"
    & $registry --exact $test
}
foreach ($initial in $hashes) {
    if ((Get-FileHash -LiteralPath $initial.Path).Hash -ne $initial.Hash) {
        throw "File changed during acceptance: $($initial.Path)"
    }
}
Write-Output "Retained distributions: $work"
