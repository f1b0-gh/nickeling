#!/usr/bin/env python3
"""Node provisioning hook. Run from a trusted administrator's inventory."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shlex
import subprocess
import sys

DEPLOY = Path(__file__).resolve().parents[1] / "crates/nickel-plane/deploy"
PROFILE = "nickeling/nickel-plane-amd64-v1.json"
LABEL = "nickeling.io.node-restriction.kubernetes.io/seccomp"
SHA256 = "4844229d57812212fa06626cd722bac6fcc55fa301ae4b99b69192cc164668b2"
VALUE = "amd64-v1-" + SHA256[:16]


def node_info(run, admin, name):
    node = json.loads(run(admin + ["get", "node", name, "-o", "json"]).stdout)
    meta, info = node["metadata"], node["status"]["nodeInfo"]
    if (meta["name"] != name or meta.get("deletionTimestamp") or not meta["uid"]
            or not meta["resourceVersion"] or info["operatingSystem"] != "linux"
            or info["architecture"] != "amd64"
            or not re.fullmatch(r"[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}", info["bootID"])):
        raise RuntimeError("Expected a live Linux amd64 node with a boot ID")
    return meta, info["bootID"]


def set_label(run, admin, meta, value):
    # Guard both replacement of a node with the same name and concurrent edits.
    patch = {"metadata": {"uid": meta["uid"], "resourceVersion": meta["resourceVersion"],
                          "labels": {LABEL: value}}}
    run(admin + ["patch", "node", meta["name"], "--type=merge", "-p", json.dumps(patch)])


def verify_installation(install, boot):
    path = DEPLOY / Path(PROFILE).name
    installer = DEPLOY / "install-seccomp.sh"
    for source in (path, installer):
        if source.is_symlink() or not source.is_file() or source.stat().st_size > 16384:
            raise RuntimeError("Unsafe provisioning input")
    content = path.read_bytes()
    if hashlib.sha256(content).hexdigest() != SHA256:
        raise RuntimeError("Review the changed profile before enrollment")
    result = install(["sh", "-c", installer.read_text(), "install-seccomp", boot], content.decode("ascii"))
    if result.stdout.strip() != SHA256:
        raise RuntimeError("Node did not verify the installed profile")


def enroll(run, admin, name, install):
    if not re.fullmatch(r"[a-z0-9][a-z0-9.-]{0,252}", name):
        raise ValueError("Invalid node name")
    before, boot = node_info(run, admin, name)
    previous = before.get("labels", {}).get(LABEL)
    if previous not in (None, VALUE):
        raise RuntimeError("Refusing to replace another profile label")
    try:
        verify_installation(install, boot)
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError):
        # Revoke only our own assertion on the same node. Fetch a fresh
        # resourceVersion in case the kubelet updated status during the check.
        if previous == VALUE:
            current, _ = node_info(run, admin, name)
            if current["uid"] == before["uid"] and current.get("labels", {}).get(LABEL) == VALUE:
                set_label(run, admin, current, None)
        raise
    after, current_boot = node_info(run, admin, name)
    if before["uid"] != after["uid"] or after.get("labels", {}).get(LABEL) != previous:
        raise RuntimeError("Node or label changed while verifying the profile")
    if boot != current_boot:
        if previous == VALUE:
            set_label(run, admin, after, None)
        raise RuntimeError("Node rebooted while verifying the profile")
    if previous is None:
        set_label(run, admin, after, VALUE)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kubeconfig", required=True, type=Path)
    parser.add_argument("--context", required=True)
    parser.add_argument("--node", required=True)
    parser.add_argument("--ssh-host", required=True, help="Trusted root SSH alias from inventory")
    args = parser.parse_args()
    if (not args.kubeconfig.is_absolute() or not args.kubeconfig.is_file()
            or args.kubeconfig.resolve() != args.kubeconfig):
        parser.error("Use an explicit absolute path to a regular kubeconfig")
    if not args.context or not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9.-]*", args.ssh_host):
        parser.error("Supply a Kubernetes context and a trusted SSH alias")
    admin = ["kubectl", "--kubeconfig", str(args.kubeconfig), "--context", args.context]

    def run(command, data=""):
        return subprocess.run(command, input=data, text=True, stdout=subprocess.PIPE, check=True, timeout=60)

    def install(command, data):
        ssh = ["ssh", "-Tax", "-S", "none", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes",
               "-oClearAllForwardings=yes", "--", args.ssh_host]
        return run(ssh + [shlex.join(command)], data)

    enroll(run, admin, args.node, install)
    print(f"Verified {args.node} with {LABEL}={VALUE}")


if __name__ == "__main__":
    try:
        main()
    except RuntimeError as error:
        sys.exit(f"Node enrollment failed. {error}")
    except (OSError, KeyError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f"Node enrollment failed ({type(error).__name__}). Check the node and its label before retrying.")
