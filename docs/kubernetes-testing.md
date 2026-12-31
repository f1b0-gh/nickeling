# Real Kubernetes API tests

From the repository root, with Python 3, Nix, Rust, Bubblewrap, `prlimit`,
unprivileged user namespaces and access to a local Docker daemon, run

```sh
python3 scripts/test-kind.py
```

For the same pinned Rust development shell used by CI:

```sh
nix --extra-experimental-features 'nix-command flakes' develop \
  --no-update-lock-file --no-write-lock-file path:./crates/nickel-plane \
  --command python3 scripts/test-kind.py
```

The shorter command uses the Rust toolchain already on your PATH; both commands
use the same pinned kind, kubectl and node image. Each run records tool versions.

The same command runs in the `Kubernetes API (kind)` CI job. It prepares kind
and kubectl plus the Nickel evaluator from the existing Nix lock and creates a uniquely named disposable
cluster. No global kind installation is needed. The node image is Kubernetes
1.37.0, matching the `v1_37` profiles, pinned by digest from the official
[kind 0.33.0 release](https://github.com/kubernetes-sigs/kind/releases/tag/v0.33.0).
The Docker image download is separate from compiler/evaluator execution.

The API is published only on loopback. The driver passes a private kubeconfig
explicitly and does not read or modify the user's Kubernetes context. Bootstrap
operations use kubectl inside the node image, matching the API version; the
host's pinned kubectl only reads the private kubeconfig locally. Tests use a
short-lived service-account token restricted to the dedicated namespace and
verify the server against its explicit CA. Credentials are never printed.

Rust integration tests exercise actual API field ownership, server-side apply,
drift and refusal behavior. They are ignored by ordinary `cargo test` because
they require this explicitly provisioned cluster. Use `--filter TEST_NAME` for a
focused run. These tests qualify local API behavior, not k3s, production
availability, external networking, or workload deployment readiness.

The Deployment test compiles the controller template under the 1.37 profile,
changes only its namespace to the fixture namespace and requests a strict
server-side dry run. It checks the admitted mounts and confirms the Deployment
was never persisted. This does not start a Pod or verify the runtime image,
mount permissions or credential rotation. Use the separate
[one-shot controller check](../crates/nickel-plane/deploy/SECCOMP.md)
to test the image and node policy before starting a service.

Compound-protocol fixtures use the actual Store/controller with real HTTP. They
cover full creation plus metadata-only initialization, subsequent SSA changes and
omissions, foreign ownership preservation, lost successful POST/PATCH responses,
Store reopening, explicit unknown-UID binding, copied-marker replacement UIDs,
creation races, stale concrete initializers and mixed deferred omissions.
Mutation attempts are counted before forwarding, including rejected requests;
binding asserts zero mutation attempts, including dry runs. Fault
injection discards an actual successful API response; it does not simulate API
field-manager semantics. Historical handoff fixtures remain separate.

Storage fixtures cover PVC requests/limits, regular and init-container ephemeral
storage, emptyDir limits, StatefulSet claim templates, and generic ephemeral
volume claim templates. Each fixture checks the server's canonical quantity
spelling and absence of false drift; a changed quantity must still report drift.
Storage and quantity fixtures create through the default durable Store/controller
protocol; a Deployment template update then uses ordinary server-side apply.
Separate historical fixtures exercise ownership handoff of legacy POST owners. Workloads have zero replicas, and claims explicitly use
no StorageClass. The unbound PVC remains NotReady. These tests do not resize PVCs,
update immutable StatefulSet claim templates, provision storage, or start Pods.
Their service account gains only namespaced PVC and StatefulSet access.

## Optional controller Deployment test

From a development checkout, supply a trusted controller image already loaded
into the local Docker daemon. Use an explicit local tag such as
`nickel-plane:kind-test`. The image must meet the
[template requirements](../crates/nickel-plane/GUIDE.md#examples-and-qualification)
and provide `nickel-plane` on its PATH for the read-only status check.
The checkout's test driver adds this option after the 0.1.1 release.

```sh
python3 scripts/test-kind.py --controller-image nickel-plane:kind-test
```

This runs the API suite and then starts the [rendered Deployment](../crates/nickel-plane/deploy/kubernetes.ncl)
with its normal `serve` arguments. The driver checks the loaded image ID,
prevents image pulls for both containers and installs the checked-in seccomp
profile only on its own disposable node. It creates a private PVC, a
short-lived token and a role limited to reading, watching, creating and
patching ConfigMaps in the disposable `demo` namespace. The token cannot
delete the test object or read Secrets.

The [fixture](../scripts/fixtures/serve.ncl) manages one ConfigMap.
After observing Applied and Ready, the driver changes the desired message
and restarts the Deployment to refresh the subPath mount. It expects a new
Pod UID and revision, the same PVC and ConfigMap UIDs, and the new message.
`result.json` records the image ID and both observations. The default CI
kind job runs without a controller image and skips this additional test.
A successful run covers the supplied image and kind storage driver only.

## Cleanup and evidence

The driver always attempts to remove its own cluster after success, failure or
interruption. It verifies the cluster label before deletion. Existing clusters
and images are preserved. An image first fetched by this run is removed only
when no container uses it, without forcing removal. No broad Docker prune runs.
Kubeconfig and token files are removed when the run finishes. Abrupt host loss or
SIGKILL cannot execute cleanup; the private result directory identifies the
unique cluster for an operator to inspect.

Evidence defaults to `.local/kind/<unique-name>/`; `--output NEW_DIRECTORY`
selects another private directory outside crate resource trees. Keep test source,
the recorded reproduction command, source fingerprints, result summary, PDF
report and relevant logs. A result records whether source files changed during
the run; repeat against stable inputs before treating it as final evidence. Raw cluster
logs remain private and are not uploaded by CI. Public CI output contains only
test outcomes and deliberately selected diagnostic facts, never kubeconfig,
tokens or private keys. Cargo uses at most two jobs, with build outputs outside
Nix source trees. The driver does not delete shared Cargo caches.
