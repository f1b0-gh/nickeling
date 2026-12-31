# Infrastructure units

A deployment can depend on both Kubernetes resources and OpenTofu outputs. The coordinator reads the unit descriptions and their dependencies to select the work for each backend.

## State and failures

The selected backend owns the effects of each operation. Inspect the stored state after a failure before attempting dependent units.

[Implementation](src/lib.rs) · [Package manifest](Cargo.toml)
