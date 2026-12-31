# Kubernetes evaluator profile

The [Deployment](kubernetes.ncl) runs a non-root controller on Linux amd64.
Its initializer inherits `RuntimeDefault`. The controller requires a
[Localhost seccomp profile](https://kubernetes.io/docs/reference/node/seccomp/)
installed by the node administrator. The runtime default on the tested kind
node denies Bubblewrap's creation of a user namespace. The controller cannot
evaluate a project there without the profile.

## Enroll Linux amd64 nodes

Version 0.1.2 adds a provisioning hook and a required scheduling label.
Enroll the pool **before** rolling out this template, including nodes prepared
manually for 0.1.1. The 0.1.1 template has no profile selector.
Review [the profile](nickel-plane-amd64-v1.json) against the node's security
policy. The installer targets the default kubelet root `/var/lib/kubelet`.
Nodes need GNU coreutils, unprivileged user namespaces and a compatible
kernel, runtime and host policy.

Enable the Node authorizer and
[NodeRestriction admission plugin](https://kubernetes.io/docs/concepts/scheduling-eviction/assign-pod-node/#node-isolation-restriction).
The Deployment selects Linux amd64 nodes with the protected label
`nickeling.io.node-restriction.kubernetes.io/seccomp=amd64-v1-4844229d57812212`.
The suffix identifies the reviewed profile. Only trusted administrators should
be able to set this label. Keep the controller's service account separate.

Run [the enrollment hook](https://github.com/f1b0-gh/nickeling/blob/v0.1.2/scripts/enroll_seccomp.py) from a trusted
provisioning host when an approved node registers or is replaced. Use a
reviewed, read-only checkout, Python 3, OpenSSH and a compatible kubectl.
Give the provisioner `get` and `patch` on only the approved Node names.
Node patch access is powerful. Restrict changes to this label with admission
policy where available. Configure the SSH alias for root access with a
verified host key. Select hosts from inventory, never from cluster addresses.
The hook sends only the [installer](install-seccomp.sh), boot ID and public
profile over SSH. It disables agent forwarding and requires known host keys.

```sh
python3 -I scripts/enroll_seccomp.py --kubeconfig /etc/nickeling/nodes.kubeconfig \
  --context node-enrollment --node worker-01 --ssh-host worker-01
```

The installer matches the host boot ID, checks root ownership and directory
permissions, bounds the input and verifies the full SHA-256 digest. It publishes
a complete root-owned 0644 file without replacing an existing path. An identical
installation is rechecked. Symlinks, altered bytes or unexpected permissions
stop enrollment. The hook checks the Node UID and boot ID again and guards
label updates with the resource version. A different profile label requires
an explicit administrator decision.

### Automatic rechecks

For a fixed inventory, install the [service](nickel-seccomp@.service) and
[timer](nickel-seccomp@.timer) on the **provisioning host** under
`/etc/systemd/system/`. Put the reviewed checkout at `/opt/nickeling`.
Use a dedicated `nickel-provisioner` account with home
`/var/lib/nickel-provisioner`, private SSH configuration, and read access to
the kubeconfig shown above. Each timer instance uses the Node name as its
SSH alias. Enable only approved names through inventory management.

```sh
systemctl daemon-reload
systemctl enable --now nickel-seccomp@worker-01.timer
systemctl start nickel-seccomp@worker-01.service
```

The timer rechecks every ten minutes. For replacement hosts, verify their new
SSH host keys before enrollment. Disable the timer and remove the label when
retiring a node. Use a fresh Node object for replacements. Never copy the
label into a node pool template.

A failed installation attempts to withdraw this version's label from the same
Node. Monitor the provisioner for errors and check the label manually after
API outages or conflicts. Scheduling labels cannot evict running Pods or
detect file changes between checks. Cordon and drain a suspect node before
repair. A missing Localhost file blocks container creation even with a stale
label. A changed file could grant unintended permissions. Protect the node
filesystem and use a new reviewed filename, digest and label for upgrades.
Do not grant `SYS_ADMIN`, turn off seccomp, expose an unmasked `/proc` or
mount a host daemon socket to get past a refusal.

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

## Test coverage

The [kind Deployment test](../../../docs/kubernetes-testing.md#controller-deployment-test)
uses the same installer and enrollment logic with local transport on its
disposable node. It checks refusal cases and starts the actual service.
The SSH inventory and systemd timer require separate site qualification.

### One-shot check on 2026-12-31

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
