# Codex Project Context — Space Constellation Compute Runtime

This file is the authoritative development context for Codex and human contributors.

Read `TECHNICAL_FEASIBILITY.md` before making architectural changes.

## 1. Mission

Build a dependable distributed compute runtime for satellite compute payloads operating under:

- silent data corruption risk from high-energy particle effects;
- intermittent and time-varying inter-satellite links;
- long disconnection periods and delayed coordination;
- node reset, permanent loss, and constrained energy/storage/bandwidth;
- COTS processors and accelerators;
- a strict safety boundary from the satellite flight-control system.

The product is not a general terrestrial cluster manager moved into space.

The core product property is:

> Preserve and advance trustworthy computational progress over intermittent topology under silent-fault risk.

## 2. Hard System Boundary

The project runs in the compute-payload domain.

It must not replace or depend on the flight-control domain for business scheduling.

The flight-control/platform side may provide only:

- power authorization;
- thermal/resource envelope;
- reset and power-cycle control;
- trusted or quality-tagged time;
- health telemetry;
- link authorization;
- emergency stop.

Compute-payload failure must not compromise spacecraft safety.

## 3. Non-Goals for MVP

Do not expand the project into:

- attitude/orbit control;
- telemetry and command replacement;
- force, electrical, or thermal digital twins;
- orbital mechanics or laser physical-layer simulation;
- a universal proof system for arbitrary C++ or AI workloads;
- a globally strongly consistent constellation control plane;
- Kubernetes as the constellation-wide source of truth;
- generic coded computing for all workloads;
- precise radiation residual-error probability before hardware and mission data exist.

Contact plans are external versioned inputs in MVP.

## 4. MVP Fault Hypothesis H1

Between adjacent certified epochs:

- at most one dominant transient/failure occurs in each independent fault domain;
- the minimum trusted metadata base is not simultaneously corrupted by a correlated event;
- the network may delay, duplicate, reorder, drop, or partition traffic;
- sufficient resources and contact opportunities eventually become available.

Independent fault domains must consider:

- power/reset domain;
- process/address space;
- memory region;
- software version;
- processor/accelerator;
- physical node.

Three threads in one process are not three independent TMR replicas.

If H1 is exceeded or cannot be established, the runtime must stop certification or enter an explicit degraded state.

## 5. Non-Negotiable Invariants

These invariants override performance optimizations.

### INV-001 — Authoritative state is immutable

Workers must never modify authoritative inputs or certified state in place.

### INV-002 — Candidate output is not authoritative

A worker success exit code does not make its output correct or committed.

### INV-003 — Certification is explicit

Only a candidate satisfying its declared `ValidationPolicy` may become a `CertifiedEpoch`.

### INV-004 — Checkpoint types are distinct

An execution checkpoint is an optimization. A certified epoch is the authoritative recovery boundary.

### INV-005 — Commit is atomic

After crash recovery, the system must expose either the complete old epoch or the complete new epoch, never a partial epoch.

### INV-006 — Lease generations reject stale work

Late results from an expired or older lease generation must never overwrite newer state.

### INV-007 — Custody requires durable acknowledgement

Sending bytes is not custody transfer. The previous custodian may release its minimum replica only after a durable acknowledgement.

### INV-008 — Every operation is replay-safe

Messages and state transitions must be idempotent under duplicate delivery and process restart.

### INV-009 — No global-online assumption

Nodes must make safe local progress during disconnection and reconcile later.

### INV-010 — Evidence is version-bound

Evidence must bind input digest, output digest, worker binary, validator version, attempt, and epoch lineage.

### INV-011 — Hashes and signatures have limited meaning

Hashes prove integrity, and signatures prove provenance. Neither proves semantic correctness.

### INV-012 — Flight-control resource envelope wins

When the platform tightens an envelope, the runtime must checkpoint, reduce load, or stop within the declared deadline.

## 6. Core Domain Model

Implement stable, versioned schemas for:

