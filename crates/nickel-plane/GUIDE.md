# nickel-plane

An experimental Rust controller for typed Nickel compositions. It coordinates
Kubernetes, OpenTofu and [opt-in edge units](#pull-based-edge-deployment),
preserving each backend's native state, ownership and readiness semantics.
Composition functions and named components
live in `nickel-k8s` and `nickel-tf`; neither compiler depends on this controller.
The design borrows composition, dependency and reconciliation concepts from
Crossplane. It does not implement Crossplane APIs, providers or packages.

The initial implementation has **local-fixture qualification**. Tests use the
actual pinned Nickel and OpenTofu, synthetic recovery backends, and a disposable
Kubernetes HTTP fixture. No live cluster or Proxmox VM has been qualified. The
Proxmox example is an offline schema/render/native-validation example.

This guide describes the development checkout. The
[0.1.1 release](https://github.com/f1b0-gh/nickeling/blob/v0.1.1/crates/nickel-plane/GUIDE.md)
includes the Kubernetes and OpenTofu adapters only. The
[published 0.1.0 guide](https://github.com/f1b0-gh/nickeling/blob/05cae8306879dc2f9ca699525de5e2904b32fd42/crates/nickel-plane/GUIDE.md)
covers the earlier binary. The separate apply timeout, binding protections,
backend restrictions and CA bundle handling are detailed in the
[upgrade notes](../../docs/releases.md#upgrading-to-011).

## Build and local use

Run these commands from the workspace root on x86_64 Linux, with Rust, a C
compiler, Nix, Bubblewrap and `prlimit`. Unprivileged user namespaces are required.
Use normalized absolute resource paths without symlinks or `..` components.

The local example uses OpenTofu's built-in `terraform_data`. Prepare the pinned
Nickel 1.18.0 and OpenTofu 1.13.2 engines, a schema bundle and a target catalog:

```sh
NICKELING_ROOT=$(pwd -P)
nix --extra-experimental-features 'nix-command flakes' build \
  path:./crates/nickel-plane#nickel path:./crates/nickel-plane#opentofu \
  --no-link --no-update-lock-file --no-write-lock-file
TOFU_BIN="$(nix --extra-experimental-features 'nix-command flakes' eval --raw \
  --no-update-lock-file --no-write-lock-file path:./crates/nickel-plane#opentofu.outPath)/bin/tofu"
PLANE_RESOURCES="$NICKELING_ROOT/crates/nickel-plane"
TF_RESOURCES="$NICKELING_ROOT/crates/nickel-tf"
PLANE_DEMO=$(mktemp -d)
mkdir "$PLANE_DEMO/instance"
cp "$PLANE_RESOURCES/examples/local/main.ncl" "$PLANE_DEMO/instance/main.ncl"

cargo run -p nickel-tf --locked -- import-schema \
  --schema "$TF_RESOURCES/examples/local/schema.json" \
  --selection "$TF_RESOURCES/examples/local/selection.json" \
  --output "$PLANE_DEMO/schema"
cat > "$PLANE_DEMO/targets.json" <<EOF
{"version":1,"targets":{"local":{"backend":"opentofu",
  "config":{"binary":"$TOFU_BIN","stack":"local-demo"}}}}
EOF

cargo run -p nickel-plane --locked -- check \
  --config "$PLANE_DEMO/instance/main.ncl" --resources "$PLANE_RESOURCES" \
  --targets "$PLANE_DEMO/targets.json" \
  --tf-resources "$TF_RESOURCES" --schema "local=$PLANE_DEMO/schema"
cargo run -p nickel-plane --locked -- render \
  --config "$PLANE_DEMO/instance/main.ncl" --resources "$PLANE_RESOURCES" \
  --targets "$PLANE_DEMO/targets.json" \
  --tf-resources "$TF_RESOURCES" --schema "local=$PLANE_DEMO/schema"
```

The result is a rendered unit template. No infrastructure is applied and no
controller store is created. The instance keeps its default observation policy.
The schema and catalog are outside `instance/`, whose contents become the
confined project module tree.

For execution, targets select exact binary paths; there is no ambient PATH
lookup. External providers require separately prepared schemas and native locks.
The flake's `opentofu-proxmox` package includes bpg/proxmox 0.118.0; a Nix provider
mirror supports native initialization without registry downloads.

The same input flags are used by `render`, `lock`, `plan`, `apply`, `reconcile`
and `serve`. `--k8s-resources` adds the Kubernetes compiler. Repeat
`--schema NAME=/absolute/bundle` for additional frozen provider selections.

| Command | Behavior |
|---|---|
| `check` | Confined offline compilation and domain validation |
| `render` | JSON unit templates and unresolved binding declarations |
| `lock` | Digest receipt to stdout; no configuration values |
| `--locked receipt.json` | Require compilation to match that receipt |
| `plan ... --store /private/store` | Observe and prepare changes; no apply |
| `apply ... --store ... --plan OPERATION` | Execute exactly one stored prepared operation |
| `reconcile ... --store ... --once` | One cycle under the instance's policy |
| `serve ... --store ... --interval-seconds 30` | Single-writer service with resynchronization |
| `status --store ... --instance ID` | Read public status while the service runs |
| `remove --store ... --instance ID --targets ...` | Persist removal and retain resources |
| `remove ... --delete` | Delete only when the stored instance policy permits it |

`plan` contacts targets and invokes OpenTofu/providers or Kubernetes dry-run
admission. It is an execution operation, not an offline compiler command.
Kubernetes dry-run webhooks may run. A Kubernetes preview is a set of
preconditioned operations, not an atomic transaction.

A plan returns operation IDs under `units.<id>.change`. Set `policy.mode` to
`"manage"` **before** planning if you intend to apply. An input revision, target,
artifact, native plan or remote precondition change invalidates that plan.
`apply` refuses stale operations; it does not substitute an unreviewed plan.
Removed units also receive saved deletion plans. Planning stops at the first
pending removed unit in reverse dependency order; after applying that operation,
plan again for the next unit. Independent removed units are serialized too.
Applying a live unit's plan never authorizes deletion of another unit.
`reconcile` with `mode="manage"` authorizes automatic convergence in advance.

## Instance and composition model

An instance has `apiVersion="nickel-plane/v1"`, a stable `id`, a composition
`{name,version}`, parameters, policy and a record of named units. Display names
are optional and have no effect on native resource identity. Keep instance and
unit IDs stable; renaming a unit creates a distinct unit and invokes removal policy
for the old one. Changing the instance ID starts a separate instance; explicitly
remove the old instance when appropriate. Explicit adoption and state migration are not implemented.

A unit declares `backend`, `target`, `configuration`, optional `outputs`,
`dependsOn`, and `bindings`; OpenTofu units also select a frozen `schema` name.
Use plain records for edge units. The other backends also provide constructors
in `nickel-plane/composition.ncl`. Domain
`composition.define Input build` validates inputs and returns a reusable Nickel
function. `composition.compose` combines named components. OpenTofu rejects
colliding block identities even when their values are equal; Kubernetes rejects
duplicate resource identities during domain validation.

Revision receipts cover transitive source modules, parameters, evaluator, flake
locks, trusted libraries, provider schemas/native locks and rendered templates.
Target execution identity is separately bound into every prepared operation.
Credentials are file references in the target catalog, outside public receipts.

Bindings patch an existing RFC 6901 JSON pointer in a unit's configuration.
They are revalidated by the receiving domain after resolution. For example:

```nickel
bindings = [{
  fromUnit = "infrastructure", output = "message",
  to = "/resources/0/data/message", condition = "applied",
}]
```

OpenTofu outputs use `/outputs/name`. Kubernetes outputs use paths such as
`/resources/Service/web/spec/clusterIP`. Declare the output name upstream with
`{pointer="...", sensitive=false}`. Missing outputs wait; cycles, unknown units,
unknown output declarations, absent destinations and overlapping patches fail.
Defaults gate on `ready`; use `applied` explicitly for infrastructure whose
application health cannot be observed. Dependencies require the current revision
and successful current observations; failed, retained or superseded outputs
cannot satisfy them. OpenTofu expressions within one stack remain symbolic.

The OpenTofu adapter treats bound values as data. It protects reserved
`__nickel_tf` records, including nested records, with a literal marker before
validation. Bind such values to arguments, for example `/output/example/value`.
Patching a marker's internals or supplying marker-shaped data at a block
boundary fails. Expressions authored in the receiving configuration retain
their ordinary meaning.

Sensitive outputs are omitted from public values and represented by protected
references. Plaintext cross-unit transfer of sensitive outputs is rejected. Mark Kubernetes output
selections sensitive when appropriate. Raw credentials must never be embedded
in instance parameters, configuration or ordinary outputs.

## Policy, ownership and recovery

Defaults: `mode="observe"`, `deletion="retain"`, `allowDelete=false`,
`allowReplace=false`. Manage mode permits create/update; destructive plans still
need the corresponding explicit flag. `deletion="delete"` also requires manage
mode and `allowDelete=true`. Removing a unit follows this removal policy.
Kubernetes object pruning inside a surviving unit requires `allowDelete`.
An OpenTofu replacement in either order counts once under `replacements`
and requires `allowReplace`. An additional standalone deletion requires
`allowDelete` too. Previously prepared changes keep their recorded summaries.
Prepare and review a new plan to use the new accounting.
A removed instance remains tombstoned even if the service sees its source again;
there is no automatic resurrection command. A new instance ID is a new identity.

The private 0700 store contains SQLite metadata/journal and per-unit native work
folders. One process holds its writer lease; a second writer fails. Read-only
status remains available. This is not a distributed controller. Keep the store
on a local filesystem supporting flock and SQLite locking; never share copied
stores between active controllers. Target stack bindings are unique in a store.

Operation intent is durable before external mutation. Restart observes native
state and recorded Kubernetes UIDs before preparing new work. Successful and
recovered inventory is durable before its operation is marked finished. Partial
success is recoverable; composition execution is not atomic. Deleted dependents
must finish before upstream resources are removed. Default retention performs
no delete, and completed removal is not replayed.

Status separates Rendered, Applied, Ready, Drifted and Failed. One-shot workflows
stop retrying after five failures for a revision. `serve` keeps retrying with
exponential delays starting at two seconds and capped at 300 seconds. Attempt
counts and retry deadlines survive service restarts; a retry runs on the first
eligible reconciliation cycle at or after its deadline. Explicit `--retry-failed`
resets attempt counts and deadlines once; new revisions reset them too. Persistent
ownership, policy or stale-plan conflicts may be checked again, but retries never
bypass those checks, authorize adoption, or substitute a new plan for an explicitly
approved operation.
SIGINT and SIGTERM stop at safe boundaries after the current bounded operation
finishes.
Watch events are coalesced with at least one second between service cycles.
A failed watch waits for the configured periodic resynchronization; it does not
trigger immediate recompilation. Quiet watches are polled at most four times a
second, subject to the existing request timeouts.
Never force-unlock unknown OpenTofu writers. Investigate stale native locks and
ownership conflicts before retrying.

Stop the controller before backup. Copy the **entire private store**, including
native states, operation plans and SQLite files, using protected storage. Restore
it as a unit with original permissions and no competing writer. Native remote
state needs its own consistent backup/versioning. Restoring only SQLite or only
native state can lose ownership information; do not repair that by auto-adoption.
Journal and saved plans are retained for diagnosis; monitor store size. Online
compaction/garbage collection and migration between state locations are deferred.

## Backends

### Pull-based edge deployment

The experimental `edge` adapter publishes a release assignment for an enrolled
deployment. This feature is available only in the edge development checkout.
It is disabled by default and excluded from 0.1.1. Build it with
`cargo build --locked -p nickel-plane --no-default-features --features cli,edge`.
The standard container profiles also leave it disabled.

Use a separate, pre-created directory with mode `0700` for each deployment.
Run the controller and management service under the same dedicated UID.
The owner is the only ordinary user who can traverse this directory.
A privileged process with permission to bypass file access checks can
also reach it. Treat the two services as one trust boundary. Either can
modify assignments and reports, and sharing a UID can also expose the
controller store to the management service. Keep the store in a separate
directory and restrict each service's mounts to what it needs. The private
target catalog pins the tenant, edge, deployment and absolute directory.

```json
{"version":1,"targets":{"site":{"backend":"edge","config":{
  "tenant":"tenant","edge":"edge","deployment":"service","directory":"/srv/assignments/service"
}}}}
```

Set the instance ID to `tenant` and the unit ID to `service` for this catalog.
The unit has the following shape. Replace both example identifiers with the
approved Git commit and OCI release digest.

```nickel
{
  backend = "edge", target = "site",
  configuration = {
    tenant = "tenant", edge = "edge", deployment = "service",
    commit = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    release = "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
  },
}
```

The caller must read the approved Git ref and verify the release signature and
artifacts before submitting the instance. In an Updatez deployment, its
controller performs those checks. `nickel-plane` checks the enrollment and
the format of the full lowercase Git ID (40 or 64 hex digits) and SHA-256
digest. It has no Git or registry credentials and cannot establish provenance.
Edge units support dependency gates. They reject bindings, outputs and deletion.

The defaults are observe and retain. In managed mode, the adapter writes
`edge-owner.json` and `assignment.json` under the management lock. Changing
the commit or release advances the generation. Restoring a missing assignment
reuses the journaled generation. A failed report leaves the assignment available
for the agent to retry.

The management service authenticates reports and writes `status.json` under
the same `.updatez-lock`. A ready report must repeat every assignment field,
including version and generation, and add `phase` set to `"ready"` and an
`observed` object with `health` set to `true` and `runningRelease` equal to the
assigned digest. Reports for previous assignments cannot establish readiness.
Preserve the assignment directory and the controller store together during
recovery. Replacing the directory invalidates outstanding plans.

### Kubernetes

An explicit Kubernetes CA file accepts a PEM bundle of up to 256 certificates
within 1 MiB. Only ASCII whitespace may separate PEM certificate blocks.
Remove comments, labels, keys and other text before using a distributed bundle.
During rotation, include the old and new roots, reconnect,
then remove the old root and reconnect again. Keep keys out of the bundle.
A changed bundle invalidates previous execution approval. The previous CA
proof file never supplies live trust.

For failed requests, the controller reports the HTTP status and recognized
Kubernetes Status reason and first cause categories when available. It
withholds server messages, custom reason strings, field paths and object names.
Set `"privateDiagnostics": true` in the Kubernetes target's `config` to
retain field paths from failed unit requests. It defaults to false. The latest
qualifying response replaces `kubernetes-diagnostics.json` in the unit's private
`work-*` directory. The file has mode 0600 and contains a format version, the
HTTP status and up to eight `details.causes[].field` strings of at most 512 bytes
each. Treat field names as sensitive. The file excludes messages and request
bodies. Public conditions never include these paths.

A watch has no unit workspace. Successful responses, missing field paths,
invalid or oversized Status objects and storage failures leave the previous
record in place. Check its modification time and private API audit logs before
attributing it to a particular failure. Disabling collection preserves existing
files. This setting does not change target identity or authorize execution.

Kubernetes targets require explicit HTTPS server, namespace and optional CA/
private bearer-token file. Connections capture trust and credentials together;
each request checks that their files still match. Changes require reconnection,
which the service performs on its next cycle. Redirects, ambient
proxies and credential exec plugins are disabled. HTTP requires an explicit
loopback-fixture opt-in. Initial execution covers the supported namespaced kinds;
cluster-scoped Namespace creation is deliberately unsupported. Rendering remains
available independently.

New unit state records a versioned target identity bound to server and namespace.
CA and bearer-token rotation preserve that identity and recorded object UIDs,
but invalidate prepared operations, including deletion plans. Plans bind the
actual connection snapshot, including the built-in root certificates when no
`caFile` is supplied. Reconnect, plan again and review a fresh operation after
rotation; an existing connection refuses changes to its files or target.

Older unit state contains only a fingerprint that includes the CA. It retains
that check until an explicit upgrade. Run `plan --upgrade-target-bindings` with
the usual runtime arguments before rotating: the controller records the stable
identity only after the old fingerprint matches exactly and observation succeeds.
The original fingerprint, owner, inventory and operation history remain intact.
Legacy prepared operations must be replanned. If the old target has exhausted
its retry budget, also pass `--retry-failed`.

If rotation already happened, set the target's optional `previousCaFile` to the
old CA file and use `--upgrade-target-bindings`. This file is bounded, read without
following symlinks, and used only to prove the historical fingerprint; it never
supplies TLS roots. The active `caFile` must still authenticate the live API.
A different server, namespace, incorrect old CA or unknown binding version is
refused. Without the exact old proof, an already-rotated legacy target requires
an explicit migration that is not implemented. Never delete or rewrite ownership
state to bypass this refusal. After upgrade, `previousCaFile` can be removed from
the target configuration on the next connection.

The proof field cannot represent a historical `caFile=null`. If a legacy target
used built-in roots, upgrade its binding before switching to an explicit CA file.
An already-changed legacy target in that situation cannot use this proof mechanism;
restore its original trust configuration for a verified upgrade, or wait for an
explicit migration facility. The controller does not guess the old trust mode.

New Kubernetes creation plans disclose `creates` and `fieldOwnershipTransfers`.
One approval authorizes a create-only sequence: POST the full reviewed object,
record its returned UID, then initialize that object's own field-manager entry
from Update to Apply. The metadata-only initializer uses UID, resourceVersion and
exact managed-fields tests. Its concrete patch is dry-run validated and saved
before execution. Foreign owners and workload fields remain unchanged. POST
refuses an existing object; SSA never uses force. Normal creation completes
without an additional configuration apply or approval.

A plan containing new objects defers existing-object updates and pruning. Its
public summary sets `deferredChanges`; after creation completes, review a fresh
plan for that work. Omission-only configuration changes remain pending across
interruptions and restarts. Applied and Ready stay false until deferred work is
completed.

Creation checkpoints are separate from the immutable approved plan. POST-issued
intent is saved before the request and never replayed. If a successful response
has durably recorded the UID, restart can continue only under the original
revision, execution snapshot and policy, using a saved concrete initializer if one has already been prepared. Otherwise,
it prepares that bounded initializer under the same authority. A changed concrete
continuation requires fresh review; it is never silently rebased. Read recovery
saves evidence before dependency or changed-authority checks permit another
mutation. Evidence from a successful response is committed even if cancellation
then blocks the next mutation; a cycle cancelled before recovery starts exits
without making recovery requests.

If the POST response was lost before recording its UID, matching labels and
operation annotations do not prove ownership: another writer can copy them.
Run `plan` and inspect `change.recoveryBindings` in its status output, including
the exact namespace, kind, name and candidate UID. Apply that exact plan with
`apply --plan OPERATION`. This binding-only approval makes no API mutations.
Then run `plan` again to review initialization of the now-known UID, or review
its deletion under the removal policy. `serve` and `--retry-failed` do not bypass
this second approval. A candidate changed after review invalidates the binding.

An absent uncertain POST remains unresolved. An explicit fresh plan can replace
its authority, while the old issued intent remains tracked for late responses.
Each unit permits one active source and sixteen superseded unresolved sources,
with at most 256 outstanding unknown identities. At this limit, further growing
replacement work refuses; approved deletion of known UIDs remains available.
Deletion attempts are recorded before execution and recovered by reads only
following interruption. A new approval is required for remaining UIDs. Unknown
creation intents remain accounted for through unit/instance removal and retention;
an empty inventory alone does not establish Deleted. A late candidate still
requires exact identity review.

Operation approvals are bounded to 16 MiB, progress to 4 MiB, and each ownership
entry to 256 KiB. Progress keeps at most one concrete initializer patch. The
store adds a recovery lookup index without rewriting existing ownership data.
Historical saved POST-only plans retain their historical interrupted recovery
semantics; the strict unknown-UID binding protocol applies to new compound plans.
Existing historical Update owners still require the separately reviewed ownership
transfer and fresh configuration plan. Ambiguous multiple own Update/Apply
histories remain refused; this change does not migrate those histories.

Pruning uses recorded inventory plus UID/resourceVersion delete preconditions.
Known workload kinds use observed generation and replica status; other supported
kinds have explicit existence/allocation checks. These checks are not a health
probe of the application. Deletion is asynchronous when Kubernetes finalizers
remain. Array observation is conservative about ordering and length.
Deployment completion requires the desired total, updated, ready and available
replica counts, including scale-to-zero. A current-generation `Progressing=False`
condition reports failed readiness without exposing the server's message.
Ownership remains observable, and a corrected configuration can still be applied.
Quantity drift comparison recognizes equivalent spellings such as `1000m` and
`1`, or `1024Mi` and `1Gi`, at these native fields:

- Deployment/StatefulSet CPU and memory requests/limits, including pod-level resources.
- Regular and init-container ephemeral-storage requests/limits in those workloads.
- PersistentVolumeClaim storage requests/limits, StatefulSet volumeClaimTemplates,
  and generic ephemeral volume claim templates within those workloads.
- Deployment/StatefulSet emptyDir volume sizeLimit.

Other strings retain exact comparison, and quantities beyond the bounded parser
remain conservative drift. Equivalent quantities do not authorize resizing or
make immutable fields mutable. Readiness and storage provisioning are separate
from drift; normalization of other schema fields is not generally covered.

A bounded watch on one known object per unit supplies scheduling hints. Expired
watches trigger coalesced observation; transport failures wait for periodic full
resynchronization, which covers remaining objects and missed events. The fixture does not certify
real API admission, managedFields/defaulting behavior or a particular CNI.

### OpenTofu execution

A routine observation runs `version`, `init`, `show -json` and
[`plan -detailed-exitcode`](https://opentofu.org/docs/v1.13/cli/commands/plan/).
Only preparation of a reviewable change writes a saved plan. A quiet
`serve` cycle waits 30 seconds by default between observations. Increase
`--interval-seconds` to reduce provider traffic. Watch events can trigger
earlier cycles.

| Target configuration | Default | Accepted values |
| --- | --- | --- |
| `timeoutSeconds` for each version, init, show and plan command | 120 seconds | 1–1,800 |
| `applyTimeoutSeconds` for each saved apply, including destroy | 3,600 seconds | 1–86,400 |

Set the apply timeout explicitly when upgrading if the previous shared
timeout was intentional. Rust callers constructing `OpenTofuTarget` set
`apply_timeout_seconds` too. Allow enough time for the slowest provider
operation. Each command captures up to 16 MiB per output stream.

If apply reaches its deadline or exceeds either stream limit, the controller
sends the engine one SIGINT and drains further output without saving it.
The engine has up to 300 more seconds to finish state and lock cleanup.
Remaining processes in the group are killed. The operation still fails and
needs observation, even if the engine exited successfully during that period.
Check native state, locks and the actual resources before retrying. Cleanup
can fail or leave partially created resources. Set service and container stop
timeouts to cover the full operation, cleanup and subsequent observation.

OpenTofu targets require an absolute pinned binary, stable stack name and optional
private JSON environment file (`{"PROVIDER_TOKEN":"..."}`). Ambient environment
and CLI configuration are cleared. Native state/plans may contain secrets and
remain in private work folders; public diagnostics omit provider response bodies.
Failures report the command phase and bounded process details (exit status,
termination signal, timeout or output limit). Recognized input/configuration
errors receive fixed category advice. Arbitrary provider messages are withheld:
JSON diagnostic summaries can contain secrets, so these summaries do not promise
free-text redaction.

To retain additional details explicitly, set `"privateDiagnostics": true` in the
OpenTofu target's `config` object in the existing `--targets` file. It defaults
to false and has no environment override. This setting does not affect target
identity or approve an operation. Failed commands then retain **potentially
sensitive, unredacted** data under the unit work directory's
`opentofu-diagnostics/`; the public failure reports only its generated filename.
No diagnostics are collected by offline check/render/lock, no additional provider
command is executed, and successful commands do not create logs.

The directory is private (0700), files are exclusively created with 0600, and
links or unsafe existing files are refused. Each unit retains at most 16 files
and 8 MiB total, with a 1 MiB file ceiling. Each artifact stores the last 256 KiB of
stderr and, for init/plan/apply, the last 256 KiB of JSON UI stdout, plus a header
of at most 4096 bytes. Version/show stdout is omitted because it can contain
complete state. The file starts with `NICKELING-OPENTOFU-DIAGNOSTICS 1`, then a
JSON header with retained stream lengths and truncation markers, then the raw
stdout and stderr bytes in that order. Timeouts/output limits mark incomplete
capture. Payload bytes may be non-UTF-8 or contain terminal escapes; these files
are private evidence, not safe public log attachments.

When storage is full or unavailable, the original operation failure remains
visible with a fixed diagnostic-storage notice. Files are never automatically
rotated, overwritten or deleted; partial writes also consume quota. Stop the
controller before archiving selected evidence to restore capacity. Disabling
the setting preserves existing files. Private artifacts are never included in
status JSON, database failure text or automatic CI uploads.

Provider-specific environment names, `TF_VAR_*` and HTTP backend credentials are
supported; process configuration/CLI override variables are rejected.

Local state is the default. Optional controller-owned `backendConfig` supports
HTTP with explicit lock/unlock addresses and S3 with `use_lockfile=true`.
The HTTP backend requires `address`, `lock_address` and `unlock_address`.
Optional fields are `update_method`, `lock_method`, `unlock_method`, `retry_max`,
`retry_wait_min` and `retry_wait_max`. The S3 backend requires `bucket`, `key`
and `use_lockfile=true`. It also accepts `region`, `workspace_key_prefix`,
`endpoints.s3`, `encrypt`, `use_path_style`, `skip_credentials_validation`,
`skip_metadata_api_check`, `skip_region_validation`, `skip_requesting_account_id`
and `skip_s3_checksum`. Use simple HTTP(S) endpoints without user information,
escapes, query strings or fragments. Use HTTPS for remote traffic. Other
options, including inline headers and customer encryption keys, are refused.
Keep all field values and paths free of secrets.

Credentials belong in the private environment file. Backends must actually
support their native locking protocol; remote backends are not live-qualified.
Generated compiler artifacts cannot supply their own backend or module blocks.
A reserved built-in `terraform_data.nickel_plane_ownership` resource binds native
state to the controller/store/unit; existing foreign state is refused. It is
created before managed resources and removed after them. A saved plan binds the
exact engine, native provider lock, desired artifact, state and target. Generic
OpenTofu application readiness is reported as unsupported, even after apply.

Upgrade evaluator and engine selections explicitly and regenerate input receipts.
For a **provider lock upgrade in an existing workspace**, reconciliation deliberately
refuses to replace the native lock. Use this maintenance procedure:

1. Stop the controller and back up its entire private store and native state.
2. Acquire the new provider/schema/native lock in a separate disposable directory;
   import a new frozen bundle. Update the instance schema selection and, if needed,
   the pinned OpenTofu binary/provider mirror. Run offline `check` and review the
   new `lock` receipt. Keep target, stack, instance and unit identities unchanged.
3. Locate the existing unit workspace. Its directory is
   `STORE/work-SHA256(INSTANCE_ID + "/" + UNIT_ID)` (UTF-8, no newline). For example:

   ```sh
   unit_key="$(printf '%s' "$instance_id/$unit_id" | sha256sum | cut -d ' ' -f 1)"
   unit_work="$store/work-$unit_key"
   # With the controller stopped and the private workspace verified:
   install -m 600 /absolute/new-bundle/.terraform.lock.hcl "$unit_work/.terraform.lock.hcl"
   ```

4. Preserve `.terraform`, the native state, controller database and journal. Run
   `plan` using the updated source/bundle. Native init selects the new locked
   provider with `-lockfile=readonly`; old plans are invalid. Review replacement
   and deletion effects, then `apply --plan OPERATION` or resume the service under
   an explicitly selected management policy. Regenerate any `--locked` receipt.
5. If planning fails before apply, restore the previous source, bundle, binary and
   native lock together. After apply, provider state migrations may prevent a
   simple downgrade: follow the provider's recovery procedure and preserved backup.

A local Random-provider fixture verifies this lock-maintenance path preserves
resource identity and invalidates old plans; it does not qualify arbitrary
provider version upgrades. Do not change target/backend identity through this
procedure. Adoption, state relocation and general state migration require a
separate explicit integration and are unsupported here.

## Examples and qualification

- `examples/local`: built-in OpenTofu state and outputs, no network provider.
- `examples/kubernetes`: k3s application manifests; existing namespace required.
- `examples/mixed`: OpenTofu output binding into a Kubernetes ConfigMap.
- `examples/proxmox`: stopped VM, disk and network configuration using the pinned
  schema in `schemas/proxmox`. Replace host, node, datastore and bridge explicitly;
  supply `PROXMOX_VE_API_TOKEN` in a private file. The example creates no bootable OS
  image and installs no Kubernetes. VM protection is enabled; deletion would also
  need protection removed through an explicit reviewed update.
- `deploy`: systemd, container build template and Kubernetes deployment template.
  Provision the service account/RBAC, secret/config volumes and private persistent
  store separately. Use one replica with Recreate strategy. Supply a pinned image
  containing Nix and the locked closures; the runtime must support unprivileged
  Bubblewrap namespaces. The Kubernetes controller requires a
  [node-local seccomp profile and a running pod check](deploy/SECCOMP.md).
  The initializer keeps the runtime default. Neither container needs
  privileged mode or added capabilities. The service templates remain
  experimental.

  The Kubernetes template runs both containers as UID and GID 1000.
  Provide `/usr/bin/install` in the pinned image and pre-create `/source`,
  `/credentials`, `/config/instance` and `/state` as real directories.
  Supply ConfigMap keys `main.ncl` and `targets.json` and Secret keys `ca.pem`
  and `token`. The kubelet can grant group read access to a Secret with
  `fsGroup`, even when `defaultMode` requests 0400. Only the init container
  mounts those files. It copies them to a memory-backed volume with mode 0600.
  The controller mounts that volume read-only. Point the target catalog at
  `/credentials/ca.pem` and `/credentials/token`. The loader rejects group access.

  Recreate the pod for every configuration or credential change. Individual
  [subPath mounts](https://kubernetes.io/docs/concepts/storage/volumes/#using-subpath)
  present regular files. Mount extra project modules individually.
  Provision the dedicated PVC for group 1000 with a group-writable setgid
  root (mode 2770). Verify that the driver honors `OnRootMismatch` and
  preserves owner-only access on the store before attaching existing state.
  Private directories may inherit setgid (02700) from the volume. A driver that
  recursively adds group permissions will cause the controller to refuse it.
  On a fresh volume the controller creates `/state/store` privately. For an
  existing store, preserve its original path and permissions. Pointing at an
  empty subdirectory would create a different controller identity.

- [`containers`](containers/README.md): Nix-built systemd-nspawn
  rootfs, mixed or OpenTofu-only, with explicit state/configuration mounts,
  private offline Nix state and a disposable VM qualification harness.
  See the [container operation guide](containers/GUIDE.md).
  A [rootless Podman/Quadlet option](containers/podman.md) packages the same
  rootfs with image-bound user units and a separate runtime qualification harness.

Run the [workspace checks](../../docs/development.md#required-checks) first.
For the additional local controller scenario, after preparing the native tools
from that guide, run from the workspace root:

```sh
cargo build -p nickel-plane -p nickel-tf --locked
NICKELING_ROOT=$(pwd -P)
PLANE_BIN="$NICKELING_ROOT/target/debug/nickel-plane" \
  TF_BIN="$NICKELING_ROOT/target/debug/nickel-tf" \
  python3 crates/nickel-plane/tests/local_e2e.py
```

If `CARGO_TARGET_DIR` is set, use its binary paths instead of `target/debug`.

See the [source provenance](../../docs/extraction.md) for provenance. Run the current checks in the development guide; historical qualification reports remain outside this distribution.
