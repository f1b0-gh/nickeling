# How nickel-plane reconciles an instance

The controller is experimental. It coordinates units in dependency order.
Each adapter owns its external mutations. An instance can therefore stop
with some units applied and others still waiting.

## From configuration to an approved operation

1. [Compilation](src/composition.rs) evaluates the composition in confinement,
   checks each domain configuration and hashes the instance, inputs and unit
   receipts into a revision. The compiler does not contact the targets.
2. [Reconciliation](src/reconcile.rs) reads the current upstream observations.
   A dependency waits for the required applied or ready condition at this
   revision. Missing output values wait and sensitive bindings fail. The
   receiving compiler checks the resolved configuration again.
3. [The store](src/store.rs) holds a single writer lease, a SQLite journal and
   each unit's private workspace. An existing unit must still belong to its
   recorded target. A change in execution credentials can invalidate a plan
   while leaving the target's ownership identity intact.
4. The adapter observes native state and prepares a change. The approval binds
   the operation ID, revision, effective artifact, execution target and observed
   preconditions. An explicit apply refuses stale approvals. Manage mode and
   the corresponding destructive permissions are checked before execution.
5. The controller records running intent before mutation. It records the
   resulting inventory before it finishes the operation. A failed operation
   cannot supply successful outputs to dependent units.

## Recovery after interruption

[The journal](src/reconcile/journal.rs) tracks progress separately from the
approved change. Recovery reads external evidence before authorizing more
work. A timeout or lost response leaves the result uncertain.

| Last durable evidence | What happens next |
| --- | --- |
| OpenTofu saved plan | Check the selected binary, recorded plan hash, provider lock, state and ownership marker before applying. |
| Interrupted OpenTofu apply | Observe native state again. Investigate remaining locks and compare infrastructure with state before retrying. The controller never force-unlocks a writer. |
| Kubernetes create issued, UID unknown | Read the object. A candidate needs explicit approval of its exact UID. Binding approval performs no API mutation. A missing candidate leaves the intent unresolved. |
| Kubernetes UID saved | Resume initialization under the same authority and check the recorded patch preconditions. Changed authority requires review. |
| Kubernetes delete issued | Recover by reading. Remaining UIDs require a fresh approval. Unknown create intents can still prevent completion. |
| Edge assignment issued | Check the store owner and compare the assignment with the recorded inventory or interrupted operation. A matching assignment keeps its generation while the agent retries. |

[Creation](src/adapters/kubernetes/creation.rs) defers unrelated updates and
pruning. A later plan covers that work. [OpenTofu](src/adapters/opentofu.rs)
keeps the reviewed native plan separate from routine drift observation.
The [optional edge adapter](src/adapters/edge.rs) binds approval to the
management directory and uses the same open directory for locking and
publication. The management service owns health reports. A failed report
blocks dependent units without triggering another promotion.

## Removal and backup

Removal proceeds in reverse dependency order. Retention is the default.
Deletion needs explicit policy and ownership evidence. Back up the entire
stopped store and protect remote state separately. The [operator guide](GUIDE.md)
covers recovery approvals, limits, target rotation and provider lock changes.
