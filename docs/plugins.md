# Runtime plugin development

NextStar plugins are versioned executable packages, not in-process dynamic libraries. A package contains `plugin.json` and the digest-bound executable named by that manifest. Requests and responses are one JSON document over stdin/stdout using protocol v1. Logs belong on stderr.

Supported kinds are `worker`, `validator`, `platform`, `transport`, `contact-plan`, `scheduler`, and `object-store`. Capabilities are allow-listed by kind. There is deliberately no capability for writing the journal/certified manifest, certifying an epoch, or releasing custody.

## Development workflow

Build the tools and sample plugin:

```powershell
cargo build -p sc-plugin-host --bins
```

Package, install, inspect, and call it:

```powershell
target\debug\sc-pluginctl.exe pack worker dev.echo-worker 1.0.0 target\debug\sc-test-plugin.exe .sc-plugins\packages\echo-worker
target\debug\sc-pluginctl.exe install .sc-plugins\packages\echo-worker .sc-plugins\installed
target\debug\sc-pluginctl.exe list .sc-plugins\installed
target\debug\sc-pluginctl.exe doctor .sc-plugins\installed
target\debug\sc-pluginctl.exe invoke .sc-plugins\installed dev.echo-worker 1.0.0 execute 1000 '{"input":"hello"}'
```

`pack` calculates the executable digest and creates a development-only manifest. `install` is idempotent for the identical package. `doctor` revalidates every manifest and executable digest. `invoke` enforces the manifest timeout and output limits and kills a hung child.

## Protocol constraints

- manifest and protocol schema versions must match;
- plugin identifiers and versions use bounded portable characters;
- executable paths must be relative and cannot traverse outside the package;
- package executables cannot be symbolic links;
- stdout is protocol-only and bounded; diagnostics go to stderr or the structured response;
- every request binds request ID, plugin ID, operation, and deadline;
- every response must echo request ID/plugin ID/protocol version;
- plugins return proposals or observations only; the trusted runtime revalidates all schemas, digests, generations, evidence, contact plans, and resource envelopes.

Production deployment should set `development_only` to false only after adding mission trust policy/signature verification and platform sandbox configuration. A digest detects modification but does not establish publisher identity or semantic correctness.

## Ready-to-use simulators

The development workspace provides six deterministic test plugins:

```powershell
.\scripts\Install-DevPlugins.ps1
.\scripts\Test-DevPlugins.ps1
```

The installed development version is `1.1.0-dev-<binary-digest-prefix>`, so a rebuilt binary is installed alongside earlier immutable builds instead of overwriting one in place. The IDs are `dev.sim-worker`, `dev.sim-validator`, `dev.sim-platform`, `dev.sim-contact`, `dev.sim-transport`, and `dev.sim-scheduler`. The worker supports normal, bit-flip, crash, and timeout behavior. Other plugins provide deterministic tightening/emergency, expired/low-capacity contact plans, duplicate/drop/reorder transport, replay validation, and placement proposals.

`sc-plugin-adapters` exposes typed adapters for all six interfaces. Plugin results remain untrusted: the adapters revalidate evidence bindings, contact plans, transport actions, resource estimates, deadlines, contact paths, and fault-domain-independent witness placement before the trusted runtime uses a proposal. See [plugin-test-matrix.md](plugin-test-matrix.md) for the complete profile and expected-result matrix.
