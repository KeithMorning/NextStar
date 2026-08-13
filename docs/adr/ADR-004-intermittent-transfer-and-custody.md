# ADR-004: Persistent intermittent transfer and custody

## Status

Accepted

## Context

Links disappear and messages may be lost, duplicated, reordered, or replayed after restart. Sending bytes cannot transfer minimum-replica responsibility.

## Decision

Each node owns bounded durable inbox/outbox state stored in alternating checksummed snapshots. Messages bind object digest, attempt, lease generation, expiry, destination, and idempotency key. Sender completion follows receiver durable persistence. Custody release is allowed only after a durable receiver receipt with matching digest, generation, and identity.

## Fault-model impact

Duplicate/reordered delivery and one corrupted latest snapshot are tolerated under H1. Simultaneous corruption of both snapshot slots remains outside the minimum trusted metadata assumption.

## Safety/liveness impact

Old generations cannot overwrite newer inbox state. Snapshot fallback may replay a transfer, but idempotency preserves safety. Bounded queues can reject work explicitly rather than exhaust storage.

## Resource impact

Durability adds snapshot writes and transfer amplification. Plans report bandwidth, storage, compute, and energy estimates.

## Alternatives

Volatile queues, send-complete custody, and a permanently online global broker were rejected.

## Verification

Tests cover duplicates, reorder, expiry, stale generations, sender/receiver restart, pre-receipt release, snapshot corruption, partitions, and node loss after receipt.
