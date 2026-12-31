"""Refuse unpinned images, foreign nodes and false recovery successes."""
import json
import sys
from pathlib import Path
import subprocess
import unittest
from unittest.mock import Mock, patch

with patch.object(sys, "path", [str(Path(__file__).parents[1]), *sys.path]):
    import kind_serve as serve
    import enroll_seccomp as enrollment


class ServeTests(unittest.TestCase):
    def test_require_explicit_tag_before_using_docker(self):
        run = Mock()
        for image in ("controller", "controller:latest", "--help:v1", "registry/name:v1\n"):
            with self.assertRaises(ValueError):
                serve.local_image(run, image)
        run.assert_not_called()

    def test_never_install_a_profile_on_a_foreign_node_or_with_changed_image(self):
        name = "nickeling-review-api-" + "0" * 12
        for label, count in (("foreign", 1), (name, 3)):
            run = Mock(side_effect=[subprocess.CompletedProcess([], 0, label), None,
                                    subprocess.CompletedProcess([], 0, '{"status":{"id":"different"}}')])
            with self.assertRaises(RuntimeError):
                serve.prepare_node(run, "kind", name, name + "-control-plane", "plane:v1", "expected")
            self.assertEqual(run.call_count, count)

    def test_rollout_waits_for_one_ready_pod_before_exec(self):
        def pod(uid, ready="True", **fields):
            return {"metadata": {"uid": uid, "name": uid, **fields},
                    "status": {"phase": "Running", "conditions": [{"type": "Ready", "status": ready}]}}

        new = pod("new")
        old = pod("old", deletionTimestamp="2026-12-31T12:00:00Z")
        snapshots = iter([[old, new], [old], [pod("old")], [], [pod("new", "False")], [new]])
        commands = []

        def run(args, **kwargs):
            commands.append(args)
            if "pods" in args:
                data = {"items": next(snapshots)}
            elif "pvc" in args:
                data = {"metadata": {"uid": "claim"}, "status": {"phase": "Bound"}}
            elif "exec" in args:
                data = {"revision": "next", "units": {"settings": {"conditions": {"Applied": True, "Ready": True}}}}
            elif "configmap" in args:
                data = {"metadata": {"uid": "object"}, "data": {"message": "second"}}
            else:
                data = {}
            return subprocess.CompletedProcess(args, 0, json.dumps(data))

        with patch.object(serve.time, "sleep") as sleep:
            result = serve.ready(run, ["kubectl"], "second", previous_uid="old")
        self.assertEqual(result["pod"], "new")
        self.assertEqual(sleep.call_count, 5)
        self.assertEqual([cmd[cmd.index("exec") + 1] for cmd in commands if "exec" in cmd], ["new"])

    def test_only_a_new_pod_and_revision_with_the_original_uid_can_pass(self):
        first = {"claim": "disk", "pod": "a", "revision": "old", "object": "original"}
        second = {"claim": "disk", "pod": "b", "revision": "new", "object": "original"}
        serve.check_restart(first, second)
        for key, value in (("pod", "a"), ("revision", "old"), ("object", "replacement"), ("claim", "new")):
            with self.assertRaises(RuntimeError):
                serve.check_restart(first, {**second, key: value})

    def test_workload_role_cannot_delete_or_read_secrets(self):
        role, = [obj for obj in serve.resources() if obj["kind"] == "Role"]
        rule, = role["rules"]
        self.assertEqual(role["metadata"]["namespace"], "demo")
        self.assertEqual(rule["resources"], ["configmaps"])
        self.assertEqual(set(rule["verbs"]), {"create", "get", "watch", "patch"})

    def test_refusals_require_the_expected_cause(self):
        pod = {"spec": {}, "status": {"conditions": [
            {"type": "PodScheduled", "status": "False", "reason": "Unschedulable",
             "message": "insufficient memory"}]}}
        self.assertFalse(serve.refused("unenrolled", pod))
        pod["spec"]["nodeName"] = "wrong"
        with self.assertRaises(RuntimeError):
            serve.refused("unenrolled", pod)
        waiting = {"reason": "CreateContainerError", "message": "no such file: entrypoint"}
        pod["status"]["containerStatuses"] = [{"state": {"waiting": waiting}}]
        self.assertFalse(serve.refused("missing", pod))
        waiting["message"] = f"{serve.PROFILE}: no such file or directory"
        self.assertTrue(serve.refused("missing", pod))
        pod["status"]["containerStatuses"] = [{"state": {"terminated": {"exitCode": 0}}}]
        for scenario in ("missing", "incompatible"):
            with self.assertRaises(RuntimeError):
                serve.refused(scenario, pod)


