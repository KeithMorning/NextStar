# Implementation status — 2026-08-12

## Software baseline implemented and verified

- M0: H1 model, versioned domain objects, explicit lifecycle table, workload contract, ADRs, and injection matrix;
- M1: file-backed immutable inputs, bounded candidate arena, real child-process worker and hang deadline termination, replay validation, structured evidence, WAL/manifest commit, restart recovery, stale generation/parent checks, and resource-envelope deadline controller;
- M2: bounded persistent inbox/outbox, duplicate and reorder handling, durable custody offer/accept/receipt/release, dual-snapshot recovery, external contact windows, three-node partition/contact/stale-result/node-loss scenario;
- M3 software heuristic: validated versioned contact-plan ingestion, power/storage/compute/deadline-aware placement, independent witness selection, rolling batch resource depletion, and compute/storage/bandwidth/energy estimates;
- deterministic H1 campaign controller that explicitly stops certification after a second dominant fault in one declared domain;
- installable out-of-process runtime plugins for worker, validator, platform, transport, contact-plan, scheduler, and object-store interfaces, with six typed deterministic development plugins and trusted result revalidation;
- machine-readable evidence bundle containing capsule, validator evidence, epoch chain, contact plan, placement, fault/network timeline, custody state, invariant report, and resource metrics.

The workspace has 60 passing Windows Rust unit/integration tests after this milestone, including real worker/plugin child-process execution, termination, profile injection, and scheduler-proposal revalidation. Formatting and Clippy warnings-as-errors pass on Windows. The complete workspace, including the Linux-only `memfd`/guard-page module, also passes `cargo check` and Clippy warnings-as-errors for `x86_64-unknown-linux-gnu`.

## Platform qualification still required

- target-kernel qualification of the supplied Linux `memfd`/`mmap`, two-sided guard-page and sealing implementation, plus descriptor passing and namespace/seccomp/cgroup/IOMMU policy tests;
- compiling and running the supplied C++ reference worker with the mission compiler/toolchain (this host lacks a configured C++ compiler; the equivalent Rust child-process protocol is tested);
- flight-control hardware adapter, watchdog/reset/power-cycle integration, and measured response to envelope tightening;
- EDAC/ECC telemetry correlation, A/B image behavior, storage flush/torn-write characterization, accelerator reset, and COTS-board thermal/power baselines;
- radiation-equivalent injection and mission-specific residual-error estimates;
- BPv7/BPSec interoperability, if required;
- hardware-in-the-loop and in-orbit demonstration.

These are physical/platform claims and cannot be established by portable software tests. They are explicit acceptance gates, not silently assumed properties.
