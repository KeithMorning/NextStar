# Development plugin test matrix

| Plugin | Profiles/operations | Trusted-core expectation |
|---|---|---|
| `dev.sim-worker` | normal, bit flip, crash, hang | output remains a candidate; replay rejects corruption; host kills hang |
| `dev.sim-validator` | deterministic replay agree/disagree | evidence fields are rebound to request; failed evidence cannot certify |
| `dev.sim-platform` | nominal, tightened, emergency stop, correlated health | checkpoint/reduce/stop deadline wins; correlated candidate is quarantined |
| `dev.sim-contact` | normal, expired, low capacity, ended window | invalid/expired plan rejected; insufficient path prevents placement |
| `dev.sim-transport` | deliver, drop, duplicate, hold, reverse | durable queues retain/replay; inbox remains idempotent; stale generations rejected |
| `dev.sim-scheduler` | resource/contact-aware placement | proposal independently revalidated before use; no commit authority |

Install all plugins with `scripts\Install-DevPlugins.ps1`. Run the combined smoke and typed-adapter suite with `scripts\Test-DevPlugins.ps1`.

These plugins model software-visible behavior. They do not replace target-kernel, EDAC/ECC, IOMMU, watchdog, power-controller, radiation-equivalent, or hardware-in-the-loop tests.