class EnrollmentTests(unittest.TestCase):
    boot = "01234567-1234-1234-1234-123456789abc"

    def node(self, *, uid="original", version="1", labels=None, **changes):
        info = {"bootID": self.boot, "operatingSystem": "linux", "architecture": "amd64", **changes}
        return Mock(stdout=json.dumps({"metadata": {"name": "worker", "uid": uid,
                     "resourceVersion": version, "labels": labels or {}}, "status": {"nodeInfo": info}}))

    def test_only_the_verified_generation_gets_a_guarded_label(self):
        run = Mock(side_effect=[self.node(), self.node(version="3"), None])
        install = Mock(return_value=Mock(stdout=enrollment.SHA256))
        enrollment.enroll(run, ["kubectl"], "worker", install)
        command, data = install.call_args.args
        self.assertEqual(command[-1], self.boot)
        self.assertEqual(data, (serve.DEPLOY / Path(serve.PROFILE).name).read_text())
        self.assertEqual(json.loads(run.call_args.args[0][-1]), {"metadata": {
            "uid": "original", "resourceVersion": "3", "labels": {serve.LABEL: serve.VALUE}}})

    def test_wrong_platform_or_foreign_label_never_reaches_installer(self):
        install = Mock()
        for result in (self.node(architecture="arm64"), self.node(bootID="bad"),
                       self.node(labels={serve.LABEL: "another-profile"})):
            with self.assertRaises(RuntimeError):
                enrollment.enroll(Mock(return_value=result), ["kubectl"], "worker", install)
        install.assert_not_called()

    def test_no_label_after_replacement_reboot_or_concurrent_enrollment(self):
        for result in (self.node(uid="replacement"), self.node(bootID="aaaaaaa0" + self.boot[8:]),
                       self.node(labels={serve.LABEL: "another-profile"})):
            run = Mock(side_effect=[self.node(), result])
            with self.assertRaises(RuntimeError):
                enrollment.enroll(run, ["kubectl"], "worker", Mock(return_value=Mock(stdout=enrollment.SHA256)))
            self.assertEqual(run.call_count, 2)

    def test_failed_install_keeps_a_stale_label_revoked(self):
        node = self.node(labels={serve.LABEL: serve.VALUE})
        run = Mock(side_effect=[node, node, None])
        with self.assertRaises(RuntimeError):
            enrollment.enroll(run, ["kubectl"], "worker", Mock(return_value=Mock(stdout="wrong digest")))
        self.assertEqual(json.loads(run.call_args.args[0][-1])["metadata"]["labels"], {serve.LABEL: None})
        self.assertEqual(run.call_count, 3)

    def test_existing_verified_installation_avoids_label_churn(self):
        node = self.node(labels={serve.LABEL: serve.VALUE})
        run = Mock(side_effect=[node, node])
        enrollment.enroll(run, ["kubectl"], "worker", Mock(return_value=Mock(stdout=enrollment.SHA256)))
        self.assertEqual(run.call_count, 2)
        for call in run.call_args_list:
            self.assertEqual(call.args[0], ["kubectl", "get", "node", "worker", "-o", "json"])

    def test_failed_install_must_not_revoke_a_replacements_label(self):
        labels = {serve.LABEL: serve.VALUE}
        run = Mock(side_effect=[self.node(labels=labels), self.node(uid="new", labels=labels)])
        with self.assertRaises(RuntimeError):
            enrollment.enroll(run, ["kubectl"], "worker", Mock(return_value=Mock(stdout="wrong digest")))
        self.assertEqual(run.call_count, 2)

    def test_ssh_uses_explicit_inventory_and_no_cluster_credentials(self):
        config = Path(__file__).resolve()
        args = ["enroll", "--kubeconfig", str(config), "--context", "provision",
                "--node", "worker", "--ssh-host", "trusted-inventory-alias"]
        replies = [self.node(), Mock(stdout=enrollment.SHA256), self.node(), None]
        with patch.object(sys, "argv", args), patch.object(subprocess, "run", side_effect=replies) as run:
            with patch("builtins.print"):
                enrollment.main()
        for index in (0, 2, 3):
            self.assertEqual(run.call_args_list[index].args[0][:5],
                             ["kubectl", "--kubeconfig", str(config), "--context", "provision"])
        ssh = run.call_args_list[1]
        self.assertEqual(ssh.args[0][-2], "trusted-inventory-alias")
        self.assertIn("-oStrictHostKeyChecking=yes", ssh.args[0])
        self.assertNotIn(str(config), " ".join(ssh.args[0]))
        self.assertEqual(ssh.kwargs["input"], (serve.DEPLOY / Path(serve.PROFILE).name).read_text())
