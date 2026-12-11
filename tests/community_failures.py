"""Opt-in AT-SPI and CLI tests for Community demo startup failures.

Build the normal application binary first, then run:
    python3 tests/community_failures.py

Requires Python 3, PyGObject, AT-SPI 2 introspection, and a graphical session
with accessibility enabled for the malformed-store test. Override
CARNET_ECHO_TEST_BINARY to select a specific normal application binary. These
tests use temporary HOME/XDG directories and synthetic bytes only; they do not
use providers, credentials, or corpus data.
"""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import unittest

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402


STORE_NAME = "community-demo-thread.json"
POLICY_NAME = "community-demo-permissions.json"
ERROR_TITLE = "Carnet Echo — erreur de démonstration"
ERROR_RECOVERY = "Préservez-le ou choisissez un autre dossier temporaire."
WAIT_SECONDS = 10


def descendants(node):
    if node is None:
        return
    yield node
    for index in range(node.get_child_count()):
        yield from descendants(node.get_child_at_index(index))


def wait_for(operation, process, diagnostics):
    deadline = time.monotonic() + WAIT_SECONDS
    while time.monotonic() < deadline:
        if process.poll() is not None:
            diagnostics.seek(0)
            raise AssertionError(
                f"Application exited with {process.returncode}: {diagnostics.read()}"
            )
        try:
            value = operation()
            if value:
                return value
        except GLib.Error:
            # GTK can replace accessibles between traversal and inspection.
            pass
        time.sleep(0.05)
    raise AssertionError(f"Desktop condition was not met within {WAIT_SECONDS} seconds")


