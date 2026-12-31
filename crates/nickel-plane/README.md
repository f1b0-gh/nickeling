# nickel-plane

An experimental controller for Kubernetes and OpenTofu units described in Nickel.

nickel-plane maps instances to explicit targets, orders their dependencies and
keeps durable operation state. It uses nickel-k8s and nickel-tf through optional
adapters. Both compilers remain usable without the controller.

[Controller guide](https://github.com/f1b0-gh/nickeling/blob/v0.1.2/crates/nickel-plane/GUIDE.md) · [Examples](https://github.com/f1b0-gh/nickeling/tree/v0.1.2/crates/nickel-plane/examples) ·
[Containers](https://github.com/f1b0-gh/nickeling/blob/v0.1.2/crates/nickel-plane/containers/README.md) · [Development](https://github.com/f1b0-gh/nickeling/blob/v0.1.2/docs/development.md)

**Upgrade from 0.1.0 before managing infrastructure.** That version can kill
a running OpenTofu apply without an interrupt, leaving incomplete state or a
stale lock. It can also interpret an upstream output as an OpenTofu expression.
Review the [upgrade notes](https://github.com/f1b0-gh/nickeling/blob/v0.1.2/docs/releases.md#upgrading-to-012)
before restarting the controller.

## Install

To install the 0.1.2 release from crates.io, run the following command.

```sh
cargo install --registry crates-io nickel-plane --version '=0.1.2' --locked
```

The executable needs matching trusted Nickel/Nix resources; see
[resource installation](https://github.com/f1b0-gh/nickeling/blob/v0.1.2/docs/development.md#cli-installation-and-resources).
The commands below use a source checkout.

## Build

From the workspace root:

```sh
cargo build -p nickel-plane --locked
cargo run -p nickel-plane --locked -- --help
# OpenTofu only:
cargo build -p nickel-plane --locked --no-default-features --features cli,opentofu
# Library only, without Clap or adapters:
cargo build -p nickel-plane --locked --no-default-features --lib
```

An instance declares its units, targets, dependencies, outputs and management
policy. The target catalog supplies identities and tool paths; credentials stay
in separate private files. Follow the [local setup](https://github.com/f1b0-gh/nickeling/blob/v0.1.2/crates/nickel-plane/GUIDE.md#build-and-local-use)
for a complete example that prepares a schema, instance and catalog, then checks
and renders a local unit without applying infrastructure. An installed CLI still
needs its matching [resource directories](https://github.com/f1b0-gh/nickeling/blob/v0.1.2/README.md#installation-and-resources).

## Workflow

| Step | Effect |
| --- | --- |
| `check`, `render`, `lock` | Confined compilation and validation |
| `plan` | Observe targets and record proposed operations |
| `apply --plan OPERATION` | Execute a specific operation, refusing it if stale |
| `reconcile --once` / `serve` | Converge according to the instance's explicit policy |
| `status` | Read public status |
| `remove` | Stop managing resources; retain them by default |

The defaults are `observe` and `retain`. Deletion and replacement require the
corresponding permissions. Interrupted operations remain recorded for recovery;
existing state is never adopted implicitly.

## Deployment and limits

The [Nix container recipes](https://github.com/f1b0-gh/nickeling/blob/v0.1.2/crates/nickel-plane/containers/README.md) package the controller for
systemd-nspawn or rootless Podman/Quadlet. They produce service containers with
the selected engines and resources. The `deploy/Containerfile` template is
another option and requires you to select pinned base images explicitly.

The 0.1.2 Kubernetes template requires a protected scheduling label.
[Enroll the nodes](https://github.com/f1b0-gh/nickeling/blob/v0.1.2/crates/nickel-plane/deploy/SECCOMP.md)
before rollout. The provisioning hook and
[image build](https://github.com/f1b0-gh/nickeling/blob/v0.1.2/docs/kubernetes-testing.md#controller-deployment-test)
use the full source checkout.

Tests cover fixtures, pinned native tools and a real Kubernetes API in kind.
They do not qualify a production cluster, a Proxmox VM or distributed leader election. The composition model draws on
Crossplane, but this controller does not implement its APIs, providers or packages.

[Published source](https://github.com/f1b0-gh/nickeling/tree/v0.1.2/crates/nickel-plane) · [0.1.2 archive checksum](https://crates.io/api/v1/crates/nickel-plane/0.1.2)

[Architecture](ARCHITECTURE.md)
