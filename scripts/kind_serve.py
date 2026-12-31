"""Service checks on the kind driver's private disposable node."""
from copy import deepcopy
import json
from pathlib import Path
import re
import time

from enroll_seccomp import DEPLOY, LABEL, PROFILE, VALUE, enroll, node_info, set_label

ROOT = Path(__file__).resolve().parents[1]


def local_image(run, image):
    # Local tags let the test run without a registry. Verify the loaded content
    # ID inside containerd before allowing the Deployment to start.
    if not re.fullmatch(r"[a-z0-9][a-z0-9._/-]*:[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}", image):
        raise ValueError("Supply a local controller image with an explicit tag")
    if image.endswith(":latest"):
        raise ValueError("Select a versioned controller image")
    digest = run(["docker", "image", "inspect", "--format", "{{.Id}}", image]).stdout.strip()
    if not re.fullmatch(r"sha256:[a-f0-9]{64}", digest):
        raise RuntimeError("Cannot identify the local controller image")
    return digest


def prepare_node(run, kind, name, node, image, digest):
    if node != name + "-control-plane" or not re.fullmatch(r"nickeling-review-api-[0-9a-f]{12}", name):
        raise RuntimeError("Refusing to modify an unrelated node")
    label = run(["docker", "inspect", "--format",
                 '{{index .Config.Labels "io.x-k8s.kind.cluster"}}', node]).stdout.strip()
    if label != name:
        raise RuntimeError("Wrong kind node owner")
    run([str(kind), "load", "docker-image", "--name", name, image], timeout=300)
    loaded = run(["docker", "exec", node, "crictl", "inspecti", image])
    if json.loads(loaded.stdout)["status"]["id"] != digest:
        raise RuntimeError("Loaded controller image changed")


def resources():
    account = {"name": "nickel-plane", "namespace": "control"}
    role = {"name": "settings", "namespace": "demo"}
    return [
        {"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": ns}}
        for ns in ("control", "demo")
    ] + [
        {"apiVersion": "v1", "kind": "ServiceAccount", "metadata": account},
        {"apiVersion": "rbac.authorization.k8s.io/v1", "kind": "Role", "metadata": role,
         "rules": [{"apiGroups": [""], "resources": ["configmaps"],
                    "verbs": ["get", "watch", "create", "patch"]}]},
        {"apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding", "metadata": role,
         "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "Role", "name": role["name"]},
         "subjects": [{"kind": "ServiceAccount", **account}]},
        {"apiVersion": "v1", "kind": "PersistentVolumeClaim", "metadata": account,
         "spec": {"accessModes": ["ReadWriteOnce"], "resources": {"requests": {"storage": "64Mi"}}}},
    ]


def controller(run, image):
    manifest = run(["cargo", "run", "--quiet", "--locked", "-p", "nickel-k8s", "--", "render",
                    "--config", str(DEPLOY / "kubernetes.ncl"),
                    "--resources", str(ROOT / "crates/nickel-k8s")], timeout=600)
    deployment, = json.loads(manifest.stdout)["items"]
    pod = deployment["spec"]["template"]["spec"]
    init, = pod["initContainers"]
    app, = pod["containers"]
    if (app["args"][0] != "serve" or pod["automountServiceAccountToken"] is not False
            or pod["nodeSelector"].get(LABEL) != VALUE
            or app["securityContext"]["seccompProfile"] != {"type": "Localhost", "localhostProfile": PROFILE}):
        raise RuntimeError("Unexpected deployment template")
    for container in (init, app):
        container.update(image=image, imagePullPolicy="Never")
    return deployment


def probe(deployment, name):
    # No service token, Secret, initializer or persistent state on negative probes.
    spec = deepcopy(deployment["spec"]["template"]["spec"])
    del spec["initContainers"]
    app, = spec["containers"]
    app["args"] = ["check", *app["args"][1:-2]]
    app["volumeMounts"] = [mount for mount in app["volumeMounts"] if mount["name"] == "config"]
    spec["volumes"] = [volume for volume in spec["volumes"] if volume["name"] == "config"]
    spec["restartPolicy"] = "Never"
    return {"apiVersion": "v1", "kind": "Pod", "metadata": {"name": name}, "spec": spec}


