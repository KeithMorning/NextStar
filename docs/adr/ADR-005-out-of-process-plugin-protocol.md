# ADR-005: Out-of-process runtime plugins

## Status

Accepted

## Context

Development and hardware integration require replaceable workers, validators, platform simulators, transports, contact-plan sources, object stores, and scheduling policies without enlarging the trusted process or granting commit authority.

## Decision

Plugins are digest-bound executable packages with a versioned JSON stdin/stdout protocol and kind-specific allow-listed capabilities. The host verifies packages at install/load, bounds execution time and output, and treats all responses as untrusted proposals. Plugins cannot write the journal/certified manifest, certify epochs, or release custody.

## Fault-model impact

Each plugin runs in a separate process/address space. This isolates crash/hang but does not by itself establish software-version or hardware fault-domain independence.

## Safety/liveness impact

Malformed, mismatched, oversized, timed-out, or tampered plugins fail closed. A failed optional provider can be replaced; authoritative state remains unchanged.

## Resource impact

Adds process startup, JSON encoding, package storage, and duplicate validation cost.

## Alternatives

In-process Rust/C ABI dynamic libraries were rejected for untrusted and C++ integrations because memory corruption or ABI faults could enter the trusted supervisor.

## Verification

Tests cover capability escalation, path traversal, installation idempotency, digest tampering, request/response binding, real process invocation, bounded output plumbing, and timeout termination.
