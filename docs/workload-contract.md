# Workload Contract

Every admitted workload declares partitioning, determinism, input/output schemas, execution-checkpoint format, validation policy, merge policy, numeric tolerances, resource envelope, deadline/priority, survivability class, and side effects. A workload without a semantic validation policy is rejected.

The reference workload is a deterministic byte transform (`output[i] = input[i] XOR key`). It is partitionable by byte range, has no external side effects, uses exact deterministic replay, and treats digest checks as integrity evidence only.

