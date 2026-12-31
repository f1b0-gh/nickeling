# Manifest generation

A deployment needs Kubernetes resources consistent with the evaluated Nickel configuration. The compiler checks the resulting model and emits the manifests for the selected target.

## State and failures

The caller supplies configuration and controls deployment. Invalid configuration stops compilation before the generated resources can be used.

[Implementation](src/lib.rs) · [Package manifest](Cargo.toml)
