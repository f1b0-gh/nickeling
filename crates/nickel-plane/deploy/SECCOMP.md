# Kubernetes evaluator profile

The [Deployment](kubernetes.ncl) runs a non-root controller on Linux amd64.
Its initializer inherits `RuntimeDefault`. The controller requires a
[Localhost seccomp profile](https://kubernetes.io/docs/reference/node/seccomp/)
installed by the node administrator. The runtime default on the tested kind
node denies Bubblewrap's creation of a user namespace. The controller cannot
evaluate a project there without the profile.

## Prepare a node

Review [nickel-plane-amd64-v1.json](nickel-plane-amd64-v1.json) against the
node's security policy. On **each eligible node**, copy the file from this
release into the kubelet's seccomp directory. For a kubelet with the default
root, run the following from the source checkout as the node administrator.

```sh
install -d -o root -g root -m 0755 /var/lib/kubelet/seccomp/nickeling
install -o root -g root -m 0644 crates/nickel-plane/deploy/nickel-plane-amd64-v1.json \
  /var/lib/kubelet/seccomp/nickeling/nickel-plane-amd64-v1.json
```

If only a subset of nodes supports the profile, restrict scheduling to those
nodes. The path in the manifest is relative to the kubelet's seccomp directory.
A missing profile prevents the container from starting. Kernel support for
unprivileged user namespaces and a compatible host security policy are also
required. Do not grant `SYS_ADMIN`, turn off seccomp, expose an unmasked
`/proc` or mount a host daemon socket to get past a refusal.

## Verify the target image

Use a disposable namespace with the [template prerequisites](../GUIDE.md#examples-and-qualification).
Use the same digest-pinned image for both containers. Give the controller a
private, locally initialized Nix store with the evaluator closure registered,
writable staging and cache directories, and the matching resource trees.
A Nix binary alone does not provide these resources.

Before starting a service, create a one-shot Pod from the rendered Deployment's
`spec.template.spec`. Set `restartPolicy` to `Never`. Keep the security contexts,
init container, mounts and service account. Replace the controller arguments
with the following array.

```json
["check", "--config", "/config/instance/main.ncl",
 "--resources", "/opt/nickel-plane", "--targets", "/config/targets.json",
 "--k8s-resources", "/opt/nickel-k8s"]
```

Require exit code zero and a revision for a known valid project such as
[the Kubernetes example](../examples/kubernetes/main.ncl). An API dry run
only checks admission. Run the check again after a change to the runtime,
node policy, image or evaluator. Stop if the node cannot run it safely.

## Scope and provenance

The profile uses the ordinary system calls from the effective
[containerd 2.3.4 default profile](https://github.com/containerd/containerd/blob/db8809540e1a7a9da5d518876894933ff55692ab/contrib/seccomp/seccomp_default.go)
on the pinned kind 1.37.0 node with all capabilities dropped. Copyright
The containerd Authors, distributed under [Apache-2.0](../LICENSE).
This modified profile targets only the x86-64 ABI, excludes tracing and
cross-process memory access, and limits sockets to Unix, IPv4, IPv6 and
Netlink. Unlisted calls fail. The profile returns ENOSYS for `clone3` so
the C library can use the argument-filtered `clone` interface.

The extra operations are based on Bubblewrap 0.12.0. In addition to ordinary
processes and threads, `clone` permits the exact user, mount, cgroup, UTS,
IPC, PID and network namespace combination with SIGCHLD (`0x7e020011`).
`unshare` permits only a new user namespace. The profile permits `pivot_root`,
lazy unmounts and the mount flags needed for private propagation, tmpfs,
devpts, bind mounts and read-only remounts. The kernel still enforces
namespace permissions. Seccomp cannot restrict these calls by pathname
or executable. This increases the kernel surface available to **every**
process in the controller container. Review the image and any providers
accordingly. This profile targets the Kubernetes example, without external
OpenTofu providers.

The pod retains its normal procfs masks. The evaluator runs in its own PID
namespace with no procfs mount, no network access and only the staged inputs
and pinned closure available as read-only binds.

## Local check on 2026-12-31

A one-shot Pod built from the rendered pod spec ran `nickel-plane check`
on kind 1.37.0 with containerd 2.3.4 and runc 1.4.3. The disposable test
image used the workspace binary, frozen resource flakes, Nix 2.35.3,
Nickel 1.18.0, Bubblewrap 0.12.0 and util-linux 2.42.4. It ran as UID 1000
with the credential initializer and a test PVC. The Kubernetes example
returned a valid revision. A separate project importing
`/proc/sys/kernel/pid_max` was refused. The controller failed at namespace
creation under the original runtime default. Changing the profile alone
still left the previous evaluator unable to mount procfs.

This check exercised compilation with fixture credentials. It did not
exercise long-running reconciliation, production storage, external
providers, k3s or the separate systemd container images.
