"""Refuse unpinned images, foreign nodes and false recovery successes."""
import importlib.util
from pathlib import Path
import subprocess
import unittest
from unittest.mock import Mock

spec = importlib.util.spec_from_file_location("kind_serve", Path(__file__).parents[1] / "kind_serve.py")
serve = importlib.util.module_from_spec(spec)
spec.loader.exec_module(serve)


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
