# Rust crates in nickeling

## nickel-k8s

Validates Nickel configuration and renders Kubernetes or k3s manifests. Use the checked configuration as the input to rendering.

Library target `nickel_k8s`. Executable `nickel-k8s` (features `cli`). [Manifest](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-k8s/Cargo.toml) · [Library source](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-k8s/src/lib.rs) · [Command source](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-k8s/src/main.rs) · [User guide](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-k8s/README.md)

## nickel-plane

Coordinates Kubernetes and OpenTofu units described in Nickel. Configure the backend for each unit in the deployment.

Library target `nickel_plane`. Executable `nickel-plane` (features `cli`). [Manifest](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-plane/Cargo.toml) · [Library source](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-plane/src/lib.rs) · [Command source](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-plane/src/main.rs) · [User guide](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-plane/README.md)

## nickel-tf

Compiles Nickel configuration into OpenTofu JSON using frozen provider schemas. Supply the matching schema bundle when rendering.

Library target `nickel_tf`. Executable `nickel-tf` (features `cli`). [Manifest](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-tf/Cargo.toml) · [Library source](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-tf/src/lib.rs) · [Command source](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-tf/src/main.rs) · [User guide](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-tf/README.md)

## nickel-util

Provides bounded file access, JSON handling and confined Nickel evaluation shared by the Nickel deployment tools.

Library target `nickel_util`. [Manifest](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-util/Cargo.toml) · [Library source](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-util/src/lib.rs) · [User guide](https://github.com/f1b0-gh/nickeling/blob/fe1d96468d690cb372b8ff013f2b16dac9338d1b/crates/nickel-util/README.md)
