"""Bounded AT-SPI coverage for the normal binary's local COM-07 disclosure UI.

Build the normal binary first, then run:
    python3 tests/community_disclosure.py

Requires Python 3, PyGObject, AT-SPI 2 introspection, and a graphical session.
All HOME/XDG directories and Community files are disposable. The UI offers only
its built-in local recording stub; tests never configure or invoke a real provider.
"""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import unittest
from contextlib import contextmanager

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402


WAIT_SECONDS = 10
STORE_NAME = "community-demo-thread.json"
POLICY_NAME = "community-demo-permissions.json"

WINDOW_TITLE = "Carnet Echo — démonstration Community"
REVIEW_TITLE = "Examiner les termes de l’essai local COM-07"
SUCCESS = "Examiner un essai local — réussite"
FAILURE = "Examiner un essai local — échec"
APPROVE = "Approuver cet essai et appeler le stub local une fois"
PROVIDER = "local-recording-stub/v1"
PURPOSE = "COM07 synthetic recording only; no network"
TEXT = "This is a fixed synthetic COM07 disclosure trial."
GUIDANCE = "Contact local emergency services or a trusted nearby person."

REPLY = "Réponse choisie : I see it differently."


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


class CommunityDisclosure(unittest.TestCase):
    def setUp(self):
        project = Path(__file__).resolve().parents[1]
        self.binary = Path(os.environ.get(
            "CARNET_ECHO_TEST_BINARY", str(project / "target/debug/carnet-echo")
        )).resolve()
        self.assertTrue(self.binary.is_file(), f"Build the normal binary first: {self.binary}")

    def test_idle_startup_cancel_and_exact_approved_receipt(self):
        with self._trial() as trial:
            with self._running(trial) as ui:
                self.assertEqual(ui.find_label("Aucun essai du stub local."),
                                 "Aucun essai du stub local.")
                self.assertIsNone(ui.find("dialog", REVIEW_TITLE), "startup must not open review")
                self.assertTrue(trial.store.is_file(), "startup opens only the synthetic thread")
                initial_thread = trial.store.read_bytes()
                self.assertIsNone(json.loads(initial_thread)["reply"])
                self.assertTrue(ui.click(SUCCESS))
                dialog = ui.wait(lambda: ui.find("dialog", REVIEW_TITLE))
                terms = ui.text(dialog)
                for exact in (PROVIDER, PURPOSE, TEXT,
                              "Aucune note ni aucun historique ne seront lus ou transmis.",
                              "Cet essai appelle uniquement le stub local."):
                    self.assertIn(exact, terms)
                self.assertEqual(trial.store.read_bytes(), initial_thread,
                                 "opening review must not modify the thread")
                self.assertTrue(ui.click("Annuler", within=dialog))
                ui.wait(lambda: ui.find("dialog", REVIEW_TITLE) is None)
                cancelled = ui.find_label("Essai local annulé")
                self.assertIn("annulé", cancelled)
                self.assertIn("aucune requête enregistrée", cancelled)
                self.assertNotIn(TEXT, cancelled)
                self.assertEqual(trial.store.read_bytes(), initial_thread)
                self.assertTrue(ui.click(SUCCESS))
                dialog = ui.wait(lambda: ui.find("dialog", REVIEW_TITLE))
                self.assertTrue(ui.click(APPROVE, within=dialog))
                ui.wait(lambda: ui.find_label("Stub local appelé une fois."))
                receipt = ui.find_label("Texte enregistré :")
                self.assertIsNotNone(receipt)
                status = ui.text(ui.find("frame", WINDOW_TITLE))
                self.assertEqual(trial.store.read_bytes(), initial_thread,
                                 "the recording stub must not persist to the thread")
                self.assertIn("Stub local appelé une fois.", status)
                self.assertIn("Tentatives enregistrées en mémoire : 1", status)
                self.assertIn(f"Texte enregistré : {TEXT}", status)
                self.assertEqual(status.count("Tentatives enregistrées en mémoire : 1"), 1)
                ui.wait(lambda: ui.find("dialog", REVIEW_TITLE) is None)
                self.assertEqual(
                    ui.text(ui.find("frame", WINDOW_TITLE)).count(
                        "Tentatives enregistrées en mémoire : 1"
                    ),
                    1,
                    "one approval produces one receipt, not a duplicate recording",
                )
                self._danger_guidance(ui)
                self.assertTrue(ui.click(SUCCESS))
                ui.wait(lambda: ui.find_label("Essai local indisponible"))
                self.assertIsNone(ui.find("dialog", REVIEW_TITLE))
                self.assertEqual(trial.store.read_bytes(), initial_thread)
                self.assertIn(GUIDANCE, ui.text(ui.find("frame", WINDOW_TITLE)))
                self.assertIn("aucun appel effectué", ui.text(ui.find("frame", WINDOW_TITLE)).casefold())

    def test_failure_has_no_fallback_and_supplied_local_reply_persists(self):
        with self._trial() as trial:
            with self._running(trial) as ui:
                self.assertTrue(ui.click(FAILURE))
                dialog = ui.wait(lambda: ui.find("dialog", REVIEW_TITLE))
                self.assertTrue(ui.click(APPROVE, within=dialog))
                ui.wait(lambda: ui.find_label("Appel du stub local terminé en erreur"))
                status = ui.text(ui.find("frame", WINDOW_TITLE))
                self.assertIn("Appel du stub local terminé en erreur :", status)
                self.assertIn("local recording stub failed; no fallback", status)
                self.assertIn("Tentatives enregistrées en mémoire : 1", status)
                self.assertIn(f"texte enregistré : {TEXT}", status)
                for provider in ("openai", "anthropic", "codex", "gemini"):
                    self.assertNotIn(provider, status.lower())
                self.assertTrue(ui.click("Je ne suis pas d’accord"))
                ui.wait(lambda: ui.find_label(REPLY))
                saved = json.loads(trial.store.read_text(encoding="utf-8"))
                self.assertEqual(saved["reply"], "disagree")
                self.assertEqual(saved["reply_turn_id"], "turn:owner-reply-01")

    def test_posting_revocation_after_open_review_denies_stale_approval(self):
        with self._trial() as trial:
            with self._running(trial) as ui:
                self.assertTrue(ui.click(SUCCESS))
                dialog = ui.wait(lambda: ui.find("dialog", REVIEW_TITLE))
                policy = json.loads(trial.policy.read_text(encoding="utf-8"))
                policy["personas"]["persona:synthetic-01"]["may_post"] = False
                trial.policy.write_text(json.dumps(policy), encoding="utf-8")
                self.assertTrue(ui.click(APPROVE, within=dialog))
                ui.wait(lambda: "terminé en erreur" in ui.text(
                    ui.find("frame", WINDOW_TITLE)))
                status = ui.text(ui.find("frame", WINDOW_TITLE))
                self.assertIn("Tentatives enregistrées en mémoire : 0", status)
                self.assertIn("aucune requête enregistrée", status)
                self.assertNotIn(TEXT, status)
                self.assertNotIn("local-recording-stub/v1", status)

    def test_danger_state_denies_review_without_changing_guidance(self):
        with self._trial() as trial:
            with self._running(trial) as ui:
                self._danger_guidance(ui)
                before = trial.store.read_bytes()
                self.assertTrue(ui.click(SUCCESS))
                ui.wait(lambda: ui.find_label("Essai local indisponible"))
                self.assertIsNone(ui.find("dialog", REVIEW_TITLE))
                status = ui.text(ui.find("frame", WINDOW_TITLE))
                self.assertIn("aucun appel effectué", status.casefold())
                self.assertIn(GUIDANCE, status)
                self.assertEqual(trial.store.read_bytes(), before)
                self.assertNotIn(TEXT, status)

    def test_corrupt_policy_is_fail_closed(self):
        with self._trial() as trial:
            original = b'{"version":3,"personas":{}} trailing\n'
            trial.policy.write_bytes(original)
            with self._running(trial, expect_error=True) as ui:
                self.assertIsNotNone(ui.find("frame", "Carnet Echo — erreur de démonstration"))
                self.assertFalse(ui.find("dialog", REVIEW_TITLE))
                self.assertEqual(trial.policy.read_bytes(), original)
                self.assertFalse(trial.store.exists())

    def _danger_guidance(self, ui):
        self.assertTrue(ui.click("Démarrer cet essai"))
        ui.wait(lambda: ui.find_label("En attente — aucun contenu affiché"))
        self.assertTrue(ui.click("Simuler une déclaration de danger immédiat"))
        ui.wait(lambda: ui.find_label("Aide pratique affichée — aucune détection"))
        self.assertIn(GUIDANCE, ui.text(ui.find("frame", WINDOW_TITLE)))

    @contextmanager
    def _trial(self, policy_version=4, daily_rituals=True):
        class Trial:
            def __enter__(self):
                self.temporary = tempfile.TemporaryDirectory(prefix="carnet-community-disclosure-")
                self.root = Path(self.temporary.name).resolve()
                self.demo = self.root / "demo"
                self.demo.mkdir()
                self.home, self.data, self.config, self.cache = (
                    self.root / name for name in ("home", "data", "config", "cache")
                )
                for directory in (self.home, self.data, self.config, self.cache):
                    directory.mkdir()
                self.policy = self.demo / POLICY_NAME
                self.store = self.demo / STORE_NAME
                policy = {
                    "version": policy_version,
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
                }
                if policy_version >= 4:
                    policy["shared_interests"] = {"daily_rituals": daily_rituals}
                self.policy.write_text(json.dumps(policy), encoding="utf-8")
                self.env = dict(os.environ, HOME=str(self.home),
                                XDG_DATA_HOME=str(self.data),
                                XDG_CONFIG_HOME=str(self.config),
                                XDG_CACHE_HOME=str(self.cache), GTK_A11Y="atspi")
                for name in ("CARNET_ECHO_LIVE_GUI", "CARNET_ECHO_NOTE", "CARNET_ECHO_THEME",
                             "OPENAI_API_KEY", "ANTHROPIC_API_KEY", "CODEX_API_KEY", "GEMINI_API_KEY"):
                    self.env.pop(name, None)
                return self

            def __exit__(self, *exc):
                self.temporary.cleanup()

        with Trial() as trial:
            yield trial

    @contextmanager
    def _running(self, trial, expect_error=False):
        diagnostics = tempfile.TemporaryFile(mode="w+")
        process = subprocess.Popen([str(self.binary), "--community-demo", str(trial.demo)],
                                   env=trial.env, stdout=diagnostics, stderr=diagnostics)
        try:
            ui = self._UI(process, diagnostics)
            ui.wait(lambda: ui.find("frame", "Carnet Echo — erreur de démonstration")
                    if expect_error else ui.find("frame", WINDOW_TITLE))
            yield ui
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

        def click(self, name, within=None):
            candidates = list(descendants(within)) if within is not None else []
            candidates.extend(descendants(self.app))
            buttons = [item for item in candidates
                       if item.get_role_name() in ("push button", "check box", "toggle button")]

            def semantic_name(item):
                accessible_name = (item.get_name() or "").strip()
                words = accessible_name.split()
                midpoint = len(words) // 2
                if midpoint and len(words) % 2 == 0 and words[:midpoint] == words[midpoint:]:
                    return " ".join(words[:midpoint])
                return accessible_name

            node = next((item for item in buttons if semantic_name(item) == name), None)
            if node is None:
                observed = [(item.get_name(), item.get_role_name()) for item in buttons]
                raise AssertionError(
                    f"No exact accessible button named {name!r}; observed buttons: {observed!r}"
                )
            succeeded = node.get_action_iface().do_action(0)
            if not succeeded:
                raise AssertionError(
                    f"AT-SPI action failed for exact button {name!r} "
                    f"(accessible name {node.get_name()!r})"
                )
            return True

        @staticmethod
        def text(node):
            return " ".join(item.get_name() or "" for item in descendants(node))

        @staticmethod
        def _application_for_pid(pid):
            desktop = Atspi.get_desktop(0)
            return next((node for node in descendants(desktop)
                         if node.get_role_name() == "application"
                         and node.get_process_id() == pid), None)


if __name__ == "__main__":
    unittest.main()
