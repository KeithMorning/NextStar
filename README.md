# Space Constellation Compute Runtime

An executable M0–M3 software baseline for preserving trustworthy computational progress under silent-fault risk. It implements versioned domain types, an explicit attempt state machine, immutable objects, replay validation, WAL-backed atomic epoch manifests, bounded child workers, durable intermittent transport and custody, validated external contact plans, auditable resource-aware placement, deterministic fault campaigns, and structured evidence bundles.

It includes an auditable M3 contact-aware placement heuristic, but intentionally does **not** implement a permanently online, globally strongly consistent constellation scheduler or claim that hashes prove semantic correctness.

## Run

```text
cargo test --workspace
cargo run -p sc-lab -- .sc-lab
```

The lab command runs the single-node certification loop plus a three-node partition/contact/stale-result/node-loss scenario and writes a JSON evidence bundle. Hardware-specific Linux `memfd`, guard-page, namespace/seccomp/cgroup, EDAC/IOMMU, power-control, and radiation-equivalent claims remain platform qualification work; portable tests prove software protocol semantics only.

Six replaceable development interfaces are available through digest-verified out-of-process runtime plugins. Run `scripts\Install-DevPlugins.ps1` to install them and `scripts\Test-DevPlugins.ps1` for the development campaign. See [docs/plugins.md](docs/plugins.md) for packaging and safety boundaries, and [docs/plugin-test-matrix.md](docs/plugin-test-matrix.md) for fault profiles.