- `ComputeCapsule`
- `Attempt`
- `Lease`
- `CandidateResult`
- `Evidence`
- `ValidationPolicy`
- `CertifiedEpoch`
- `ObjectManifest`
- `CustodyObject`
- `CustodyReceipt`
- `ContactOpportunity`
- `ContactPlan`
- `ResourceEnvelope`
- `NodeHealthEvent`

Never persist raw Rust/C++ memory layouts or process pointers.

All persisted objects require:

- schema version;
- stable identifier;
- length;
- content digest or CRC as appropriate;
- creation attempt/generation;
- parent/lineage information where applicable.

## 7. Authoritative State Machine

The intended logical flow is:

```text
Declared
  -> Leased
  -> Executing
  -> Candidate
  -> Certified
  -> Custodied
  -> Reconciled
```

Required failure transitions include:

```text
Leased/Executing -> Expired
Executing -> Failed
Candidate -> Rejected
Candidate -> Quarantined
Custodied -> TransferPending
any non-certified attempt -> Abandoned
```

Every transition must be:

- explicitly validated;
- written to a durable event journal where required;
- idempotent;
- recoverable after restart;
- covered by state-transition tests.

## 8. Compute Transaction

Implement this protocol before multi-node scheduling:

1. `Prepare`
2. `Map`
3. `Execute`
4. `Seal`
5. `Validate`
6. `Commit`
7. `ReplicateOrCustody`

### Prepare

- validate capsule/schema;
- verify input and binary digests;
- allocate `attempt_id` and `lease_generation`;
- record resource and validation policy.

### Map

- map authoritative inputs read-only;
- create a private candidate-output arena;
- attach arena header and generation;
- configure guard pages and isolation where supported.

### Execute

- run C++/GPU worker in a child process by default;
- collect liveness, exit status, EDAC/health events, time and resource measurements;
- never grant journal or certified-manifest write permission to workers.

### Seal

- revoke worker write access;
- verify lengths and schema;
- compute block digests/state root;
- mark the candidate immutable.

### Validate

- run the workload-specific policy;
- emit structured `Evidence`;
- quarantine or reject failures;
- do not hide disagreements by taking a majority without diagnostics.

### Commit

- write a WAL record;
- verify expected parent epoch;
- atomically switch the authoritative manifest;
- make the operation idempotent.

### Replicate or Custody

- replicate certified metadata and required objects;
- persist transfer state;
- require a durable receipt before releasing the old minimum replica.

## 9. Shared Arena Rules

- One writer per candidate arena.
- Authoritative inputs are read-only.
- Certified state is never exposed as writable to a worker.
- Use generation numbers to prevent ABA and stale reuse.
- Separate bulk data from control messages.
- Prefer `memfd`/`mmap` for bulk data and Unix sockets/`eventfd` for control.
- Include guard pages/canaries where practical.
- Use fixed size classes or bounded arena pools before implementing a general allocator.
- Treat opaque C++ state as rebuildable cache only.
- Measure fragmentation, cache misses, page faults, and recovery behavior.

## 10. Workload Contract

Every workload must declare:

- partitioning method;
- deterministic/non-deterministic behavior;
- input/output schema;
- execution checkpoint format;
- validation policy;
- merge/reduction policy;
- acceptable numeric tolerances;
- resource envelope;
- deadline/priority;
- survivability class;
- side effects, if any.

MVP must reject a workload that has no valid validation policy.

Preferred first workload:

```text
remote-sensing blocks
  -> preprocessing
  -> compression
  -> object detection
  -> confidence/rule validation
  -> result and critical-block custody
```

## 11. Validation Policy Classes

Support policies as composable strategies, not one universal verifier:

- `DigestOnly` — integrity only; never semantic certification by itself;
- `DomainInvariant` — ranges, residuals, schema and business/physical invariants;
- `DeterministicReplay` — independent re-execution and comparison;
- `ReplicaVote` — only across declared independent fault domains;
- `HeterogeneousWitness` — different implementation/version/hardware;
- `Abft` — restricted algebraic kernels;
- `SampledRecompute` — cost-controlled validation;
- `HumanOrFlightGate` — irreversible external effects; not MVP default.

