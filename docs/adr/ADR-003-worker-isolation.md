# ADR-003: Candidate-first process-isolated workers

## Status

Accepted

## Context

C++/accelerator failures must not mutate authoritative state or certification metadata.

## Decision

Production workers run as child processes with read-only authoritative input and a private generation-bound candidate arena. Portable tests use a constrained in-process reference backend only to prove transaction semantics.

## Fault-model impact

Process separation creates an independent address-space boundary but is not itself a semantic validator.

## Safety/liveness impact

Crash/hang can fail or expire an attempt without corrupting committed state.

## Resource impact

Adds process startup, mapping, and replay overhead.

## Alternatives

In-process `cxx` alone was rejected for high-risk workers.

## Verification

Linux M1 requires guard-page, sealing, kill, hang, and stale-arena tests.

