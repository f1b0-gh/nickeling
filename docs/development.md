# Developing Nickeling

Run commands from the repository root. Use Rust 1.101.0, a C compiler and at most
two Cargo jobs, as configured in `.cargo/config.toml`. The default `target/`
directory is outside the individual crates' Nix flake sources.

## Prepare native tools

Evaluation and native tests require Linux, Nix, Bubblewrap, `prlimit` and
unprivileged user namespaces. The pinned flakes target x86_64 Linux. Acquiring
the tools is an explicit step, separate from compilation and offline validation.

The development shells use Rustup with the same compiler as
`rust-toolchain.toml`. Before working offline, run
`rustup toolchain install 1.101.0 --profile minimal --component rustfmt,clippy`.

The Kubernetes TLS fixtures also require OpenSSL on `PATH` and permission to
bind loopback sockets. The pinned `nickel-plane` and `nickel-tf` default
development shells include OpenSSL; CI uses the latter shell. These tests launch
temporary local servers using synthetic test certificates and keys, and stop
them when the fixture exits. They never use host credentials or a live cluster.

```sh
nix --extra-experimental-features 'nix-command flakes' build \
  path:./crates/nickel-tf#nickel \
  path:./crates/nickel-tf#opentofu \
  path:./crates/nickel-tf#opentofu-local \
  --no-link --no-update-lock-file --no-write-lock-file
export NICKEL_BIN="$(nix --extra-experimental-features 'nix-command flakes' eval --raw --no-update-lock-file --no-write-lock-file path:./crates/nickel-tf#nickel.outPath)/bin/nickel"
export TOFU_BIN="$(nix --extra-experimental-features 'nix-command flakes' eval --raw --no-update-lock-file --no-write-lock-file path:./crates/nickel-tf#opentofu.outPath)/bin/tofu"
export TOFU_LOCAL_BIN="$(nix --extra-experimental-features 'nix-command flakes' eval --raw --no-update-lock-file --no-write-lock-file path:./crates/nickel-tf#opentofu-local.outPath)/bin/tofu"
```

