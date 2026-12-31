"""Optional service check on the kind driver's private disposable node."""
import json
from pathlib import Path
import re
import time

ROOT = Path(__file__).resolve().parents[1]
PROFILE = "nickeling/nickel-plane-amd64-v1.json"
DEPLOY = ROOT / "crates/nickel-plane/deploy"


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
    # These are fresh directories on our disposable node. Never overwrite an
    # installed profile or follow a pre-existing nickeling directory.
    run(["docker", "exec", "-i", node, "sh", "-ec",
         "cd /var/lib/kubelet && mkdir -p seccomp && cd seccomp && mkdir nickeling && cat > " + PROFILE],
        input=(DEPLOY / Path(PROFILE).name).read_text())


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
            or app["securityContext"]["seccompProfile"] != {"type": "Localhost", "localhostProfile": PROFILE}):
        raise RuntimeError("Unexpected deployment template")
    for container in (init, app):
        container.update(image=image, imagePullPolicy="Never")
    return deployment


def ready(run, admin, expected):
    control = admin + ["-n", "control"]
    run(control + ["rollout", "status", "deployment/nickel-plane", "--timeout=150s"], timeout=165)
    pods = run(control + ["get", "pods", "-l", "app=nickel-plane", "-o", "json"])
    pod, = json.loads(pods.stdout)["items"]
    metadata = pod["metadata"]
    volume = json.loads(run(control + ["get", "pvc", "nickel-plane", "-o", "json"]).stdout)
    if volume["status"]["phase"] != "Bound":
        raise RuntimeError("The controller PVC is not bound")
    deadline = time.monotonic() + 120
    while time.monotonic() < deadline:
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
    token = run(control + ["create", "token", "nickel-plane", "--duration=15m"]).stdout.strip()
    secret = {"apiVersion": "v1", "kind": "Secret", "metadata": {"name": "nickel-plane-credentials"},
              "stringData": {"ca.pem": ca.read_text(), "token": token}}
    run(control + ["create", "-f", "-"], input=json.dumps(secret))
    target = {"backend": "kubernetes", "config": {"server": "https://kubernetes.default.svc",
              "namespace": "demo", "caFile": "/credentials/ca.pem", "tokenFile": "/credentials/token"}}
    source = (ROOT / "scripts/fixtures/serve.ncl").read_text()
    config = {"apiVersion": "v1", "kind": "ConfigMap", "metadata": {"name": "nickel-plane-config"},
              "data": {"main.ncl": source, "targets.json": json.dumps({"version": 1, "targets": {"cluster": target}})}}
    run(control + ["create", "-f", "-"], input=json.dumps(config))
    run(control + ["create", "-f", "-"], input=json.dumps(deployment))
    first = ready(run, admin, "first")
    # Recreate with changed subPath input. Only the original store can update
    # the existing object, and the token has no delete permission.
    patch = {"data": {"main.ncl": source.replace('"first"', '"second"')}}
    run(control + ["patch", "configmap", "nickel-plane-config", "--type=merge", "-p", json.dumps(patch)])
    run(control + ["rollout", "restart", "deployment/nickel-plane"])
    second = ready(run, admin, "second")
    check_restart(first, second)
    return {"first": first, "second": second}
