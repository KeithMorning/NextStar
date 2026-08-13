# ADR-001: Compute-payload safety boundary

## Status

Accepted

## Context

Business scheduling must not become a flight-control dependency.

## Decision

The runtime accepts only resource/time/health/link authorization and reset/stop controls from the platform. Workers never receive flight-control authority.

## Fault-model impact

Compute failure remains inside the payload fault domain.

## Safety/liveness impact

The platform envelope always wins; computation may stop.

## Resource impact

Requires a narrow adapter and watchdog path.

## Alternatives

A shared constellation/flight leader was rejected.

## Verification

Envelope deadline and process-isolation tests are required before hardware integration.

