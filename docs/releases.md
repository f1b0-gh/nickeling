# Releases

## Upgrading to 0.1.1

Version 0.1.1 is the release candidate for all four crates. The published
0.1.0 archives are recorded below. Use matching code and resources from the
release revision until your registry lists the new version.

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
  admission field paths. The [deployment template](../crates/nickel-plane/deploy/kubernetes.ncl)
  now uses a non-root initializer. Install the [controller seccomp profile](../crates/nickel-plane/deploy/SECCOMP.md)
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

## Published 0.1.0 packages

All four 0.1.0 archives identify the same Git commit. This release has no Git tag.

| Package | Source | SHA-256 of the .crate archive |
| --- | --- | --- |
| [nickel-plane 0.1.0](https://crates.io/crates/nickel-plane/0.1.0) | [05cae8306879](https://github.com/f1b0-gh/nickeling/tree/05cae8306879dc2f9ca699525de5e2904b32fd42) | [`d5d9c6baf43c3b8dfec2a77f6c42c89f9e2c94ea0c08142d7b194202d4c60727`](https://crates.io/api/v1/crates/nickel-plane/0.1.0) |
| [nickel-k8s 0.1.0](https://crates.io/crates/nickel-k8s/0.1.0) | [05cae8306879](https://github.com/f1b0-gh/nickeling/tree/05cae8306879dc2f9ca699525de5e2904b32fd42) | [`f019e955b028358ea7f1eecef42b60265a25361b99b8688e80bbb912105b946d`](https://crates.io/api/v1/crates/nickel-k8s/0.1.0) |
| [nickel-tf 0.1.0](https://crates.io/crates/nickel-tf/0.1.0) | [05cae8306879](https://github.com/f1b0-gh/nickeling/tree/05cae8306879dc2f9ca699525de5e2904b32fd42) | [`bf55b03fc19094ad7d8006f306077098bb038baad85ad4344e2335deafa70b1a`](https://crates.io/api/v1/crates/nickel-tf/0.1.0) |
| [nickel-util 0.1.0](https://crates.io/crates/nickel-util/0.1.0) | [05cae8306879](https://github.com/f1b0-gh/nickeling/tree/05cae8306879dc2f9ca699525de5e2904b32fd42) | [`f880fba0cbb8abd32f34d90e8463869ce1029d32c234b749ec98a5a574f66f79`](https://crates.io/api/v1/crates/nickel-util/0.1.0) |

To verify a download, hash the compressed archive with `sha256sum`. The crates.io version record links to the archive and gives its SHA-256. The packaged `.cargo_vcs_info.json` identifies the source commit.