def refused(name, pod):
    status = pod.get("status", {})
    if name == "unenrolled":
        if pod["spec"].get("nodeName"):
            raise RuntimeError("Scheduled a controller on an unenrolled node")
        return any(c["type"] == "PodScheduled" and c["status"] == "False"
                   and c.get("reason") == "Unschedulable" and "selector" in c.get("message", "")
                   for c in status.get("conditions", []))
    for container in status.get("containerStatuses", []):
        state = container["state"]
        if name == "missing":
            if "running" in state or "terminated" in state or container.get("restartCount"):
                raise RuntimeError("Controller started without the required profile")
            waiting = state.get("waiting", {})
            message = waiting.get("message", "")
            return (waiting.get("reason") == "CreateContainerError" and PROFILE in message
                    and "no such file" in message)
        if name == "incompatible" and "terminated" in state:
            if state["terminated"]["exitCode"] == 0:
                raise RuntimeError("Unexpected success under the incompatible runtime profile")
            return True
    return False


def check_refusal(run, control, deployment, name):
    manifest = probe(deployment, name)
    if name == "incompatible":
        # Reproduce the original namespace denial on the pinned kind runtime.
        app, = manifest["spec"]["containers"]
        app["securityContext"]["seccompProfile"] = {"type": "RuntimeDefault"}
    run(control + ["create", "-f", "-"], input=json.dumps(manifest))
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        pod = json.loads(run(control + ["get", "pod", name, "-o", "json"]).stdout)
        if refused(name, pod):
            if name == "incompatible":
                logs = run(control + ["logs", name, "--limit-bytes=4096"]).stdout
                if "bwrap:" not in logs or "namespace" not in logs:
                    raise RuntimeError("Expected a Bubblewrap namespace refusal")
            run(control + ["delete", "pod", name, "--wait=true", "--timeout=30s"])
            print(f"Verified seccomp refusal: {name}", flush=True)
            return
        time.sleep(1)
    raise RuntimeError(f"No matching seccomp refusal for {name}")


def verify_profiles(run, admin, node, control, deployment):
    meta, _ = node_info(run, admin, node)
    if LABEL in meta.get("labels", {}):
        raise RuntimeError("Expected an unenrolled kind node")
    check_refusal(run, control, deployment, "unenrolled")
    # Simulate a stale scheduling label on this disposable node before
    # enrolling it. The kubelet must still refuse the missing Localhost file.
    meta, _ = node_info(run, admin, node)
    set_label(run, admin, meta, VALUE)
    check_refusal(run, control, deployment, "missing")
    check_refusal(run, control, deployment, "incompatible")

    remote = ["docker", "exec", "-i", node]

    def install(command, data):
        return run(remote + command, input=data)

    # A corrupt transfer must revoke the stale assertion. Require this precise
    # failure so a broken test environment cannot satisfy the negative test.
    class DigestMismatch(RuntimeError):
        pass

    def corrupt(command, data):
        result = run(remote + command, input="!" + data[1:], check=False)
        if result.returncode and "profile digest mismatch" in result.stderr:
            raise DigestMismatch("Rejected corrupt profile")
        raise RuntimeError("Installer did not reject a changed profile by digest")

    try:
        enroll(run, admin, node, corrupt)
    except DigestMismatch:
        print("Verified corrupt profile refusal", flush=True)
    else:
        raise RuntimeError("Installer accepted a corrupt profile")
    meta, boot = node_info(run, admin, node)
    if LABEL in meta.get("labels", {}):
        raise RuntimeError("Stale profile label survived a failed recheck")

    path = "/var/lib/kubelet/seccomp/" + PROFILE
    run(remote + ["ln", "-sT", "missing-probe", path])
    result = run(remote + ["sh", "-c", (DEPLOY / "install-seccomp.sh").read_text(),
                           "install-seccomp", boot], input=(DEPLOY / Path(PROFILE).name).read_text(), check=False)
    if not result.returncode or "unexpected file or permissions" not in result.stderr:
        raise RuntimeError("Installer did not refuse a symlink")
    run(remote + ["sh", "-ec", 'test "$(readlink "$1")" = missing-probe && unlink "$1"', "unlink-probe", path])
    enroll(run, admin, node, install)
    enroll(run, admin, node, install)  # Verify an existing installation too.


