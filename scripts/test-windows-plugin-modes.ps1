# Windows x64, PowerShell 7.3+. This experiment creates and removes temporary AppContainer profiles.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BunExe)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$runtime = (Resolve-Path -LiteralPath $BunExe).Path
Set-Location -LiteralPath (Join-Path $PSScriptRoot '..')
. (Join-Path $PSScriptRoot 'plugin-test-binary.ps1')
$binary = Get-PluginTestBinary yezi-plugins '--test=execution_modes'
$plugins = Get-PluginTestBinary yezi-plugins '--lib'
$core = Get-PluginTestBinary yezi-core '--lib'
$fixtures = @($binary, $runtime, $plugins, $core,
    'crates/yezi-plugins/tests/execution_modes/sample.ts',
    'crates/yezi-plugins/tests/execution_modes/module.ts',
    'crates/yezi-plugins/tests/execution_modes/run.ts',
    'tests/fixtures/plugins/licenses-v2.json')
$hashes = Get-FileHash -LiteralPath $fixtures
$hashes | Format-List Path,Hash

function Invoke-IsolatedExperiment([string]$Program, [int]$Expected, [string[]]$Filter = @()) {
    $profileDir = [IO.Directory]::CreateTempSubdirectory('yezi-modes-')
    $start = [Diagnostics.ProcessStartInfo]::new($Program)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.WorkingDirectory = $profileDir.FullName
    $start.Environment.Clear()
    $start.Environment['SystemRoot'] = $env:SystemRoot
    $start.Environment['YEZI_TEST_BUN_EXE'] = $runtime
    foreach ($key in 'HOME','USERPROFILE','TEMP','TMP','LOCALAPPDATA','APPDATA','XDG_CONFIG_HOME') {
        $start.Environment[$key] = $profileDir.FullName
    }
    foreach ($item in @('--ignored','--nocapture','--test-threads=1') + $Filter) { $start.ArgumentList.Add($item) }
    $runner = [Diagnostics.Process]::Start($start)
    try {
        $out = $runner.StandardOutput.ReadToEndAsync()
        $err = $runner.StandardError.ReadToEndAsync()
        $runner.WaitForExit()
        $log = $out.GetAwaiter().GetResult()
        $errors = $err.GetAwaiter().GetResult()
        if ($errors) { Write-Host $errors }
        if ($runner.ExitCode -ne 0 -or $log -notmatch "$Expected passed; 0 failed") {
            throw "Execution experiment failed in $Program. $log"
        }
        return $log
    } finally {
        $runner.Dispose()
        if (-not (Get-ChildItem -LiteralPath $profileDir.FullName -Force)) {
            $profileDir.Delete()
        } else {
            Write-Host "Retained test profile: $($profileDir.FullName)"
        }
    }
}

$log = Invoke-IsolatedExperiment $binary 3
$log += Invoke-IsolatedExperiment $plugins 1 'reviewed_content_examples'
$log += Invoke-IsolatedExperiment $core 1 'active_view_coalesces_changes'
Write-Output $log
$known = @{}
foreach ($row in [regex]::Matches($log, 'FIXTURE (\S+) ([0-9a-f]{64})')) {
    $known.Add($row.Groups[1].Value, $row.Groups[2].Value)
}
foreach ($file in 'content-v1.zip','content-v2.zip','group.zip','shared.zip','shared.js','container.js','module.ts') {
    if (-not $known.ContainsKey($file)) { throw "No hash for $file" }
}
if ($known['shared.js'] -ne $known['container.js']) { throw 'Different JavaScript artifacts' }
if ($known['module.ts'] -ne $hashes[5].Hash) { throw 'Unexpected module loader' }
foreach ($mode in 'Shared','Container','Wasm') {
    $rows = [regex]::Matches($log, "LAB $mode [1-5] (\d+) (\d+) (\d+) (\d+) ")
    if ($rows.Count -ne 5) { throw "Incomplete measurements for $mode" }
    $medians = foreach ($index in 1..4) {
        $values = @($rows | ForEach-Object { [long]$_.Groups[$index].Value } | Sort-Object)
        $values[2]
    }
    Write-Output "$mode median (setup us, first result us, peak KiB, cancellation us) $medians"
}
foreach ($initial in $hashes) {
    if ((Get-FileHash -LiteralPath $initial.Path).Hash -ne $initial.Hash) { throw 'Fixture changed' }
}
