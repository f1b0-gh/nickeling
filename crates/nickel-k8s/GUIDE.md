# nickel-k8s

Compose Kubernetes application manifests in Nickel, validate them against pinned
upstream contracts, and render or lock them with a small Rust CLI. The k3s
profile lives in this package and shares the same application modules.

This first version operates on public configuration for an existing cluster.
It does not install Kubernetes, apply resources, manage nodes or upgrade hosts.

For new configurations, use `profiles.v1_37.kubernetes` or
`profiles.v1_37.k3s`. These profiles and the Job contract require
nickel-k8s 0.1.1 or later and matching resources. The published 0.1.0 packages only cover
the original nine resource kinds on 1.34.

## Build and use

Run from the workspace root on x86_64 Linux, with Nix, Bubblewrap, `prlimit`
and unprivileged user namespaces. Prepare the pinned evaluator explicitly;
`check`, `render` and `lock` do not acquire dependencies.

```sh
NICKELING_ROOT=$(pwd -P)
nix --extra-experimental-features 'nix-command flakes' build \
  path:./crates/nickel-k8s#nickel \
  --no-link --no-update-lock-file --no-write-lock-file
K8S_RESOURCES="$NICKELING_ROOT/crates/nickel-k8s"
K8S_OUTPUT=$(mktemp -d)

cargo run -p nickel-k8s --locked -- check \
  --config "$K8S_RESOURCES/examples/http-k3s.ncl" --resources "$K8S_RESOURCES"
cargo run -p nickel-k8s --locked -- lock \
  --config "$K8S_RESOURCES/examples/http-k3s.ncl" --resources "$K8S_RESOURCES" \
  --output "$K8S_OUTPUT/app.lock.json"
cargo run -p nickel-k8s --locked -- render \
  --config "$K8S_RESOURCES/examples/http-k3s.ncl" --resources "$K8S_RESOURCES" \
  --lock "$K8S_OUTPUT/app.lock.json" --output "$K8S_OUTPUT/app.json"
```

`render` emits a deterministic Kubernetes `List` in JSON, accepted by Kubernetes
tools and also valid YAML. Omit `--output` for stdout. Existing files require
explicit `--replace`; symlink destinations and symlink parents are refused.
Rendering without `--lock` validates current inputs; rendering with it rejects
configuration, imported module, contract, recipe or evaluator changes.

Rust callers use `nickel_k8s::{check, render, lock, Request}`. Set
`default-features = false` to use the library without Clap.

## Composition and profiles

`examples/configmap.ncl` shows ordinary resources;
`examples/composed-configmap.ncl` wraps one in a reusable function with checked
inputs. `examples/http-k3s.ncl`
uses `nickel/application.ncl` to compose a Deployment, Service, ConfigMap,
NetworkPolicy, optional Ingress and optional PersistentVolumeClaim. You can
append other supported raw resources to its returned array.

```nickel
let profiles = import "/libraries/nickel-k8s/profiles.ncl" in
let application = import "/libraries/nickel-k8s/application.ncl" in
let platform = profiles.v1_37.k3s { networkPolicy = true } in
{
  target = platform,
  resources = application platform {
    name = "api", namespace = "demo",
    image = "registry.example.com/api:reviewed-version", port = 8080,
    secrets = ["api-credentials"],
  },
}
```

The application module emits an initially denying NetworkPolicy; declare
`network.ingress` and `network.egress` explicitly to allow traffic. The HTTP
example permits the specified Traefik pods to reach port 8080 and permits DNS
to the specified CoreDNS pods. Check selectors against your actual cluster.
NetworkPolicy enforcement requires a functioning supporting controller/CNI.

Both `profiles.v1_37.kubernetes { ... }` and `profiles.v1_37.k3s { ... }` take explicit
capabilities: `ingressClass`, `storageClass`, and `networkPolicy`. Defaults are
null/null/false. Choosing k3s does not assume its optional packaged components
are enabled. Ingress and PVC resources must use the declared class, including
PVCs created by StatefulSet and ephemeral-volume claim templates.

Create the namespace and provision referenced Secrets independently. Examples
use documentation image references; select an approved image before deployment.
Secret resources are rejected; keep credential values out of Nickel, ConfigMaps,
locks and these public resource directories. `secrets` and `tlsSecret` are names
of existing Secrets. The local-path example does not provide replicated storage.

## Supported versions and resources

