# Fault Injection Matrix

| Fault | Injection point | Expected observation | Automated |
|---|---|---|---|
| input bit flip | immutable object read | digest mismatch | yes |
| candidate bit flip | after execute, before validate | replay disagreement; no commit | yes |
| manifest bit flip | recovery | checksum failure/fallback | yes |
| WAL corruption | recovery | corrupt record rejected | yes |
| stale attempt | commit eligibility | generation rejection | yes |
| parent mismatch | commit | conflict rejection | yes |
| crash before WAL | commit boundary | old epoch | yes |
| crash after WAL sync | commit boundary | old or recoverable new intent; never partial | yes |
| crash after manifest write | commit boundary | old epoch until pointer switch | yes |
| crash after pointer switch | commit boundary | complete new epoch | yes |
| worker hang | execute | deadline kill; attempt fails | yes, real child process |
| custody duplicate offer/accept/receipt | transport | idempotent durable state | yes |
| reordered old attempt | inbox | stale generation rejected | yes |
| sender/receiver restart | transport | replay-safe delivery | yes |
| latest transport/custody snapshot corruption | recovery | fall back and safely replay | yes |
| plan expired/version mismatch | planning | plan rejected | yes |
| H1 exceeded in one fault domain | campaign control | certification explicitly stopped | yes |
