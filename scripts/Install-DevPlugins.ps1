$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    cargo build -p sc-plugin-host --bins -p sc-plugin-adapters --bin sc-interface-test-plugin --offline
    if ($LASTEXITCODE -ne 0) { throw 'plugin build failed' }

    $ctl = Join-Path $repoRoot 'target\debug\sc-pluginctl.exe'
    $pluginExe = Join-Path $repoRoot 'target\debug\sc-interface-test-plugin.exe'
    $registry = Join-Path $repoRoot '.sc-plugins\installed'
    $digestPrefix = (Get-FileHash -Algorithm SHA256 -LiteralPath $pluginExe).Hash.Substring(0, 12).ToLowerInvariant()
    $pluginVersion = "1.1.0-dev-$digestPrefix"
    $specs = @(
        @{ Kind = 'worker';       Id = 'dev.sim-worker';    Dir = 'sim-worker-1.1' },
        @{ Kind = 'validator';    Id = 'dev.sim-validator'; Dir = 'sim-validator-1.1' },
        @{ Kind = 'platform';     Id = 'dev.sim-platform';  Dir = 'sim-platform-1.1' },
        @{ Kind = 'contact-plan'; Id = 'dev.sim-contact';   Dir = 'sim-contact-1.1' },
        @{ Kind = 'transport';    Id = 'dev.sim-transport'; Dir = 'sim-transport-1.1' },
        @{ Kind = 'scheduler';    Id = 'dev.sim-scheduler'; Dir = 'sim-scheduler-1.1' }
    )

    foreach ($spec in $specs) {
        $package = Join-Path $repoRoot ".sc-plugins\packages\$($spec.Dir)-$digestPrefix"
        & $ctl pack $spec.Kind $spec.Id $pluginVersion $pluginExe $package
        if ($LASTEXITCODE -ne 0) { throw "packing $($spec.Id) failed" }
        & $ctl install $package $registry
        if ($LASTEXITCODE -ne 0) { throw "installing $($spec.Id) failed" }
    }

    & $ctl doctor $registry
    if ($LASTEXITCODE -ne 0) { throw 'plugin registry doctor failed' }
    Write-Output "Development plugin version: $pluginVersion"
}
finally {
    Pop-Location
}
