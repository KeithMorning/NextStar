# C++ Worker Contract

Workers receive read-only authoritative input and one private candidate-output capability. They must not receive journal, manifest, custody, or flight-control credentials. Exit success creates only a candidate. The Rust supervisor validates schema/length/generation, seals the arena, runs the declared semantic policy, and alone may commit.

The reference executable uses file arguments for portability. The production Linux adapter will pass read-only input and writable candidate `memfd` descriptors over a Unix socket, enforce guard pages/namespaces/seccomp/cgroups, and revoke writes before validation.

