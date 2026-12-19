# Exclusively the disposable workflow desktop. Do not disable networking for
# the runner, other programs, or the host. Remove only our own temporary rules.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REPOSITORY -ne 'peng2132/WaftMail' -or $env:GITHUB_EVENT_NAME -ne 'push' -or
    $env:DELIVERY -ne 'windows' -or
    $env:GH_TOKEN -or $env:GITHUB_TOKEN -or $env:TAURI_SIGNING_PRIVATE_KEY -or
    (git rev-parse HEAD) -ne $env:GITHUB_SHA) { throw 'Wrong desktop' }
# The version taking over: a signed candidate's own, or the pinned 0.5.0 inspection packages.
$incoming = '0.5.0'
if ($env:WAFT_CANDIDATE_UI -eq '1') {
    $incoming = $env:VERSION
    if ($incoming -cnotmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' -or
        [version]$incoming -lt [version]'0.5.0' -or
        $env:GITHUB_REF -cnotmatch ('^refs/tags/v' + [regex]::Escape($incoming) + '-rc\.[1-9][0-9]*$') -or
        $env:GITHUB_WORKFLOW_REF -cne "peng2132/WaftMail/.github/workflows/gpui-candidate.yml@$env:GITHUB_REF" -or
        $env:GITHUB_WORKFLOW_SHA -ne $env:GITHUB_SHA -or $env:GITHUB_RUN_ATTEMPT -ne '1' -or
        (Split-Path -Leaf $env:RUNNER_TEMP) -ne 'saved-by-ui-windows' -or
        $env:FAULTS -ne '0' -or $env:WAFT_OFFLINE_UPDATE -ne '0') { throw 'Wrong candidate source' }
} elseif ($env:GITHUB_REF -ne 'refs/heads/codex/gpui-acceptance-20261214') { throw 'Wrong inspection source' }
$guest = Join-Path $env:RUNNER_TEMP 'Waft Install'
if (Test-Path -LiteralPath $guest) { throw 'Dirty install location' }
$apps = @(
    (Join-Path $guest 'Waft.exe')
    (Join-Path $guest 'uninstall.exe')
    (Join-Path $env:RUNNER_TEMP 'previous\Waft_0.4.8_x64-setup.exe')
    (Join-Path $env:RUNNER_TEMP "inspected\Waft_${incoming}_x64-setup.exe")
)
$views = @(foreach ($base in @([Environment]::GetFolderPath('ProgramFilesX86'), $env:ProgramFiles, $env:LOCALAPPDATA)) {
    $folder = Join-Path $base 'Microsoft\EdgeWebView\Application'
    if (Test-Path -LiteralPath $folder) {
        Get-ChildItem -Path (Join-Path $folder '*\msedgewebview2.exe') -File | Select-Object -ExpandProperty FullName
    }
})
if ($views.Count -eq 0) { throw 'No installed local WebView2 runtime' }
if (Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue | Where-Object { $_.Path -in $views }) {
    throw 'WebView2 runtime already in use on this guest'
}
if ($env:WEBVIEW2_BROWSER_EXECUTABLE_FOLDER -or $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS) { throw 'Unexpected browser' }
$apps += $views
$rules = @()
try {
    $enabled = @(Get-NetFirewallProfile -PolicyStore ActiveStore | Where-Object { $_.Enabled -eq 'True' })
    if ($enabled.Count -ne 3) { throw 'Firewall profiles not active' }
    $remote = @('0.0.0.0-126.255.255.255', '128.0.0.0-255.255.255.255', '::2-ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff')
    foreach ($file in ($apps | Sort-Object -Unique)) {
        $name = 'Waft-offline-' + [Guid]::NewGuid().ToString('N')
        $rules += New-NetFirewallRule -Name $name -DisplayName $name -Program $file -RemoteAddress $remote -Profile Any -Enabled True -Direction Outbound -Action Block
        $rule = Get-NetFirewallRule -PolicyStore ActiveStore -Name $name
        if ($rule.Enabled -ne 'True' -or $rule.Action -ne 'Block' -or $rule.Direction -ne 'Outbound' -or
            ($rule | Get-NetFirewallApplicationFilter).Program -ne $file) { throw 'Rule not active' }
        $ranges = @(($rule | Get-NetFirewallAddressFilter).RemoteAddress)
        if ($ranges.Count -ne $remote.Count -or (Compare-Object ($remote | Sort-Object) ($ranges | Sort-Object))) {
            throw 'Remote ranges differ'
        }
    }
    Write-Output 'proof windows_egress=loopback_only webview_covered=1'
    $env:WAFT_LOCAL_ONLY = 'windows'
    python -IB .github/scripts/upgrade-acceptance/old_windows_ui.py
    if ($LASTEXITCODE -ne 0) { throw 'Offline UI or install evidence missing' }
} finally {
    Remove-Item Env:\WAFT_LOCAL_ONLY -ErrorAction SilentlyContinue
    # In case NSIS restarted the test process before an assertion failed,
    # keep the app offline until it has exited.
    $testExe = Join-Path $guest 'Waft.exe'
    foreach ($app in @(Get-Process -Name Waft -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $testExe })) {
        Stop-Process -InputObject $app -Force
        if (-not $app.WaitForExit(10000)) { throw 'Test process remained active' }
    }
    $stopAt = [DateTime]::UtcNow.AddSeconds(25)
    while (Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue | Where-Object { $_.Path -in $views }) {
        if ([DateTime]::UtcNow -ge $stopAt) { throw 'Test browser still active, retaining isolation on guest' }
        Start-Sleep -Milliseconds 500
    }
    foreach ($rule in $rules) {
        Remove-NetFirewallRule -Name $rule.Name
    }
    Write-Output 'proof temporary_program_rules_removed=1'
}