class CommunityFailures(unittest.TestCase):
    def setUp(self):
        project = Path(__file__).resolve().parents[1]
        self.binary = Path(
            os.environ.get(
                "CARNET_ECHO_TEST_BINARY", str(project / "target/debug/carnet-echo")
            )
        ).resolve()
        self.assertTrue(self.binary.is_file(), f"Build the normal binary first: {self.binary}")

    def test_malformed_store_shows_path_and_recovery_without_modification(self):
        with tempfile.TemporaryDirectory(prefix="carnet-community-failure-") as temporary:
            root = Path(temporary).resolve()
            demo = root / "demo"
            demo.mkdir()
            store = demo / STORE_NAME
            policy = demo / POLICY_NAME
            policy.write_text(json.dumps({
                "version": 4,
                "shared_interests": {"daily_rituals": True},
                "personas": {"persona:synthetic-01": {
                    "nickname": "Rook", "admitted": True, "may_post": True,
                    "may_interrupt": False, "block": "none",
                }},
                "next_contact_id": 0,
                "pending": [],
                "introduction": {
                    "proposal_id": "introduction:synthetic-rook-kit-01",
                    "introducer": "persona:synthetic-01",
                    "subject": "persona:synthetic-02", "terms_version": 1,
                    "state": "NotOffered",
                },
            }), encoding="utf-8")
            original = b"not valid JSON\x00\xff\n"
            store.write_bytes(original)

            env = self._isolated_environment(root)
            env["GTK_A11Y"] = "atspi"
            diagnostics = tempfile.TemporaryFile(mode="w+")
            process = subprocess.Popen(
                [str(self.binary), "--community-demo", str(demo)],
                env=env,
                stdout=diagnostics,
                stderr=diagnostics,
            )
            try:
                app = wait_for(
                    lambda: self._application_for_pid(process.pid), process, diagnostics
                )

                def find(role, name=None):
                    return next(
                        (
                            node
                            for node in descendants(app)
                            if node.get_role_name() == role
                            and (name is None or node.get_name() == name)
                        ),
                        None,
                    )

                wait_for(lambda: find("frame", ERROR_TITLE), process, diagnostics)
                path_message = f"l’emplacement exact {store}"
                wait_for(
                    lambda: next(
                        (
                            node
                            for node in descendants(app)
                            if node.get_role_name() == "label"
                            and path_message in node.get_name()
                            and ERROR_RECOVERY in node.get_name()
                        ),
                        None,
                    ),
                    process,
                    diagnostics,
                )
                self.assertEqual(store.read_bytes(), original)
                self.assertEqual(set(demo.iterdir()), {store, policy})

                close = wait_for(lambda: find("push button", "Fermer"), process, diagnostics)
                self.assertTrue(close.get_action_iface().do_action(0))
                self.assertEqual(process.wait(timeout=WAIT_SECONDS), 0)
                self.assertEqual(store.read_bytes(), original)
                self.assertEqual(set(demo.iterdir()), {store, policy})
            except Exception:
                diagnostics.seek(0)
                print("Application diagnostics:", diagnostics.read())
                raise
            finally:
                self._stop_process(process)
                diagnostics.close()

    def test_malformed_policy_shows_error_without_modifying_policy_or_thread(self):
        with tempfile.TemporaryDirectory(prefix="carnet-community-policy-failure-") as temporary:
            root = Path(temporary).resolve()
            demo = root / "demo"
            demo.mkdir()
            store = demo / STORE_NAME
            policy = demo / POLICY_NAME
            thread_bytes = b"existing synthetic thread bytes\x00\xff\n"
            policy_bytes = b'{"version":1,"personas":{}} trailing\n'
            store.write_bytes(thread_bytes)
            policy.write_bytes(policy_bytes)

            env = self._isolated_environment(root)
            env["GTK_A11Y"] = "atspi"
            diagnostics = tempfile.TemporaryFile(mode="w+")
            process = subprocess.Popen(
                [str(self.binary), "--community-demo", str(demo)],
                env=env,
                stdout=diagnostics,
                stderr=diagnostics,
            )
            try:
                app = wait_for(lambda: self._application_for_pid(process.pid), process, diagnostics)

                def find(role, name=None):
                    return next(
                        (node for node in descendants(app)
                         if node.get_role_name() == role
                         and (name is None or node.get_name() == name)),
                        None,
                    )

                wait_for(lambda: find("frame", ERROR_TITLE), process, diagnostics)
                path_message = f"l’emplacement exact {policy}"
                wait_for(
                    lambda: next(
                        (node for node in descendants(app)
                         if node.get_role_name() == "label"
                         and path_message in node.get_name()
                         and ERROR_RECOVERY in node.get_name()),
                        None,
                    ),
                    process,
                    diagnostics,
                )
                self.assertFalse(find("label", "Ouverture : I have been thinking about how small daily rituals shape a place."))
                self.assertEqual(policy.read_bytes(), policy_bytes)
                self.assertEqual(store.read_bytes(), thread_bytes)
                self.assertEqual(set(demo.iterdir()), {store, policy})
                close = wait_for(lambda: find("push button", "Fermer"), process, diagnostics)
                self.assertTrue(close.get_action_iface().do_action(0))
                self.assertEqual(process.wait(timeout=WAIT_SECONDS), 0)
                self.assertEqual(policy.read_bytes(), policy_bytes)
                self.assertEqual(store.read_bytes(), thread_bytes)
            except Exception:
                diagnostics.seek(0)
                print("Application diagnostics:", diagnostics.read())
                raise
            finally:
                self._stop_process(process)
                diagnostics.close()

    def test_invalid_cli_arguments_exit_two_without_display_or_filesystem_changes(self):
        with tempfile.TemporaryDirectory(prefix="carnet-community-cli-") as temporary:
            root = Path(temporary).resolve()
            missing = root / "must-not-be-created"
            demo = root / "existing"
            demo.mkdir()
            env = self._isolated_environment(root)
            env.pop("DISPLAY", None)
            env.pop("WAYLAND_DISPLAY", None)

            cases = (
                ("missing directory", [str(self.binary), "--community-demo", str(missing)]),
                ("extra demo argument", [str(self.binary), "--community-demo", str(demo), "extra"]),
            )
            for name, command in cases:
                with self.subTest(case=name):
                    result = subprocess.run(
                        command,
                        env=env,
                        capture_output=True,
                        text=True,
                        timeout=WAIT_SECONDS,
                        check=False,
                    )
                    self.assertEqual(result.returncode, 2, result.stderr)
                    self.assertTrue(result.stderr.strip(), "expected a CLI error message")
                    self.assertFalse(missing.exists())
                    self.assertEqual(list(demo.iterdir()), [])
                    self.assertEqual(
                        {path.name for path in root.iterdir()},
                        {"existing", "home", "data", "config", "cache"},
                    )

    @staticmethod
    def _isolated_environment(root):
        home = root / "home"
        data_home = root / "data"
        config_home = root / "config"
        cache_home = root / "cache"
        for directory in (home, data_home, config_home, cache_home):
            directory.mkdir()
        env = dict(os.environ)
        env.update(
            HOME=str(home),
            XDG_DATA_HOME=str(data_home),
            XDG_CONFIG_HOME=str(config_home),
            XDG_CACHE_HOME=str(cache_home),
        )
        for name in (
            "CARNET_ECHO_LIVE_GUI", "CARNET_ECHO_NOTE", "CARNET_ECHO_THEME",
            "OPENAI_API_KEY", "ANTHROPIC_API_KEY", "CODEX_API_KEY", "GEMINI_API_KEY",
        ):
            env.pop(name, None)
        return env

    @staticmethod
    def _application_for_pid(pid):
        desktop = Atspi.get_desktop(0)
        return next(
            (
                node
                for node in descendants(desktop)
                if node.get_role_name() == "application" and node.get_process_id() == pid
            ),
            None,
        )

    @staticmethod
    def _stop_process(process):
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)


if __name__ == "__main__":
    unittest.main()
