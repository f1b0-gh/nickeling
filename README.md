# Nickeling

A configuration error can reach several environments before anyone sees the generated deployment. Nickeling lets infrastructure tools evaluate [Nickel](https://nickel-lang.org/) configurations under explicit limits and inspect the resulting Kubernetes and OpenTofu inputs.

**Controller safety notice.** Avoid running `nickel-plane` 0.1.0 in managed
mode. It can send SIGKILL to OpenTofu on an apply timeout or excessive
output, leaving incomplete state or a stale lock. It can also interpret an
upstream output as an OpenTofu expression. Upgrade to 0.1.2 and review the
[upgrade notes and known issues](docs/releases.md#upgrading-to-012).

[Architecture](ARCHITECTURE.md)

Use `nickel-util` to build tools that load, snapshot and evaluate configuration
under explicit resource limits. Use the independent Kubernetes and OpenTofu
compilers to turn checked configuration into manifests, or coordinate execution
with the experimental `nickel-plane` controller. Nix recipes package the controller
and its engines as service containers.

Nickel defines configuration, Rust provides the tools, and Nix supplies pinned
engines and build recipes.

## Why Nickel?

Infrastructure configuration often starts as a few YAML files. As environments
and services multiply, copied manifests and layers of patches make it harder to
see what is shared, what differs and whether a change is valid.

[Nickel](https://nickel-lang.org/) makes configuration programmable:

- **Reuse with functions.** Define service settings, infrastructure resources or
  image build profiles once, then pass parameters for each variant instead of
  copying configuration.
- **Compose small pieces.** Combine shared configuration, reusable libraries and
  application-specific settings into a complete configuration.
- **Catch mistakes with contracts.** Check parameters and resource shapes before
  rendering. Nickeling supplies pinned Kubernetes contracts and OpenTofu provider
  schemas so validation covers the target configuration as well as your inputs.

The included compilers emit ordinary Kubernetes manifests or OpenTofu JSON,
usable by existing tools. The same approach can provide checked inputs for your
own build tooling. Nickel defines the configuration; consumers decide how to
render it, build artifacts or execute changes.

## Choose a component

| To… | Use… | Result |
| --- | --- | --- |
| Build configuration tooling | [nickel-util](crates/nickel-util/README.md) | Bounded files, snapshots, JSON, processes and confined evaluation |
| Generate Kubernetes/k3s manifests | [nickel-k8s](crates/nickel-k8s/README.md) | A validated JSON `List` |
| Generate OpenTofu configuration | [nickel-tf](crates/nickel-tf/README.md) | `.tf.json` checked against frozen provider schemas |
| Coordinate execution and dependencies | [nickel-plane](crates/nickel-plane/README.md) | Plans, reconciliation and durable operation state |
| Package the controller as a service | [Container recipes](crates/nickel-plane/containers/README.md) | systemd-nspawn rootfs, Podman images and Quadlet units |

Both compilers work on their own. `nickel-plane` uses them through optional
adapters; neither compiler depends on the controller.

## Reuse nickel-util

`nickel-util` is a library for configuration tool authors. It provides bounded
file reads and safe publication, source snapshots and fingerprints, JSON
structural checks, bounded subprocess I/O and confined Nickel evaluation. These
primitives help make inputs reproducible and enforce limits before consuming or
publishing data.

Use it for application configuration, build profiles or other domain-specific
tools: it has no Kubernetes or OpenTofu dependency and no CLI. File and JSON
utilities can be used without running Nickel. Your tool owns its configuration
model and execution policy; the library supplies the shared input-handling and
evaluation machinery. See the [library guide](crates/nickel-util/README.md).

Add the library to your `Cargo.toml`.

```toml
[dependencies]
nickel-util = { git = "https://github.com/f1b0-gh/nickeling.git", rev = "51c55e790b2aa3733e3b4e3ec16684b0d5a0c503" }
```

This pins [the 0.1.2 source](https://github.com/f1b0-gh/nickeling/tree/v0.1.2/crates/nickel-util).
The previous [0.1.1 API reference](https://docs.rs/nickel-util/0.1.1/nickel_util/) is available on docs.rs.

## Container builds

The included [container recipes](crates/nickel-plane/containers/README.md) combine
a checked Nickel profile with pinned Nix packages to assemble a controller
rootfs, including systemd, the selected engines and their resources. Build it
for systemd-nspawn or package it as a Podman image with Quadlet units. Both
OpenTofu-only and combined Kubernetes/OpenTofu variants are available; runtime
state and credentials are supplied separately.

The [Kubernetes controller image](docs/kubernetes-testing.md#controller-deployment-test)
uses a separate Nix target. Before applying the 0.1.2 Deployment, [enroll the
nodes](crates/nickel-plane/deploy/SECCOMP.md) to install the profile and set
its required scheduling label.

## Compose once, reuse with checked inputs

This function creates a ConfigMap from two string parameters. Nickel checks
the parameters before the compiler validates the resulting Kubernetes resource:

```nickel
let profiles = import "/libraries/nickel-k8s/profiles.ncl" in
let c = import "/libraries/nickel-k8s/composition.ncl" in
let settings = c.define {name | String, mode | String} (fun p => [{
    apiVersion = "v1", kind = "ConfigMap",
    metadata = {name = p.name, namespace = "demo"},
    data = {mode = p.mode},
}]) in
c.compose (profiles.v1_37.kubernetes {}) {
  app = settings {name = "settings", mode = "safe"},
}
```

Reuse `settings` with different names and values to compose more resources.
Try changing `mode` from `"safe"` to `true`. Nickel rejects the Boolean
before the compiler writes a manifest. A typo such as `"saef"` still passes
the string check. To catch it, restrict the contract to the allowed modes.

The complete example is
[`composed-configmap.ncl`](crates/nickel-k8s/examples/composed-configmap.ncl).
The `/libraries/` imports refer to libraries mounted by the confined evaluator.

The [release record](docs/releases.md) tracks source revisions and archive checksums.

## Installation and resources

Version **0.1.2** is available on Gitea. Use the matching
[resource files](https://github.com/f1b0-gh/nickeling/tree/v0.1.2/crates)
and check the [archive hashes](docs/releases.md#published-012-packages).
For a public installation, build from the release tag.

```sh
git clone --branch v0.1.2 --depth 1 https://github.com/f1b0-gh/nickeling.git
cd nickeling
```

The current crates target Linux; pinned engines and examples target x86_64 Linux.
Building requires stable Rust and a C compiler. Evaluating Nickel also requires
Nix, Bubblewrap, `prlimit` and unprivileged user namespaces.

| Component | Install from the v0.1.2 checkout |
| --- | --- |
| [Kubernetes compiler](https://github.com/f1b0-gh/nickeling/tree/v0.1.2/crates/nickel-k8s) | `cargo install --path crates/nickel-k8s --locked` |
| [OpenTofu compiler](https://github.com/f1b0-gh/nickeling/tree/v0.1.2/crates/nickel-tf) | `cargo install --path crates/nickel-tf --locked` |
| [Controller with both adapters](https://github.com/f1b0-gh/nickeling/tree/v0.1.2/crates/nickel-plane) | `cargo install --path crates/nickel-plane --locked` |
| Kubernetes-only controller | `cargo install --path crates/nickel-plane --locked --no-default-features --features cli,kubernetes` |
| OpenTofu-only controller | `cargo install --path crates/nickel-plane --locked --no-default-features --features cli,opentofu` |

`nickel-util` is a library, so use it as a Rust dependency rather than with
`cargo install`. It has no dependency on the other Nickeling crates. Each
compiler depends on `nickel-util`; the controller includes only the compilers
for its enabled adapters. See the [standalone library example](crates/nickel-util/README.md#usage).

These commands install the selected executable. Keep the matching checkout or
extract the versioned crate archive for its `nickel/`, `flake.nix` and
`flake.lock` resources, and pass the crate directory as `--resources`.
The [resource installation guide](docs/development.md#cli-installation-and-resources)
shows how to obtain these files without a source checkout. The OpenTofu compiler
also needs an explicitly prepared schema bundle. Resource directories contain trusted code; project configuration is
evaluated separately in confinement.

All four components can also be used as Rust libraries. Use the full
commit in the [library example](#reuse-nickel-util) for each dependency. Set
`default-features = false` for `nickel-k8s`, `nickel-tf` and `nickel-plane` to omit
their CLI dependencies. For `nickel-plane`,
select `features = ["kubernetes"]`, `features = ["opentofu"]`, or both; neither
adapter is included with default features disabled unless explicitly selected.
`nickel-util` has no feature flags or CLI dependencies.

The previous 0.1.1 API references cover [nickel-k8s](https://docs.rs/nickel-k8s/0.1.1/nickel_k8s/),
[nickel-tf](https://docs.rs/nickel-tf/0.1.1/nickel_tf/), and
[nickel-plane](https://docs.rs/nickel-plane/0.1.1/nickel_plane/).

See the [development guide](docs/development.md) for resource layout, source
pinning and native tool preparation.

## Try it

Start at the root of a source checkout with the
[Linux prerequisites](#installation-and-resources). Build the pinned Nickel
engine and render the example above. Nix and Cargo may download dependencies.
Rendering does not contact a cluster.

```sh
NICKELING_ROOT=$(pwd -P)
nix --extra-experimental-features 'nix-command flakes' build \
  path:./crates/nickel-k8s#nickel \
  --no-link --no-update-lock-file --no-write-lock-file
cargo run -p nickel-k8s --locked -- render \
  --config "$NICKELING_ROOT/crates/nickel-k8s/examples/composed-configmap.ncl" \
  --resources "$NICKELING_ROOT/crates/nickel-k8s"
```

Look in the JSON `List` for one `ConfigMap` named `settings` in the `demo`
namespace. Its `data.mode` is `"safe"`. The
[workflow test](crates/nickel-k8s/tests/workflow.rs) checks this manifest
and shows why a lock made before changing the value cannot be reused.

The [OpenTofu example](crates/nickel-tf/README.md) uses `terraform_data` and
needs neither a cloud account nor an external provider.

## From configuration to execution

`check`, `render` and `lock` validate inputs without running OpenTofu, providers
or project commands. Locks bind the result to the modules, contracts and recipes
used to produce it.

`nickel-plane` handles execution. Its `plan` command contacts targets and records
proposed operations; `apply` requires a specific operation and refuses stale
plans. By default, an instance only observes resources and retains them when
removed from management.

Version 0.1.2 supports Jobs and [Kubernetes and k3s 1.37 profiles](crates/nickel-k8s/GUIDE.md#supported-versions-and-resources).
The unversioned `profiles.kubernetes` and `profiles.k3s` functions are deprecated.
They still select the end-of-life 1.34 contracts for compatibility. CRDs and Secret
objects are rejected. OpenTofu compilation excludes modules and provisioners.
See each component's guide for supported inputs and execution limits.

## Development

All four crates and their resources are in this repository. Cargo writes to
`target/`, using at most two build jobs.

See the [test commands](docs/development.md), [documentation](docs/README.md)
and [development rules](AGENTS.md). Tests use fixtures and pinned engines;
they do not qualify a live cluster or Proxmox infrastructure.

For real Kubernetes API behavior, run `python3 scripts/test-kind.py` with a local
Docker daemon. The [kind testing guide](docs/kubernetes-testing.md) covers the
same disposable cluster driver used in CI, including pinned tools and cleanup.
This checks local API semantics; k3s, production operation and Scaleway need
separate qualification.

## Project status

Compare the [release notes](docs/releases.md) with the
[current guide](crates/nickel-plane/GUIDE.md) when using a source checkout.
Treat `nickel-plane` as experimental and test recovery with disposable resources
before entrusting it with state.

## Dependencies and security advisories

Updates follow the [dependency policy](docs/dependencies.md). A lockfile makes
versions reproducible; it does not establish that they are free of vulnerabilities.

## License

[Apache-2.0](LICENSE). Third-party contracts and schemas retain their licenses
and notices in their respective directories.

[Rust crate reference](docs/rust-crates.md)
