"""Opt-in normal-binary characterization; synthetic data, no provider actions.

Build first, then run: python3 tests/desktop_launch.py
Requires a graphical session, Python GI and the AT-SPI 2 introspection package.
Does not replace target-login/notification acceptance.
"""

import hashlib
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


def descendants(node):
    if node is None:
        return
    yield node
    for index in range(node.get_child_count()):
        yield from descendants(node.get_child_at_index(index))


def wait_for(operation):
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        try:
            value = operation()
            if value:
                return value
        except GLib.Error:
            # Search replaces accessible rows; retry a snapshot invalidated mid-walk.
            pass
        time.sleep(0.05)
    raise AssertionError("Desktop condition was not met within eight seconds")


class DesktopLaunch(unittest.TestCase):
    def test_existing_and_manual_themes_survive_normal_binary_restart(self):
        binary = Path(os.environ.get("CARNET_ECHO_TEST_BINARY", str(
            Path(__file__).resolve().parents[1] / "target/debug/carnet-echo"))).resolve()
        self.assertTrue(binary.is_file(), "Run cargo build --locked first")
        with tempfile.TemporaryDirectory(prefix="carnet-launch-") as temporary:
            root = Path(temporary)
            notes = root / "notes"
            notes.mkdir()
            source = notes / "synthetic.md"
            original = b"# Synthetic launch\n\nFixture only.\n"
            source.write_bytes(original)
            state = root / "data/carnet-echo/themes.json"
            state.parent.mkdir(parents=True)
            state.write_text(json.dumps([1, {
                str(source): [list(hashlib.sha256(original).digest()), ["ExistingFixture"]]
            }]))
            env = dict(os.environ, XDG_DATA_HOME=str(root / "data"),
                       XDG_CONFIG_HOME=str(root / "config"), HOME=str(root),
                       GTK_A11Y="atspi")
            env.pop("CARNET_ECHO_LIVE_GUI", None)
            for run in range(2):
                diagnostics = tempfile.TemporaryFile(mode="w+")
                process = subprocess.Popen([str(binary), str(notes)], env=env,
                                           stdout=diagnostics, stderr=diagnostics)
                try:
                    def app_for_pid():
                        desktop = Atspi.get_desktop(0)
                        return next((node for node in descendants(desktop)
                                     if node.get_role_name() == "application"
                                     and node.get_process_id() == process.pid), None)

                    app = wait_for(app_for_pid)

                    def find(role, name=None):
                        return next((node for node in descendants(app)
                                     if node.get_role_name() == role
                                     and (name is None or node.get_name() == name)), None)

                    wait_for(lambda: find("frame", f"Carnet Écho — {notes}"))
                    query = wait_for(lambda: find("entry", "GtkSearchEntry"))
                    for theme in (["ExistingFixture"] if run == 0 else
                                  ["ExistingFixture", "AddedFixture"]):
                        self.assertTrue(query.get_editable_text_iface().set_text_contents("NoSuchFixture"))
                        wait_for(lambda: find("label", "Aucune session trouvée"))
                        wait_for(lambda: find("label", "Synthetic launch") is None)
                        self.assertTrue(query.get_editable_text_iface().set_text_contents(theme))
                        wait_for(lambda: find("label", "1 session trouvée"))
                        wait_for(lambda: find("label", "Synthetic launch"))
                        wait_for(lambda: next((node for node in descendants(app)
                            if node.get_role_name() == "label"
                            and node.get_name().startswith("Thèmes acceptés : ")
                            and theme in node.get_name()), None))
                    if run == 0:
                        query.get_editable_text_iface().set_text_contents("")
                        wait_for(lambda: find("list item"))
                        listing = find("list")
                        self.assertTrue(listing.get_selection_iface().select_child(0))
                        button = wait_for(lambda: find("push button", "Ajouter des thèmes manuellement…"))
                        self.assertTrue(button.get_action_iface().do_action(0))
                        dialog = wait_for(lambda: find("dialog", "Ajouter des thèmes manuellement"))
                        editor = next(node for node in descendants(dialog)
                                      if node.get_role_name() == "text")
                        self.assertTrue(editor.get_editable_text_iface().set_text_contents("AddedFixture"))

                        add = wait_for(lambda: next((node for node in descendants(dialog)
                                   if node.get_role_name() == "push button"
                                   and node.get_name() in ("Ajouter", "Ajouter Ajouter")), None))
                        self.assertTrue(add.get_action_iface().do_action(0))
                        wait_for(lambda: "AddedFixture" in state.read_text())
                    self.assertEqual(source.read_bytes(), original)
                    self.assertEqual(set(notes.iterdir()), {source})
                except Exception:
                    diagnostics.seek(0)
                    print("Application diagnostics:", diagnostics.read())
                    raise
                finally:
                    process.terminate()
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=5)
                    diagnostics.close()
            self.assertEqual(set(state.parent.iterdir()), {state})


if __name__ == "__main__":
    unittest.main()
