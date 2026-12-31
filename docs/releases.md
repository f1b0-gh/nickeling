# Releases

## Upgrading to 0.1.2

Use the same version of all four crates and their resources. If you are
upgrading from 0.1.0, read the [controller fixes](#controller-fixes) and
[compatibility notes](#compatibility-and-known-issues) before resuming automation.

- **Enroll Kubernetes nodes before rollout.** The 0.1.2 Deployment schedules
  only on Linux amd64 nodes with the matching protected seccomp label.
  A manually installed 0.1.1 profile alone leaves new Pods pending. The
  [provisioning hook](../crates/nickel-plane/deploy/SECCOMP.md) verifies the
  existing profile or installs it, then labels the node. It needs a trusted
  administrator and the full source checkout. Keep those privileges separate
  from the controller. Check the target runtime and storage driver before
  replacing the existing Pod.
- A successful planning retry clears an earlier planning error. Current
  rollout failures and execution retry limits still apply. Review the new
  plan before approving it.
- The workspace requires serde_json 1.0.157 or later. The source lock selects
  1.0.158. The development shell and CI use Rust 1.101.0.
- The [kind suite](kubernetes-testing.md#controller-deployment-test) exercises
  a Nix-built controller image, profile refusals and a restart with retained
  state. The [OpenTofu recovery test](../crates/nickel-plane/tests/http_recovery.py)
  uses a disposable loopback HTTP backend. Neither test qualifies production
  storage or live cloud recovery.

## Upgrading to 0.1.1

Use the [0.1.1 packages](#published-011-packages) with their matching resources.
Read the controller fixes and compatibility notes before resuming automation.

### Controller fixes

Stop automated changes and back up the stopped store and backend state before
upgrading. Review running operations and reconcile any missing resources before
approving a fresh plan. Never clear a state lock without verifying its owner.

- In 0.1.0 an apply exceeding 120 seconds by default or 16 MiB of captured
  output could be killed immediately. Incomplete state and a stranded lock
  are possible. Version 0.1.1 defaults to a separate one-hour
  `applyTimeoutSeconds`, sends one interrupt on timeout or output overflow,
  and allows up to five minutes for cleanup. A stuck engine can still be killed.
- A non-sensitive upstream object containing an OpenTofu expression marker
  could become executable configuration in 0.1.0. Version 0.1.1 treats bound
  marker data as literal values and refuses unsafe destinations. Review
  existing bindings and discard any untrusted pending approval.
- Replacement now requires `allowReplace` independently of standalone
  deletion. Recheck both permissions before enabling managed mode.

### Compatibility and known issues

- Backend validation applies to the **entire target catalog**, including
  unused targets. A single refused target blocks loading. S3 requires
  `bucket`, `key` and `use_lockfile = true`. The allowlist rejects
  `kms_key_id`, `profile` and `assume_role`, among other fields. Check the
  [supported settings](../crates/nickel-plane/src/targets/backend_config.rs)
  and run `nickel-plane check` with the full catalog before restarting.
  Keep required encryption and role controls in place. If the backend needs
  an unsupported setting, leave it out of managed operation.
- Kubernetes CA bundles allow only PEM certificates separated by whitespace.
  Comments are rejected. Use `privateDiagnostics` for bounded, private
  admission field paths. The [deployment template](https://github.com/f1b0-gh/nickeling/blob/v0.1.1/crates/nickel-plane/deploy/kubernetes.ncl)
  now uses a non-root initializer. Install the [controller seccomp profile](https://github.com/f1b0-gh/nickeling/blob/v0.1.1/crates/nickel-plane/deploy/SECCOMP.md)
  on eligible Linux amd64 nodes before rollout. Test the actual image with
  `nickel-plane check` in a pod. Nickel evaluation no longer mounts procfs.
  Review image, PVC and credential rotation
  requirements in the [controller guide](../crates/nickel-plane/GUIDE.md#examples-and-qualification).
- The unversioned Kubernetes and k3s profiles still select 1.34 and are
  deprecated. Choose `profiles.v1_37.kubernetes` or `profiles.v1_37.k3s`
  explicitly. Use [matching resources](../crates/nickel-k8s/GUIDE.md#supported-versions-and-resources)
  to reproduce existing locks. Review renders before changing a lock.
- Rust callers using struct literals must add `apply_timeout_seconds: 3600`
  to `OpenTofuTarget` and `private_diagnostics: false` to `KubernetesTarget`
  to select the new defaults. Existing JSON targets can omit both fields.
  An explicit `timeoutSeconds` no longer limits applies. Set
  `applyTimeoutSeconds` separately if you need a different deadline.
- The controller remains experimental. Local tests do not qualify production
  images, cluster storage drivers, k3s deployments or cloud provider recovery.

## Published 0.1.2 packages

The [v0.1.2 tag](https://github.com/f1b0-gh/nickeling/tree/v0.1.2)
identifies commit [`51c55e790b2a`](https://github.com/f1b0-gh/nickeling/tree/51c55e790b2aa3733e3b4e3ec16684b0d5a0c503).
We published all four crates to Gitea first, then to crates.io.
The index entries and downloads from both registries matched the SHA-256 checksums below.

| Package | SHA-256 of the .crate archive |
| --- | --- |
| [nickel-util](https://crates.io/crates/nickel-util/0.1.2) | [`f9877ae466f646bce60a44c43a24510f45b64e71d288b451713ee2889e1df98c`](https://crates.io/api/v1/crates/nickel-util/0.1.2) |
| [nickel-k8s](https://crates.io/crates/nickel-k8s/0.1.2) | [`45dd3450fff1ffa467b4a536f944f73ce3af12d87e40d8f3c6c879e1ed922d90`](https://crates.io/api/v1/crates/nickel-k8s/0.1.2) |
| [nickel-tf](https://crates.io/crates/nickel-tf/0.1.2) | [`402f9e50ee8f7428160e9da3ad7addd6498e34d93f1f7decdd6a2e09d0c7d858`](https://crates.io/api/v1/crates/nickel-tf/0.1.2) |
| [nickel-plane](https://crates.io/crates/nickel-plane/0.1.2) | [`831c7151f93970e0356999c4d19bbf87ac250eeae734f14805495e4f49ae8961`](https://crates.io/api/v1/crates/nickel-plane/0.1.2) |

## Published 0.1.1 packages

The [v0.1.1 tag](https://github.com/f1b0-gh/nickeling/tree/v0.1.1)
identifies commit [`ffa26fec49ea`](https://github.com/f1b0-gh/nickeling/tree/ffa26fec49ea573efdd3c8d9504ef5afaab372e4).
All four archives were published to Gitea first, then to crates.io.
The downloads from both registries matched the SHA-256 checksums below.

| Package | SHA-256 of the .crate archive |
| --- | --- |
| [nickel-util](https://crates.io/crates/nickel-util/0.1.1) | [`0f517d69adf8496eebc70cf0c36ed07a9553d49cdb5811bb3b5ba03f8a7c8a20`](https://crates.io/api/v1/crates/nickel-util/0.1.1) |
| [nickel-k8s](https://crates.io/crates/nickel-k8s/0.1.1) | [`bdb4e3c87a33c98f840709fef87fbcf77045bf3bda58ff2c018c4c14dbb2e12d`](https://crates.io/api/v1/crates/nickel-k8s/0.1.1) |
| [nickel-tf](https://crates.io/crates/nickel-tf/0.1.1) | [`94dfcb5159c625100185d624f7f453320dfac2b99d06b618b5eebc5ed881d9cb`](https://crates.io/api/v1/crates/nickel-tf/0.1.1) |
| [nickel-plane](https://crates.io/crates/nickel-plane/0.1.1) | [`1d33ca6ea8c14ab095136dad81c1ec0b1f77d53c164fe9f50446d4dd147fe5f4`](https://crates.io/api/v1/crates/nickel-plane/0.1.1) |

## Published 0.1.0 packages

We yanked only `nickel-plane` 0.1.0 on crates.io after verifying 0.1.1.
Existing lockfiles can still select the affected controller. Upgrade explicitly
and review the [controller fixes](#controller-fixes) before running it.

All four 0.1.0 archives identify the same Git commit. This release has no Git tag.

| Package | Source | SHA-256 of the .crate archive |
| --- | --- | --- |
| [nickel-plane 0.1.0](https://crates.io/crates/nickel-plane/0.1.0) | [05cae8306879](https://github.com/f1b0-gh/nickeling/tree/05cae8306879dc2f9ca699525de5e2904b32fd42) | [`d5d9c6baf43c3b8dfec2a77f6c42c89f9e2c94ea0c08142d7b194202d4c60727`](https://crates.io/api/v1/crates/nickel-plane/0.1.0) |
| [nickel-k8s 0.1.0](https://crates.io/crates/nickel-k8s/0.1.0) | [05cae8306879](https://github.com/f1b0-gh/nickeling/tree/05cae8306879dc2f9ca699525de5e2904b32fd42) | [`f019e955b028358ea7f1eecef42b60265a25361b99b8688e80bbb912105b946d`](https://crates.io/api/v1/crates/nickel-k8s/0.1.0) |
| [nickel-tf 0.1.0](https://crates.io/crates/nickel-tf/0.1.0) | [05cae8306879](https://github.com/f1b0-gh/nickeling/tree/05cae8306879dc2f9ca699525de5e2904b32fd42) | [`bf55b03fc19094ad7d8006f306077098bb038baad85ad4344e2335deafa70b1a`](https://crates.io/api/v1/crates/nickel-tf/0.1.0) |
| [nickel-util 0.1.0](https://crates.io/crates/nickel-util/0.1.0) | [05cae8306879](https://github.com/f1b0-gh/nickeling/tree/05cae8306879dc2f9ca699525de5e2904b32fd42) | [`f880fba0cbb8abd32f34d90e8463869ce1029d32c234b749ec98a5a574f66f79`](https://crates.io/api/v1/crates/nickel-util/0.1.0) |

To verify a download, hash the compressed archive with `sha256sum`. The crates.io version record links to the archive and gives its SHA-256. The packaged `.cargo_vcs_info.json` identifies the source commit.
