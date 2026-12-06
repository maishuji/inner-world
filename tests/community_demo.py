"""Opt-in AT-SPI test of the normal binary's disposable Community demo.

Build the application first, then run:
    python3 tests/community_demo.py

Requires Python 3, PyGObject, AT-SPI 2 introspection, and a graphical session
with accessibility enabled. Override CARNET_ECHO_TEST_BINARY to select a
specific normal application binary. No provider actions or real corpus data
are used; all HOME/XDG state and the supplied demo directory are temporary.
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


OPENING = "Ouverture : I have been thinking about how small daily rituals shape a place."
REPLY = "Réponse choisie : I see it differently."
STORE_NAME = "community-demo-thread.json"
WAIT_SECONDS = 10


def descendants(node):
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


class CommunityDemo(unittest.TestCase):
    def test_supplied_reply_survives_restart_and_discard_resets_demo(self):
        project = Path(__file__).resolve().parents[1]
        binary = Path(
            os.environ.get(
                "CARNET_ECHO_TEST_BINARY", str(project / "target/debug/carnet-echo")
            )
        ).resolve()
        self.assertTrue(binary.is_file(), f"Build the normal binary first: {binary}")

        with tempfile.TemporaryDirectory(prefix="carnet-community-demo-") as temporary:
            root = Path(temporary).resolve()
            demo = root / "demo"
            demo.mkdir()
            data_home = root / "data"
            config_home = root / "config"
            cache_home = root / "cache"
            for directory in (data_home, config_home, cache_home):
                directory.mkdir()
            store = demo / STORE_NAME
            self.assertEqual(list(demo.iterdir()), [])

            env = dict(os.environ)
            env.update(
                HOME=str(root / "home"),
                XDG_DATA_HOME=str(data_home),
                XDG_CONFIG_HOME=str(config_home),
                XDG_CACHE_HOME=str(cache_home),
                GTK_A11Y="atspi",
            )
            (root / "home").mkdir()
            env.pop("CARNET_ECHO_LIVE_GUI", None)
            env.pop("CARNET_ECHO_NOTE", None)
            env.pop("CARNET_ECHO_THEME", None)

            for run in range(2):
                diagnostics = tempfile.TemporaryFile(mode="w+")
                process = subprocess.Popen(
                    [str(binary), "--community-demo", str(demo)],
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

                    wait_for(
                        lambda: find("frame", "Carnet Echo — démonstration Community"),
                        process,
                        diagnostics,
                    )
                    wait_for(lambda: find("label", OPENING), process, diagnostics)
                    wait_for(
                        lambda: find(
                            "label", "Persona simulée : persona:synthetic-01"
                        ),
                        process,
                        diagnostics,
                    )
                    buttons = {
                        "agree": wait_for(
                            lambda: find("push button", "Je suis d’accord"),
                            process,
                            diagnostics,
                        ),
                        "disagree": wait_for(
                            lambda: find("push button", "Je ne suis pas d’accord"),
                            process,
                            diagnostics,
                        ),
                        "ask": wait_for(
                            lambda: find("push button", "Peux-tu préciser ?"),
                            process,
                            diagnostics,
                        ),
                    }
                    discard = wait_for(
                        lambda: find(
                            "push button", "Supprimer le fil de démonstration et recommencer"
                        ),
                        process,
                        diagnostics,
                    )

                    if run == 0:
                        for button in buttons.values():
                            self.assertTrue(self._is_sensitive(button))
                        self.assertTrue(buttons["disagree"].get_action_iface().do_action(0))
                        wait_for(lambda: find("label", REPLY), process, diagnostics)
                        self.assertTrue(store.is_file(), "supplied reply creates the demo store")
                        persisted = json.loads(store.read_text(encoding="utf-8"))
                        self.assertEqual(persisted["reply"], "disagree")
                        self.assertEqual(
                            persisted["reply_turn_id"], "turn:owner-reply-01"
                        )
                        self.assertEqual(set(demo.iterdir()), {store})
                    else:
                        wait_for(lambda: find("label", REPLY), process, diagnostics)
                        for button in buttons.values():
                            wait_for(
                                lambda button=button: not self._is_sensitive(button),
                                process,
                                diagnostics,
                            )
                        before_discard = store.read_bytes()
                        self.assertTrue(discard.get_action_iface().do_action(0))
                        wait_for(lambda: find("dialog", "Confirmer la suppression"), process, diagnostics)
                        self.assertEqual(store.read_bytes(), before_discard)
                        cancel = wait_for(lambda: find("push button", "Annuler") or find("push button", "Annuler Annuler"), process, diagnostics)
                        self.assertTrue(cancel.get_action_iface().do_action(0))
                        wait_for(lambda: find("dialog", "Confirmer la suppression") is None, process, diagnostics)
                        self.assertEqual(store.read_bytes(), before_discard)
                        self.assertIsNotNone(find("label", REPLY))
                        wait_for(lambda: self._is_sensitive(discard), process, diagnostics)
                        self.assertTrue(discard.get_action_iface().do_action(0))
                        wait_for(lambda: find("dialog", "Confirmer la suppression"), process, diagnostics)
                        confirm = wait_for(lambda: find("push button", "Supprimer") or find("push button", "Supprimer Supprimer"), process, diagnostics)
                        self.assertTrue(confirm.get_action_iface().do_action(0))
                        wait_for(lambda: find("dialog", "Confirmer la suppression") is None, process, diagnostics)
                        wait_for(lambda: find("label", OPENING), process, diagnostics)
                        wait_for(lambda: find("label", "Aucune réponse choisie."), process, diagnostics)
                        wait_for(
                            lambda: all(self._is_sensitive(button) for button in buttons.values()),
                            process,
                            diagnostics,
                        )
                        reset = json.loads(store.read_text(encoding="utf-8"))
                        self.assertIsNone(reset["reply"])
                        self.assertIsNone(reset["reply_turn_id"])
                        self.assertEqual(set(demo.iterdir()), {store})
                        self.assertFalse((data_home / "carnet-echo").exists())
                except Exception:
                    diagnostics.seek(0)
                    print("Application diagnostics:", diagnostics.read())
                    raise
                finally:
                    self._stop_process(process)
                    diagnostics.close()

            self.assertEqual(set(demo.iterdir()), {store})
            self.assertFalse((data_home / "carnet-echo").exists())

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
    def _is_sensitive(node):
        return node.get_state_set().contains(Atspi.StateType.SENSITIVE)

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