def ready(run, admin, expected, previous_uid=None):
    control = admin + ["-n", "control"]
    run(control + ["rollout", "status", "deployment/nickel-plane", "--timeout=150s"], timeout=165)
    volume = json.loads(run(control + ["get", "pvc", "nickel-plane", "-o", "json"]).stdout)
    if volume["status"]["phase"] != "Bound":
        raise RuntimeError("The controller PVC is not bound")
    deadline = time.monotonic() + 120
    while time.monotonic() < deadline:
        # Rollout can complete while the terminating Pod is still listed.
        # Never choose between writers or exec into the previous generation.
        result = run(control + ["get", "pods", "-l", "app=nickel-plane", "-o", "json"])
        pods = json.loads(result.stdout)["items"]
        if len(pods) != 1:
            time.sleep(2)
            continue
        metadata = pods[0]["metadata"]
        conditions = pods[0].get("status", {}).get("conditions", [])
        if (metadata.get("deletionTimestamp") or metadata["uid"] == previous_uid
                or not any(c["type"] == "Ready" and c["status"] == "True" for c in conditions)):
            time.sleep(2)
            continue
        status = run(control + ["exec", metadata["name"], "-c", "controller", "--", "nickel-plane",
                                "status", "--store", "/state/store", "--instance", "serve-test"], check=False)
        if status.returncode == 0:
            state = json.loads(status.stdout)
            conditions = state["units"].get("settings", {}).get("conditions", {})
            if conditions.get("Failed"):
                raise RuntimeError("Controller reported failed reconciliation")
            if conditions.get("Applied") and conditions.get("Ready"):
                result = run(admin + ["-n", "demo", "get", "configmap", "settings", "-o", "json"])
                obj = json.loads(result.stdout)
                if obj["data"]["message"] == expected:
                    return {"pod": metadata["uid"], "claim": volume["metadata"]["uid"],
                            "object": obj["metadata"]["uid"],
                            "revision": state["revision"]}
        time.sleep(2)
    raise RuntimeError("Controller did not reconcile the expected ConfigMap")


def check_restart(first, second):
    if (first["pod"] == second["pod"] or first["revision"] == second["revision"]
            or first["claim"] != second["claim"] or first["object"] != second["object"]):
        raise RuntimeError("Expected a new Pod and revision with the original PVC and ConfigMap UIDs")


def exercise(run, kind, name, node, admin, ca, image, digest):
    deployment = controller(run, image)
    prepare_node(run, kind, name, node, image, digest)
    run(admin + ["create", "-f", "-"], input=json.dumps(
        {"apiVersion": "v1", "kind": "List", "items": resources()}))
    control = admin + ["-n", "control"]
    target = {"backend": "kubernetes", "config": {"server": "https://kubernetes.default.svc",
              "namespace": "demo", "caFile": "/credentials/ca.pem", "tokenFile": "/credentials/token"}}
    source = (ROOT / "scripts/fixtures/serve.ncl").read_text()
    config = {"apiVersion": "v1", "kind": "ConfigMap", "metadata": {"name": "nickel-plane-config"},
              "data": {"main.ncl": source, "targets.json": json.dumps({"version": 1, "targets": {"cluster": target}})}}
    run(control + ["create", "-f", "-"], input=json.dumps(config))
    verify_profiles(run, admin, node, control, deployment)
    token = run(control + ["create", "token", "nickel-plane", "--duration=15m"]).stdout.strip()
    secret = {"apiVersion": "v1", "kind": "Secret", "metadata": {"name": "nickel-plane-credentials"},
              "stringData": {"ca.pem": ca.read_text(), "token": token}}
    run(control + ["create", "-f", "-"], input=json.dumps(secret))
    run(control + ["create", "-f", "-"], input=json.dumps(deployment))
    first = ready(run, admin, "first")
    # Recreate with changed subPath input. Only the original store can update
    # the existing object, and the token has no delete permission.
    patch = {"data": {"main.ncl": source.replace('"first"', '"second"')}}
    run(control + ["patch", "configmap", "nickel-plane-config", "--type=merge", "-p", json.dumps(patch)])
    run(control + ["rollout", "restart", "deployment/nickel-plane"])
    second = ready(run, admin, "second", previous_uid=first["pod"])
    check_restart(first, second)
    return {"first": first, "second": second, "profile": VALUE,
            "refusals": ["unenrolled", "missing", "incompatible", "corrupt", "symlink"]}