| Profile function | Kubernetes version | Schema version | k3s build |
|---|---|---|---|
| `profiles.v1_37.kubernetes` | 1.37.0 | 1.37.0 | — |
| `profiles.v1_37.k3s` | 1.37.0 | 1.37.0 | [v1.37.0+k3s1](https://github.com/k3s-io/k3s/releases/tag/v1.37.0%2Bk3s1) |
| `profiles.kubernetes` | 1.34.0 | 1.34.0 | — |
| `profiles.k3s` | 1.34.1 | 1.34.0 | v1.34.1+k3s1 |

Each row identifies an offline API contract. Choose a maintained patch release
for the cluster and check its admission rules and feature gates separately.
[Kubernetes 1.34 reached end of life on 27 October 2026](https://kubernetes.io/releases/1.34/).
**Deprecated in 0.1.1.** The unversioned `profiles.kubernetes` and
`profiles.k3s` functions retain their original 1.34 meaning for compatibility.
Use the explicit 1.37 functions for new work.

To change targets, select the new function explicitly and review the rendered
manifest before creating a new lock. Locks fingerprint the complete library.
To reproduce an earlier render, supply its original configuration directory
and matching resource tree. Changing the tree invalidates the old lock even
if the rendered objects match. The compiler rejects unknown combinations and
cannot validate a 1.37 target with a 1.34-only resource tree.

For example, the last 1.34-only resource tree with Jobs is available from
the [main revision before this change](https://github.com/f1b0-gh/nickeling/tree/6f17a46d682fee0efcf1ccfd5d0d73d8d1e298ab/crates/nickel-k8s).
From the repository root, extract it to a new directory without changing the
working tree. Keep the directory while using the old lock.

```sh
legacy=$(mktemp -d)
git archive 6f17a46d682fee0efcf1ccfd5d0d73d8d1e298ab crates/nickel-k8s |
  tar -x -C "$legacy"
cargo run -p nickel-k8s --locked -- render --resources "$legacy/crates/nickel-k8s" \
  --config "$ORIGINAL_CONFIG" --lock "$ORIGINAL_LOCK"
```

For the nine-kind release use the
[0.1.0 archive](https://crates.io/api/v1/crates/nickel-k8s/0.1.0/download).
Keep configuration imports and sibling modules unchanged in both cases.

The [1.37 provenance record](nickel/contracts/v1.37.0/provenance.json) pins
the ten strict JSON schemas, the generator and the resulting modules.
[Reproduction instructions](CONTRACTS.md) explain
how to compare generated contracts. The original 1.34 modules come from
[nickel-kubernetes](https://github.com/nickel-lang/nickel-kubernetes/tree/f3a310db82a408d7e1935b98f7ce103263df5035).
For k3s 1.34.1, [all ten schemas match 1.34.0 byte for byte](nickel/contracts/upstream/schema-equivalence.json).
The profile records `kubernetesVersion` and `schemaVersion` separately.

Supported kinds: Namespace, ConfigMap, Service, ServiceAccount,
PersistentVolumeClaim, Deployment, StatefulSet, Job, Ingress and NetworkPolicy.
For a one-shot Job, supply the pod template and let Kubernetes default the
completion settings. A parallel Job can set `completions`, `parallelism` and
`completionMode` in its own manifest. Submit the rendered Job with
`kubectl create -f`. The `nickel-plane` Kubernetes adapter handles the original
nine kinds.
Unknown kinds, CRDs (including HelmChart/HelmChartConfig), malformed identities,
duplicate resource identities and missing namespaces are rejected. Bundles are
limited to 256 resources. Additional Kubernetes admission constraints and
controller-specific behavior remain the API server's responsibility.

## Evaluation and verification

The CLI stages selected public resources before Nix evaluates its pinned
Nickel package. Project modules and named library modules are copied into
separate bounded, read-only sandbox mounts. Only staged modules are hashed;
network and ambient environment access are removed. Absolute `/libraries/...`
imports select the supplied library unambiguously. The resource directory is
explicitly trusted Nix/Nickel code, not a source of untrusted downloads.

Run the workspace checks and native tool preparation from the
[development guide](../../docs/development.md#required-checks).

Tests use the actual pinned evaluator and cover invalid resource fields,
capability mismatches, duplicate identities, transitive lock drift, stable
ordering and file publication. Offline validation does not establish that pods
run, ingress routes traffic, Secrets exist or storage is provisioned. Use an
explicit `kubectl apply --dry-run=server` against the intended cluster to check
its admission rules before a separate deployment decision.

See the [source provenance](../../docs/extraction.md).

## Reusable compositions

`nickel/composition.ncl` provides `define Input build` for typed Nickel functions
and `compose target {componentName = [resources...], ...}` to assemble named
components. The normal domain validation still checks every resource and rejects
duplicate Kubernetes identities. Choose `profiles.v1_37.k3s` or `profiles.v1_37.kubernetes`
explicitly; composition does not introduce a separate k3s resource model.

```nickel
let c = import "/libraries/nickel-k8s/composition.ncl" in
let profiles = import "/libraries/nickel-k8s/profiles.ncl" in
let settings = c.define {name | String} (fun p => [{
  apiVersion="v1", kind="ConfigMap",
  metadata={name=p.name, namespace="demo"}, data={mode="production"},
}]) in
c.compose (profiles.v1_37.kubernetes {}) {settings=settings {name="web"}}
```

Rust callers can use `check_value` for already evaluated JSON through the same
contracts and confined evaluator. Applying, ownership inventory, readiness and
bindings across units belong to [nickel-plane](../nickel-plane/README.md). This
package's existing compiler commands remain offline.
