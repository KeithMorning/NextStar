# ADR-002: WAL and double-manifest epoch commit

## Status

Accepted

## Context

Certified progress must survive torn writes and restart without exposing partial state.

## Decision

Append a checksummed WAL intent, sync it, write and sync a new immutable sequence-numbered manifest, then advance alternating checksummed pointer slots. Recovery chooses the newest pointer/manifest pair that verifies and can fall back to the previous pair after a torn write. Epoch objects are immutable.

## Fault-model impact

Detects a single corrupt record/slot under H1; simultaneous corruption of the trusted base is outside H1.

## Safety/liveness impact

Recovery chooses only a complete verified manifest. An unfinished intent is not authoritative.

## Resource impact

Immutable manifests, two pointer slots, and extra sync/write amplification.

## Alternatives

In-place manifest mutation was rejected. SQLite WAL remains a future implementation option.

## Verification

Boundary crash tests and bit-flip tests cover every phase.
