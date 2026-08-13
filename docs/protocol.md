# Compute Transaction Protocol

The authoritative sequence is `Prepare -> Map -> Execute -> Seal -> Validate -> Commit -> ReplicateOrCustody`.

Inputs and certified epochs are immutable. A worker writes only a generation-bound candidate arena. Seal checks schema/length and hashes the output. Validation emits version-bound structured evidence. Commit checks the lease generation and expected parent, appends and syncs a checksummed WAL record, writes and syncs a new immutable sequence-numbered manifest, then advances one of two checksummed pointer slots. Recovery selects the newest pointer whose referenced manifest verifies and falls back to the prior slot after a torn/corrupt write. Repeating the same transition or commit is idempotent; conflicting replay is rejected.

Execution checkpoints are non-authoritative optimizations. Only `CertifiedEpoch` is a recovery boundary.

Cross-node transfer uses bounded persistent outbox/inbox snapshots. A contact window moves an immutable message to the receiver, syncs receiver state, and only then marks the sender entry delivered. Duplicate idempotency keys are no-ops; an older lease generation is rejected. Custody release is a separate transition that requires both receiver persistence and a durable digest/generation-bound receipt.

Scheduling consumes a validated, unexpired external `ContactPlan`. It emits decisions and resource estimates but has no authority to certify or commit. Executor and witness placement respect current `ResourceEnvelope`; a witness must use a different declared fault domain and have a feasible input path before the deadline.
