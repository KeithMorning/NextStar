# H1 Fault Model

Between adjacent certified epochs, at most one dominant transient/failure occurs in each declared independent fault domain; the minimum trusted metadata base is not simultaneously corrupted by a correlated event; the network may delay, duplicate, reorder, drop, or partition traffic; and sufficient resources/contact eventually return.

Independence is declared across power/reset, process/address space, memory region, software version, processor/accelerator, and physical node. If the declaration cannot be established, certification stops or enters an explicit degraded state.

## Demonstrated in this slice

- candidate corruption is rejected by deterministic replay;
- stale lease generations and mismatched parent epochs cannot commit;
- WAL/manifest recovery exposes an old or a complete new epoch;
- corrupt immutable objects, WAL records, and manifests are detected;
- duplicate state transitions and commit requests are replay-safe.

## Still assumptions

- physical fault-domain independence and the minimum trusted metadata base;
- Linux guard pages, `memfd` sealing, namespaces/seccomp/cgroups, and IOMMU behavior;
- durable storage flush guarantees of flight hardware;
- multi-node custody, link behavior, and flight-control envelope integration.

