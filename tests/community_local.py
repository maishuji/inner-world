"""Normal-binary regression coverage for the in-memory local community UI.

Build the normal binary first, then run through the private desktop runner:
    python3 .github/scripts/run_desktop_tests.py tests/community_local.py

Requires the runner's Linux graphical session, Python GI, and AT-SPI support.
No provider is called: synthetic text is only entered and then discarded.
"""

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
WINDOW_TITLE = "Carnet Echo — communauté locale"
DRAFT = "Synthetic draft only; never send this text."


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
            # GTK may replace accessibles between traversal and inspection.
            pass
        time.sleep(0.05)
    raise AssertionError(f"Desktop condition was not met within {WAIT_SECONDS} seconds")


class CommunityLocal(unittest.TestCase):
    def setUp(self):
        project = Path(__file__).resolve().parents[1]
        self.binary = Path(os.environ.get(
            "CARNET_ECHO_TEST_BINARY", str(project / "target/debug/carnet-echo")
        )).resolve()
        self.assertTrue(self.binary.is_file(), f"Build the normal binary first: {self.binary}")

    def test_disclosure_controls_empty_send_draft_discard_and_blank_restart(self):
        with tempfile.TemporaryDirectory(prefix="carnet-community-local-") as temporary:
            root = Path(temporary)
            directories = {name: root / name
                           for name in ("home", "data", "config", "cache")}
            for directory in directories.values():
                directory.mkdir(mode=0o700)
            env = dict(os.environ)
            for key, value in {
                "HOME": directories["home"],
                "XDG_DATA_HOME": directories["data"],
                "XDG_CONFIG_HOME": directories["config"],
                "XDG_CACHE_HOME": directories["cache"],
                "GTK_A11Y": "atspi",
            }.items():
                env[key] = str(value)
            for key in ("CARNET_ECHO_LIVE_GUI", "CARNET_ECHO_NOTE", "CARNET_ECHO_THEME",
                        "CARNET_ECHO_TEST_BINARY", "OPENAI_API_KEY", "ANTHROPIC_API_KEY",
                        "CODEX_API_KEY", "GEMINI_API_KEY"):
                env.pop(key, None)

            diagnostics = tempfile.TemporaryFile(mode="w+")
            process = None
            try:
                for run in range(2):
                    process = subprocess.Popen([str(self.binary), "--community-local"], env=env,
                                               stdout=diagnostics, stderr=diagnostics)
                    try:
                        ui = self._UI(process, diagnostics)
                        window = ui.wait(lambda: ui.find("frame", WINDOW_TITLE))
                        disclosure = ui.text(window)
                        for phrase in ("Rook est une persona artificielle, pas une personne réelle.",
                                       "Cette conversation reste en mémoire de session",
                                       "sera perdue à la fermeture",
                                       "Aucune bibliothèque Carnet Echo",
                                       "aucun fournisseur distant",
                                       "Rien n’est envoyé avant que vous choisissiez Envoyer"):
                            self.assertIn(phrase, disclosure)

                        transcript = ui.find("text", "Transcription de la conversation")
                        composer = ui.find("text", "Composer un message")
                        self.assertIsNotNone(transcript, "accessible transcript must be present")
                        self.assertIsNotNone(composer, "accessible message composer must be present")
                        for name in ("Envoyer le message à Rook",
                                     "Annuler la génération en cours",
                                     "Effacer et commencer une nouvelle conversation",
                                     "Quitter Carnet Echo"):
                            self.assertIsNotNone(ui.find("push button", name),
                                                 f"accessible button {name!r} must be present")

                        self.assertTrue(ui.click("Envoyer le message à Rook"))
                        ui.wait(lambda: ui.find_label("Écrivez un message avant de l’envoyer."))
                        self.assertEqual(ui.editable_text(transcript), "")
                        self.assertEqual(ui.editable_text(composer), "")

                        self.assertTrue(composer.get_editable_text_iface().set_text_contents(DRAFT))
                        self.assertEqual(ui.editable_text(composer), DRAFT)
                        self.assertEqual(ui.editable_text(transcript), "", "draft must not become a turn")
                        self.assertTrue(ui.click("Effacer et commencer une nouvelle conversation"))
                        ui.wait(lambda: ui.find_label("Nouvelle conversation. Rien n’a été envoyé."))
                        self.assertEqual(ui.editable_text(composer), "", "New must discard draft")
                        self.assertEqual(ui.editable_text(transcript), "")
                        self.assertTrue(composer.get_editable_text_iface().set_text_contents(DRAFT))
                        self.assertTrue(ui.click("Quitter Carnet Echo"))
                        self.assertEqual(process.wait(timeout=5), 0)
                    except Exception:
                        diagnostics.seek(0)
                        print("Application diagnostics:", diagnostics.read())
                        raise
                    finally:
                        self._stop(process)
                        process = None

                # GTK/IBus/Mesa may create their own directories and shader caches.
                # Check app-owned state and the synthetic draft, not all toolkit writes.
                for name in ("home", "data", "config", "cache"):
                    self.assertFalse((directories[name] / "carnet-echo").exists(),
                                     f"local UI must not create Carnet Echo state in {name}")
                    for path in directories[name].rglob("*"):
                        if path.is_file():
                            self.assertNotIn(DRAFT.encode(), path.read_bytes(),
                                             f"draft persisted in {path}")
            finally:
                if process is not None:
                    self._stop(process)
                diagnostics.close()

    @staticmethod
    def _stop(process):
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)

    class _UI:
        def __init__(self, process, diagnostics):
            self.process = process
            self.diagnostics = diagnostics
            self.app = wait_for(lambda: self._application_for_pid(process.pid), process, diagnostics)

        def find(self, role, name=None):
            return next((node for node in descendants(self.app)
                         if node.get_role_name() == role
                         and (name is None or node.get_name() == name)), None)

        def find_label(self, fragment):
            return next((node.get_name() for node in descendants(self.app)
                         if node.get_role_name() == "label"
                         and fragment in (node.get_name() or "")), None)

        def wait(self, operation):
            return wait_for(operation, self.process, self.diagnostics)

        def click(self, name):
            button = self.find("push button", name)
            self.assert_accessible(button, name)
            if not button.get_action_iface().do_action(0):
                raise AssertionError(f"AT-SPI action failed for {name!r}")
            return True

        @staticmethod
        def assert_accessible(button, name):
            if button is None:
                raise AssertionError(f"No accessible button named {name!r}")

        @staticmethod
        def text(node):
            return " ".join(item.get_name() or "" for item in descendants(node))

        @staticmethod
        def editable_text(node):
            return node.get_text_iface().get_text(0, -1)

        @staticmethod
        def _application_for_pid(pid):
            desktop = Atspi.get_desktop(0)
            return next((node for node in descendants(desktop)
                         if node.get_role_name() == "application"
                         and node.get_process_id() == pid), None)


if __name__ == "__main__":
    unittest.main()