## Required checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo check --workspace --lib --no-default-features --locked
cargo check -p nickel-plane --no-default-features --features cli,opentofu --locked
cargo check -p nickel-plane --no-default-features --features cli,kubernetes --locked
```

Select checks for the change and its concrete risks. Reuse evidence when its
relevant inputs are unchanged; do not repeat checks without a reason. Record
passes, failures, blocked checks and coverage gaps. A confinement failure must
remain a refusal; do not weaken the sandbox to make a test pass.

OpenTofu tests use disposable local state and explicitly prepared providers.
Ordinary Kubernetes tests use fixtures. Run `python3 scripts/test-kind.py` to
exercise the real API in an owned disposable kind cluster; see the
[local and CI testing guide](kubernetes-testing.md) for prerequisites, evidence
and cleanup. These tests do not qualify k3s or production deployments. Container tests
have a separate [qualification procedure](../crates/nickel-plane/containers/GUIDE.md).
An unvalidated audit lead is not a confirmed vulnerability.

## Continuous integration

[GitHub Actions](../.github/workflows/ci.yml) runs the checks above on pushes to
`main`, pull requests and manual dispatch. It uses Ubuntu 22.04 x86_64, the
existing Nix-locked development shell and explicitly prepared native tools.
Cargo dependencies are fetched before offline validation; outputs stay under
`RUNNER_TEMP`, with at most two Cargo jobs and two test threads. Confinement
failures fail the job rather than disabling protection.

The workflow has read-only repository access and no publication or deployment
steps. Checkout and Nix installation actions are pinned to full commit IDs.
It covers local fixtures, including an OpenTofu HTTP state write followed by
a read outage and a controller restart. External providers and container VMs
require separate qualification. Automated advisory scanning and the
exact-version divergence baseline check are still outside CI.

The separate [Kubernetes API workflow](../.github/workflows/kind.yml) runs the
same kind driver as local development. Its `Kubernetes API (kind)` job checks
real API behavior using a digest-pinned Kubernetes 1.37 node image, with an
explicit private kubeconfig and automatic cleanup of the owned cluster.
It builds the [Kubernetes controller image](../crates/nickel-plane/containers/nix/kubernetes.nix)
from locked inputs and runs the [Deployment test](kubernetes-testing.md#controller-deployment-test)
including seccomp refusals, enrollment and recovery with a retained PVC.
External clusters and Scaleway remain outside the scope of this job.

## Release readiness

The four crates move together at version 0.1.2. See the [release record](releases.md)
for published versions. The kind suite exercises the real Kubernetes API.
Scaleway deployment requires separate qualification.

Before publishing, require the native and kind CI jobs to pass on the release
revision and verify the actual Cargo archives from a clean checkout:

```sh
cargo package --registry crates-io --workspace --all-features --locked
cargo publish --registry crates-io --workspace --dry-run --locked
```

Use the pinned development shell and the existing Cargo lockfile. Workspace
packaging builds the extracted archives with registry-style dependencies, so it
also checks that local sibling paths are not required to compile the release.
CI runs archive verification after its source checks. A dry run does not upload.

Publish `nickel-util` first, then `nickel-k8s` and `nickel-tf`, and finally
`nickel-plane`; each dependent crate requires the preceding 0.1.2 packages to
be available in the registry. Record the source revision and archive hashes.
Public publishing requires a verified crates.io account. Keep all credentials
outside the repository and follow the [registry procedure](#cargo-registry-selection).

## CLI installation and resources

`cargo install --path crates/nickel-k8s --locked` installs the executable, not
its runtime resources. The same distinction applies to `nickel-tf` and
`nickel-plane`. Keep the matching source checkout or explicitly package these
resources from a recorded source revision:

| CLI input | Source contents |
| --- | --- |
| `--resources` | That crate's `nickel/`, `flake.nix` and `flake.lock` |
| `nickel-tf --bundle` | A frozen schema bundle produced by `import-schema` |
| `nickel-plane --tf-resources` | The `nickel-tf` resource directory |
| `nickel-plane --k8s-resources` | The `nickel-k8s` resource directory |
| `nickel-plane --schema NAME=PATH` | A frozen schema bundle for that name |

For 0.1.2 use the [tagged source](https://github.com/f1b0-gh/nickeling/tree/v0.1.2)
and the [installation commands](../README.md#installation-and-resources).
The Gitea archives include these resources, examples and license notices.
Until the sibling packages are indexed on crates.io, Gitea consumers need
the [staged sources](#cargo-registry-selection) to resolve those dependencies.

For a CLI already installed at version 0.1.1, obtain its matching resources
from crates.io and verify the [published checksum](releases.md#published-011-packages).

```sh
curl --fail --location https://crates.io/api/v1/crates/nickel-k8s/0.1.1/download \
  --output nickel-k8s-0.1.1.crate
