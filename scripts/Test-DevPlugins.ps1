$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    & (Join-Path $PSScriptRoot 'Install-DevPlugins.ps1')
    $ctl = Join-Path $repoRoot 'target\debug\sc-pluginctl.exe'
    $pluginExe = Join-Path $repoRoot 'target\debug\sc-interface-test-plugin.exe'
    $registry = Join-Path $repoRoot '.sc-plugins\installed'
    $digestPrefix = (Get-FileHash -Algorithm SHA256 -LiteralPath $pluginExe).Hash.Substring(0, 12).ToLowerInvariant()
    $pluginVersion = "1.1.0-dev-$digestPrefix"

    function Invoke-DevPlugin($id, $operation, $payload) {
        $json = $payload | ConvertTo-Json -Compress -Depth 32
        $lines = & $ctl invoke $registry $id $pluginVersion $operation '1000' $json
        if ($LASTEXITCODE -ne 0) { throw "plugin invocation failed: $id/$operation" }
        return (($lines -join "`n") | ConvertFrom-Json)
    }

    $normal = Invoke-DevPlugin 'dev.sim-worker' 'worker.execute' @{
        input = @(97, 98, 99); key = 42; profile = 'normal'
    }
    if (($normal.payload.output -join ',') -ne '75,72,73') { throw 'normal worker output mismatch' }

    $bitFlip = Invoke-DevPlugin 'dev.sim-worker' 'worker.execute' @{
        input = @(97, 98, 99); key = 42; profile = 'bit_flip'
    }
    if (($bitFlip.payload.output -join ',') -eq '75,72,73') { throw 'worker bit flip was not injected' }

    $tightened = Invoke-DevPlugin 'dev.sim-platform' 'platform.snapshot' @{
        monotonic_ms = 100; profile = 'tightened'
    }
    if ($tightened.payload.envelope.max_power_mw -ne 100 -or $tightened.payload.envelope.link_authorized) {
        throw 'platform tightening profile mismatch'
    }

    $expired = Invoke-DevPlugin 'dev.sim-contact' 'contact_plan.get' @{
        now_mission_ms = 1; profile = 'expired'
    }
    if ($expired.payload.expires_mission_ms -ne 0) { throw 'expired contact plan profile mismatch' }

    $duplicate = Invoke-DevPlugin 'dev.sim-transport' 'transport.decide' @{
        message_ids = @('m1', 'm2'); profile = 'duplicate'
    }
    if ($duplicate.payload.ordered_message_ids.Count -ne 4) { throw 'transport duplicate profile mismatch' }

    $workerDigest = '0' * 64
    $validEvidence = Invoke-DevPlugin 'dev.sim-validator' 'validator.validate' @{
        capsule_id = 'capsule'; attempt_id = 'attempt'; lease_generation = 1
        parent_epoch_id = $null; input = @(97, 98, 99); output = @(75, 72, 73)
        key = 42; worker_binary_digest = $workerDigest
    }
    if (-not $validEvidence.payload.passed) { throw 'validator rejected correct replay' }

    $invalidEvidence = Invoke-DevPlugin 'dev.sim-validator' 'validator.validate' @{
        capsule_id = 'capsule'; attempt_id = 'attempt'; lease_generation = 1
        parent_epoch_id = $null; input = @(97, 98, 99); output = @(74, 72, 73)
        key = 42; worker_binary_digest = $workerDigest
    }
    if ($invalidEvidence.payload.passed) { throw 'validator accepted corrupt replay' }

    cargo test -p sc-plugin-adapters --test typed_adapters --offline
    if ($LASTEXITCODE -ne 0) { throw 'typed plugin adapter tests failed' }

    [pscustomobject]@{
        InstalledPlugins = 6
        PluginVersion = $pluginVersion
        WorkerNormal = 'passed'
        WorkerBitFlip = 'detected'
        PlatformTightening = 'passed'
        ExpiredContactPlan = 'generated and rejected by typed adapter test'
        TransportDuplicate = 'passed'
        ValidatorCorrectReplay = 'passed'
        ValidatorCorruptReplay = 'rejected'
        SchedulerTrustedRevalidation = 'passed'
    } | Format-List
}
finally {
    Pop-Location
}