The policy result must explain which checks passed and which fault hypothesis was used.

## 12. Consistency and Network Semantics

Do not design around a permanently available leader.

Node-local metadata may use strong consistency through WAL and atomic manifests.

Cross-node behavior uses:

- immutable content-addressed objects;
- durable inbox/outbox;
- idempotency keys;
- lease generations;
- custody offers and receipts;
- versioned contact plans;
- eventual reconciliation.

BPv7/BPSec interoperability is optional after the minimal object-transfer semantics work.

## 13. Suggested Repository Layout

```text
.
├── AGENTS.md
├── TECHNICAL_FEASIBILITY.md
├── Cargo.toml
├── rust-toolchain.toml
├── docs/
│   ├── adr/
│   ├── fault-model.md
│   ├── protocol.md
│   └── workload-contract.md
├── crates/
│   ├── sc-types/              # versioned domain types and schemas
│   ├── sc-state-machine/      # transition rules and invariants
│   ├── sc-journal/            # WAL, manifests and crash recovery
│   ├── sc-object-store/       # content-addressed chunks and integrity
│   ├── sc-arena/              # memfd/mmap candidate arena
│   ├── sc-supervisor/         # worker lifecycle and compute transaction
│   ├── sc-validator/          # validation-policy interfaces
│   ├── sc-custody/            # durable transfer and receipts
│   ├── sc-contact-plan/       # contact-plan model and versioning
│   ├── sc-scheduler/          # later: time-expanded scheduling
│   ├── sc-fault-injector/     # deterministic software fault injection
│   └── sc-lab/                # scenario runner and evidence bundles
├── workers/
│   ├── cpp-sdk/
│   └── reference-worker/
├── schemas/
├── scenarios/
└── tests/
    ├── crash-consistency/
    ├── fault-injection/
    └── intermittent-network/
```

Names may change through an ADR, but preserve the boundaries.

## 14. Development Order

### Milestone M0 — Specifications

Create and review:

- H1 fault model;
- domain schemas;
- transition table;
- invariants;
- workload contract;
- failure-injection coverage matrix.

Do not write the scheduler first.

### Milestone M1 — Single-node trusted loop

Implement:

- types and state machine;
- journal and atomic manifest;
- arena and reference worker;
- Supervisor transaction;
- one deterministic validator;
- fault-injection hooks;
- crash-recovery tests.

Exit condition: zero erroneous certifications in the declared single-node H1 campaign.

### Milestone M2 — Intermittent three-node lab

Implement:

- durable object transfer;
- custody offer/accept/receipt;
- duplicate and stale-result suppression;
- programmable contact windows;
- node-loss recovery;
- evidence-bundle export.

Exit condition: certified progress loses no more than one epoch and stale generations never overwrite current state.

### Milestone M3 — Contact-aware scheduling

Only after M1/M2 semantics are stable:

- resource envelopes;
- contact-plan ingestion;
- placement heuristic;
- witness placement;
- rolling replanning;
- power/storage/bandwidth accounting.

## 15. First Implementation Slice

The first vertical slice should be intentionally small:

1. A file-backed immutable input object;
2. A `ComputeCapsule` describing a deterministic transform;
3. A Rust Supervisor creating a `memfd` candidate arena;
4. A child C++ worker reading input and writing candidate output;
5. A seal operation computing output digest;
6. A deterministic replay validator;
7. A WAL-backed `CertifiedEpoch` commit;
8. Restart recovery;
9. Fault injection at every boundary;
10. A machine-readable evidence bundle.

Use a simple transform before remote-sensing logic, such as block checksum or matrix operation. The goal is to prove transaction semantics, not scientific performance.

## 16. Required Tests Before Feature Expansion

### State machine

- invalid transitions are rejected;
- repeated valid transitions are idempotent;
- expired generations cannot commit;
- parent-epoch mismatch cannot commit.

### Crash consistency