echo "bdb4e3c87a33c98f840709fef87fbcf77045bf3bda58ff2c018c4c14dbb2e12d  nickel-k8s-0.1.1.crate" | sha256sum --check -
tar -xzf nickel-k8s-0.1.1.crate
K8S_RESOURCES="$(cd nickel-k8s-0.1.1 && pwd -P)"
# Pass --resources "$K8S_RESOURCES" to nickel-k8s.
```

Use the corresponding archive for `nickel-tf` or `nickel-plane`; the controller
also needs the compiler resources for each enabled adapter. Native tools still
need explicit preparation. Container builds use the full source checkout and
its workspace lockfile, rather than an isolated controller archive.

Pass normalized absolute resource paths without symlinks or `..` components.
These are trusted Nickel/Nix resources; project modules are staged separately
for confined evaluation. Keep schema bundles, catalogs and generated outputs
outside the directory containing the project's entry `.ncl` file.

Provider schemas, upstream contracts, notices and fixture locks are versioned
build and test inputs. Generated outputs, runtime state and private receipts
stay outside source control. Preserve Cargo and Nix locks; follow the
[dependency policy](dependencies.md) for changes.

## Rust consumers

Use the [pinned 0.1.2 dependency](../README.md#reuse-nickel-util) in a
consumer's manifest, substituting the desired crate name. The workspace uses versioned local paths between
its four crates; Cargo replaces those paths with registry dependencies when
packaging. To consume a source revision instead, select a full Git commit or
a versioned, verifiable source archive. An exact `=0.1.2` requirement alone does not identify
an unpublished source revision; an implicit sibling checkout is not portable.

The compilers and controller expose libraries. Set `default-features = false`
to omit Clap; enable the controller's `opentofu` or `kubernetes` adapter explicitly
when needed. `nickel-util` has no CLI feature or Clap dependency. Evaluation APIs
still need the native tools and resources above; JSON and file primitives do not
run Nickel.

## Experiment retention

Code is the primary retained asset. Before proposing cleanup of an experiment,
integrate or retain maintained source, unique changes, manifests, lockfiles and
irreplaceable inputs outside the proposed deletion.

Generated outputs, intermediates and raw results may be proposed for cleanup
when the retained code has both a usable reproduction recipe and a PDF report.
The recipe records commands, toolchain, dependency versions, configuration and
inputs. The report records findings and limitations and links to the code and
recipe. At handoff, identify all three paths and state which reproduction checks
ran. A PDF alone does not establish reproducibility; missing prerequisites need
a concrete follow-up rather than indefinite retention of all outputs.

Keep raw material only if it is irreplaceable, cannot be reproduced or is needed
for an explicit project obligation; record the reason. Current validation and
release evidence must still be retained as required. Routine build caches need
source and rebuild inputs, not a separate PDF. Eligibility never authorizes
deletion: preserve active work and follow the user's cleanup selection and
applicable deletion checks.

Before independent distribution, replace absolute local paths and implicit
sibling checkouts with explicit, versioned acquisition or packaging. Record any
remaining cross-project dependency and its portability work. Do not silently
change dependency sources or claim an independent checkout was verified without
running that check.

## Cargo registry selection

Maintainers release to Gitea first. The workspace leaves Cargo's registry
default alone. Public dependencies resolve from crates.io. The manifests
permit publication to the `gitea` and `crates-io` aliases.

For release commands, create a private Cargo configuration in the ignored
`.local/gitea.toml` file. Replace the example host and owner with the
maintainer-supplied sparse index URL, keeping the trailing slash.

```toml
[registry]
default = "gitea"

[registries.gitea]
index = "sparse+https://git.example.org/api/packages/OWNER/cargo/"
credential-provider = ["cargo:token"]
```

Supply `CARGO_REGISTRIES_GITEA_TOKEN` as `Bearer <token>` through a secret
store. Use separate reader and publisher credentials. Check the destination
explicitly, then remove `--dry-run` only for an authorized release.

Cargo still resolves the versioned dependencies between these crates from
crates.io when publishing to Gitea. Before the new versions are public, stage
a private [local registry](https://doc.rust-lang.org/cargo/reference/source-replacement.html#local-registry-sources)
with the locked third-party archives and their original index entries. Include
the four archives and index entries generated by the clean crates.io workspace
packaging check (`$CARGO_TARGET_DIR/package/tmp-registry` in the pinned shell).
Keep the snapshot outside the build directory. Check each checksum against
the lockfile or the candidate archive. Use this extra configuration only
during Gitea publication.

```toml
# .local/staged-sources.toml
[source.crates-io]
replace-with = "staged"

[source.staged]
local-registry = ".local/staged-registry"
```

```sh
cargo --config .local/gitea.toml --config .local/staged-sources.toml \
  publish --registry gitea --workspace --dry-run --locked
```

Compare all four compressed archives with the public candidates before
uploading. Stop on any difference. Keep the public dependency sources in the
manifests. Gitea consumers need the staged sources until crates.io indexes
the dependencies.

After verifying the Gitea release, publish the selected version from that
same commit to crates.io only by explicit decision, using
`cargo publish -p PACKAGE --registry crates-io --locked`.
