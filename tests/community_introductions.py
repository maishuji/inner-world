"""Bounded AT-SPI tests for the explicit synthetic Community introduction.

Build the normal binary first, then run:
    python3 tests/community_introductions.py

Requires Python 3, PyGObject, AT-SPI 2 introspection, and a graphical session.
All trials use disposable policy/thread files and isolated HOME/XDG state. They
never invoke a provider or read real notes. Override CARNET_ECHO_TEST_BINARY
when the normal binary is not at target/debug/carnet-echo.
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


WAIT_SECONDS = 10
STORE_NAME = "community-demo-thread.json"
POLICY_NAME = "community-demo-permissions.json"
WINDOW_TITLE = "Carnet Echo — démonstration Community"
CONSULT = "Consulter l’introduction Rook → Kit"
ACCEPT = "Accepter l’introduction Rook → Kit"
DECLINE = "Refuser l’introduction Rook → Kit"
CLOSE_UNANSWERED = "Fermer sans répondre"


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


class CommunityIntroductions(unittest.TestCase):
    def setUp(self):
        project = Path(__file__).resolve().parents[1]
        self.binary = Path(os.environ.get(
            "CARNET_ECHO_TEST_BINARY", str(project / "target/debug/carnet-echo")
        )).resolve()
        self.assertTrue(self.binary.is_file(), f"Build the normal binary first: {self.binary}")

    def test_consult_is_explicit_and_unanswered_close_does_not_admit_kit(self):
        with self._trial() as (root, demo, policy, store, env):
            with self._running(demo, env) as ui:
                self.assertIsNone(ui.find("dialog", "Introduction simulée — Rook présente Kit"))
                self.assertEqual(json.loads(policy.read_text())["introduction"]["state"], "NotOffered")
                thread_before = store.read_bytes()
                self.assertTrue(ui.click(CONSULT))
                dialog = ui.wait(lambda: ui.find("dialog", "Introduction simulée — Rook présente Kit"))
                self.assertIn("Aucune conversation n’est créée.", ui.text(dialog))
                self.assertTrue(ui.click(CLOSE_UNANSWERED, within=dialog))
                ui.wait(lambda: ui.find("dialog", "Introduction simulée — Rook présente Kit") is None)
                persisted = json.loads(policy.read_text())
                self.assertEqual(persisted["introduction"]["state"], "Pending")
                self.assertNotIn("persona:synthetic-02", persisted["personas"])
                self.assertEqual(store.read_bytes(), thread_before, "closing unanswered must not change the thread")
                self.assertEqual({path.name for path in demo.iterdir()}, {POLICY_NAME, STORE_NAME})
                self.assertFalse((root / "data/carnet-echo").exists())

    def test_decline_is_terminal_and_does_not_repeat_after_restart(self):
        with self._trial() as (_, demo, policy, store, env):
            with self._running(demo, env) as ui:
                thread_before = store.read_bytes()
                self.assertTrue(ui.click(CONSULT))
                dialog = ui.wait(lambda: ui.find("dialog", "Introduction simulée — Rook présente Kit"))
                self.assertTrue(ui.click(DECLINE, within=dialog))
                ui.wait(lambda: ui.find("label", "Introduction refusée."))
                rejected = json.loads(policy.read_text())
                self.assertEqual(rejected["introduction"]["state"], "Declined")
                self.assertNotIn("persona:synthetic-02", rejected["personas"])
                self.assertEqual(store.read_bytes(), thread_before)
            with self._running(demo, env) as ui:
                self.assertEqual(json.loads(policy.read_text())["introduction"]["state"], "Declined")
                self.assertFalse(ui.click(CONSULT))
                self.assertIsNone(ui.find("dialog", "Introduction simulée — Rook présente Kit"))
                self.assertNotIn("persona:synthetic-02", json.loads(policy.read_text())["personas"])
                self.assertEqual(store.read_bytes(), thread_before)

    def test_accept_admits_kit_while_daily_rituals_are_off_without_thread_creation(self):
        with self._trial(daily_rituals=False) as (_, demo, policy, store, env):
            with self._running(demo, env) as ui:
                self.assertFalse(store.exists(), "daily-rituals-off startup must not create a thread")
                self.assertTrue(ui.click(CONSULT))
                dialog = ui.wait(lambda: ui.find("dialog", "Introduction simulée — Rook présente Kit"))
                self.assertNotIn("persona:synthetic-02", json.loads(policy.read_text())["personas"])
                self.assertTrue(ui.click(ACCEPT, within=dialog))
                ui.wait(lambda: ui.find("label", "Introduction acceptée."))
                accepted = json.loads(policy.read_text())
                self.assertEqual(accepted["introduction"]["state"], "Accepted")
                self.assertEqual(accepted["personas"]["persona:synthetic-02"], {
                    "nickname": "Kit", "admitted": True, "may_post": True,
                    "may_interrupt": False, "block": "none",
                })
                self.assertFalse(accepted["shared_interests"]["daily_rituals"])
                self.assertFalse(store.exists(), "accepting an introduction while off must not create a thread")
                self.assertEqual({path.name for path in demo.iterdir()}, {POLICY_NAME})

    def test_stale_displayed_intent_cannot_admit_kit(self):
        with self._trial() as (_, demo, policy, store, env):
            with self._running(demo, env) as ui:
                thread_before = store.read_bytes()
                self.assertTrue(ui.click(CONSULT))
                dialog = ui.wait(lambda: ui.find("dialog", "Introduction simulée — Rook présente Kit"))
                displayed_policy = json.loads(policy.read_text())
                displayed_policy["personas"]["persona:synthetic-01"]["may_post"] = False
                policy.write_text(json.dumps(displayed_policy), encoding="utf-8")
                changed_bytes = policy.read_bytes()
                self.assertTrue(ui.click(ACCEPT, within=dialog))
                ui.wait(lambda: next((node for node in descendants(ui.app)
                    if node.get_role_name() == "label"
                    and "Impossible de confirmer la décision" in node.get_name()), None))
                self.assertEqual(policy.read_bytes(), changed_bytes)
                fresh = json.loads(changed_bytes)
                self.assertEqual(fresh["introduction"]["state"], "Pending")
                self.assertNotIn("persona:synthetic-02", fresh["personas"])
                self.assertEqual(store.read_bytes(), thread_before)
                self.assertEqual({path.name for path in demo.iterdir()}, {POLICY_NAME, STORE_NAME})

    @staticmethod
    def _trial(daily_rituals=True):
        class Trial:
            def __enter__(self):
                self.temporary = tempfile.TemporaryDirectory(prefix="carnet-community-intro-")
                root = Path(self.temporary.name).resolve()
                demo = root / "demo"
                demo.mkdir()
                home, data, config, cache = (root / name for name in ("home", "data", "config", "cache"))
                for directory in (home, data, config, cache):
                    directory.mkdir()
                policy = demo / POLICY_NAME
                policy.write_text(json.dumps({
                    "version": 4,
                    "shared_interests": {"daily_rituals": daily_rituals},
                    "personas": {
                        "persona:synthetic-01": {
                            "nickname": "Rook", "admitted": True, "may_post": True,
                            "may_interrupt": False, "block": "none",
                        }
                    },
                    "next_contact_id": 0,
                    "pending": [],
                    "introduction": {
                        "proposal_id": "introduction:synthetic-rook-kit-01",
                        "introducer": "persona:synthetic-01",
                        "subject": "persona:synthetic-02",
                        "terms_version": 1,
                        "state": "NotOffered",
                    },
                }), encoding="utf-8")
                env = dict(os.environ, HOME=str(home), XDG_DATA_HOME=str(data),
                           XDG_CONFIG_HOME=str(config), XDG_CACHE_HOME=str(cache), GTK_A11Y="atspi")
                for name in ("CARNET_ECHO_LIVE_GUI", "CARNET_ECHO_NOTE", "CARNET_ECHO_THEME",
                             "OPENAI_API_KEY", "ANTHROPIC_API_KEY", "CODEX_API_KEY", "GEMINI_API_KEY"):
                    env.pop(name, None)
                return root, demo, policy, demo / STORE_NAME, env

            def __exit__(self, *exc):
                self.temporary.cleanup()

        return Trial()

    class _UI:
        def __init__(self, process, diagnostics):
            self.process = process
            self.diagnostics = diagnostics
            self.app = wait_for(lambda: self._application_for_pid(process.pid), process, diagnostics)
            self.wait(lambda: self.find("frame", WINDOW_TITLE))

        def find(self, role, name=None):
            return next((node for node in descendants(self.app)
                         if node.get_role_name() == role
                         and (name is None or node.get_name() == name)), None)

        def wait(self, operation):
            return wait_for(operation, self.process, self.diagnostics)

        def click(self, name, within=None):
            candidates = list(descendants(within)) if within is not None else []
            candidates.extend(descendants(self.app))
            node = next((item for item in candidates if item.get_role_name() == "push button"
                         and item.get_name() in (name, f"{name} {name}")), None)
            return bool(node and node.get_action_iface().do_action(0))

        @staticmethod
        def text(node):
            return " ".join(item.get_name() or "" for item in descendants(node))

        @staticmethod
        def _application_for_pid(pid):
            desktop = Atspi.get_desktop(0)
            return next((node for node in descendants(desktop)
                         if node.get_role_name() == "application"
                         and node.get_process_id() == pid), None)

    from contextlib import contextmanager

    @contextmanager
    def _running(self, demo, env):
        diagnostics = tempfile.TemporaryFile(mode="w+")
        process = subprocess.Popen([str(self.binary), "--community-demo", str(demo)], env=env,
                                   stdout=diagnostics, stderr=diagnostics)
        try:
            yield self._UI(process, diagnostics)
        except Exception:
            diagnostics.seek(0)
            print("Application diagnostics:", diagnostics.read())
            raise
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)
            diagnostics.close()


if __name__ == "__main__":
    unittest.main()