- crash before WAL append;
- crash after WAL append but before sync;
- crash after sync but before manifest switch;
- crash after manifest switch;
- recovery exposes only old or complete new epoch.

### Arena

- worker cannot write authoritative input;
- guard-page violation terminates worker;
- stale generation cannot seal;
- seal revokes write access;
- malformed header/length/schema is rejected;
- arena reuse does not resurrect old references.

### Network/custody

- duplicate offer/accept/receipt;
- reordered messages;
- sender restart before and after receipt;
- receiver restart before and after durable persist;
- old attempt delivered after a newer generation;
- node loss before and after custody transfer.

### Silent fault injection

- input chunk bit flip;
- candidate output bit flip;
- manifest bit flip;
- journal-record corruption;
- validator disagreement;
- correlated health event with a candidate.

## 17. Evidence and Observability

Every test scenario must emit an evidence bundle containing:

- scenario ID and random seed;
- software and schema versions;
- capsule and object manifests;
- fault timeline;
- contact-plan version;
- node health events;
- attempts and lease generations;
- validator evidence;
- certified-epoch chain;
- final invariant-check report;
- compute, storage, bandwidth and energy estimates.

Logs alone are insufficient. Evidence must be structured and replayable.

## 18. Coding Rules

- Prefer explicit state machines over implicit lifecycle flags.
- Keep the trusted Rust core small and auditable.
- Isolate `unsafe` code in narrow modules with stated invariants and tests.
- Do not use Rust memory safety as a claim against physical memory corruption.
- Do not allow C++ exceptions or segmentation faults to cross the process boundary.
- Do not persist raw pointers or compiler-dependent object layouts.
- Make every externally received command/message idempotent.
- Version every persistent schema.
- Use monotonic time for local timeout decisions; attach time-quality metadata to wall/mission time.
- Avoid unbounded queues, retries, allocations and logs.
- Treat storage write amplification as a first-class metric.
- Do not introduce global consensus without an ADR and a demonstrated unique-decision requirement.
- Do not add TMR by default; declare fault-domain independence and cost first.
- Do not claim semantic correctness from hashes/signatures.
- Every reliability claim requires a fault-injection test.

## 19. Change Control

Create an ADR before changing any of these decisions:

- flight-control/compute-payload boundary;
- immutable authoritative state;
- candidate-before-certification model;
- process isolation default for high-risk workers;
- no global-online consistency assumption;
- workload-specific validation policy;
- external contact-plan input for MVP;
- ABFT/coded-computing scope.

ADR format:

```markdown
# ADR-NNN: Title

## Status

Proposed | Accepted | Superseded

## Context

## Decision

## Fault-model impact

## Safety/liveness impact

## Resource impact

## Alternatives

## Verification
```

## 20. Definition of Done

A feature is not done until:

- its state/invariant impact is documented;
- persistent schemas are versioned;
- restart and duplicate-delivery behavior is defined;
- failure modes are added to the coverage matrix;
- deterministic tests exist;
- injected-fault tests exist where relevant;
- metrics and evidence are emitted;
- no authoritative state is writable by a worker;
- docs and ADRs are updated.

## 21. How Codex Should Start

For a new repository, Codex should perform this sequence:

1. Read this file and `TECHNICAL_FEASIBILITY.md`.
2. Inspect existing files and preserve unrelated user changes.
3. Propose the smallest M0/M1 plan; do not begin with the scheduler.
4. Create schemas and invariant tests before implementing optimization.
5. Build the first single-node transaction vertical slice.
6. Run normal, crash, stale-generation and bit-flip scenarios.
7. Report which fault-model claims are demonstrated and which remain assumptions.

Recommended first Codex request:

```text
Read AGENTS.md and TECHNICAL_FEASIBILITY.md completely. Build Milestone M0 and the smallest M1 vertical slice. Start by defining the versioned domain model, state-machine invariants, WAL/manifest crash semantics, and a deterministic test plan. Do not implement the constellation scheduler yet. Before coding, show the proposed repository structure, ADRs, and exact acceptance tests. Then implement and verify the slice end to end.
```
