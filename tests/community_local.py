"""Normal-binary regression coverage for durable threads and session-only drafts in local Community.

Build the normal binary first, then run through the private desktop runner:
    python3 .github/scripts/run_desktop_tests.py tests/community_local.py

Requires the runner's Linux graphical session, Python GI, and AT-SPI support.
No provider is called: synthetic text is only entered and then discarded.
"""

from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time
import unittest

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402


WAIT_SECONDS = 10
WINDOW_TITLE = "Carnet Echo — Communauté"
DRAFT = "Synthetic draft only; never send this text."
TOPIC = "quelle est la derniere version de python"
REQUEST = f"Regarde sur internet {TOPIC}"
QUERY = "Question envoyée aux moteurs externes"
ORDINARY = "Envoyer sans recherche"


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

    def isolated_xdg(self):
        temporary = tempfile.TemporaryDirectory(prefix="carnet-community-local-")
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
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

        env.pop("CARNET_ECHO_SEARXNG_PORT", None)
        return directories, env

    @contextmanager
    def launch(self, env):
        with tempfile.TemporaryFile(mode="w+") as diagnostics:
            process = subprocess.Popen([str(self.binary), "--community-local"], env=env,
                                       stdout=diagnostics, stderr=diagnostics)
            try:
                yield self._UI(process, diagnostics)
            finally:
                self._stop(process)

    def assert_startup_error(self, ui, title, detail, wrong_title):
        ui.wait(lambda: ui.find_label(title))
        ui.wait(lambda: ui.find_label(detail))
        self.assertIsNone(ui.find_label(wrong_title))
        self.assertIsNone(ui.find("frame", WINDOW_TITLE))
        for control in ("Composer un message", "Envoyer le message à Rook", "Nouvelle conversation"):
            self.assertIsNone(ui.find(None, control), f"Unexpected writable chat control: {control}")
        # The GTK stock close label varies with the desktop locale.
        buttons = [node for node in descendants(ui.app) if node.get_role_name() == "push button"]
        self.assertEqual(len(buttons), 1)
        self.assertTrue(buttons[0].get_action_iface().do_action(0))
        self.assertEqual(ui.process.wait(timeout=5), 0)

    def test_second_process_shows_busy_error_without_opening_writable_chat(self):
        directories, env = self.isolated_xdg()
        community = directories["data"] / "carnet-echo" / "community"
        snapshot = community / "world.json"
        lock = community / "world.lock"
        with self.launch(env) as writer:
            writer.wait(lambda: writer.find_status("Aucune conversation active"))
            writer.start_thread("Rook")
            writer.wait(lambda: writer.find_status("Conversation locale. Aucun envoi automatique."))
            original = snapshot.read_bytes()
            lock_bytes = lock.read_bytes()
            lock_inode = lock.stat().st_ino
            with self.launch(env) as contender:
                self.assert_startup_error(
                    contender, "La communauté locale est déjà ouverte",
                    "Fermez l’autre instance de Carnet Echo",
                    "Impossible d’ouvrir les données de la communauté locale",
                )
            self.assertEqual(snapshot.read_bytes(), original)
            self.assertEqual(lock.read_bytes(), lock_bytes)
            self.assertEqual(lock.stat().st_ino, lock_inode)
            self.assertIsNone(writer.process.poll())
            writer.click("Quitter Carnet Echo")
            self.assertEqual(writer.process.wait(timeout=5), 0)

    def test_corrupt_snapshot_shows_unreadable_error_without_opening_writable_chat(self):
        directories, env = self.isolated_xdg()
        app_data = directories["data"] / "carnet-echo"
        app_data.mkdir(mode=0o700)
        community = app_data / "community"
        community.mkdir(mode=0o700)
        snapshot = community / "world.json"
        corrupt = b'{"version":1,"threads":'
        with snapshot.open("xb") as file:
            os.fchmod(file.fileno(), 0o600)
            file.write(corrupt)
        with self.launch(env) as ui:
            self.assert_startup_error(
                ui, "Impossible d’ouvrir les données de la communauté locale",
                "Les données n’ont pas été remplacées",
                "La communauté locale est déjà ouverte",
            )
        self.assertEqual(snapshot.read_bytes(), corrupt)
        self.assertEqual({path.name for path in community.iterdir()}, {"world.lock", "world.json"})

    def test_appearance_controls_are_only_in_settings(self):
        _, env = self.isolated_xdg()
        with self.launch(env) as ui:
            window = ui.wait(lambda: ui.find("frame", WINDOW_TITLE))
            ui.wait(lambda: ui.find_status("Aucune conversation active"))
            for name in ("Thème de l’application", "Système", "Sombre", "Cerise"):
                self.assertNotIn(name, ui.text(window))
            # GtkMenuButton exposes both a wrapper and its actionable child.
            menu = ui.wait(lambda: next((node for node in descendants(window)
                                        if node.get_name() == "Paramètres"
                                        and node.get_action_iface().get_n_actions()), None))
            self.assertTrue(menu.get_action_iface().do_action(0))
            ui.wait(lambda: ui.find("push button", "Apparence"))
            ui.click("Apparence")
            ui.wait(lambda: ui.find_label("Marges intérieures (px)"))
            for label in ("Thème", "Couleur de vos bulles", "Gauche", "Droite",
                          "Couleur des bulles de Rook", "Couleur des bulles de Kit",
                          "Retrait de vos bulles (px)"):
                self.assertIsNotNone(ui.find_label(label))
            self.assertIsNotNone(ui.find(None, "Afficher les noms dans les bulles"))
            ui.click("Rétablir les marges")
            ui.click("Retour aux paramètres")
            ui.wait(lambda: ui.find_label("Taille du texte"))
            for appearance, via_gear in ((False, False), (True, False), (True, True)):
                if appearance:
                    ui.click("Apparence")
                    ui.wait(lambda: ui.find_label("Marges intérieures (px)"))
                self.assertIsNotNone(ui.find("push button", "Fermer"))
                if via_gear:
                    self.assertTrue(menu.get_action_iface().do_action(0))
                else:
                    ui.click("Fermer")
                ui.wait(lambda: not ui.find("push button", "Fermer"))
                self.assertTrue(menu.get_action_iface().do_action(0))
                ui.wait(lambda: ui.find_label("Taille du texte"))

    def test_persona_model_preference_restores_without_touching_history(self):
        directories, env = self.isolated_xdg()
        community = directories["data"] / "carnet-echo" / "community"
        prefs = community / "models.json"
        for first in (True, False):
            with self.launch(env) as ui:
                ui.wait(lambda: ui.find("frame", WINDOW_TITLE))
                if first:
                    ui.wait(lambda: ui.find_status("Aucune conversation active"))
                    ui.start_thread("Rook")
                ui.wait(lambda: ui.find(None, "À propos de Rook"))
                if first:
                    snapshot = (community / "world.json").read_bytes()
                    self.assertFalse(prefs.exists())
                ui.click("Local · qwen2.5:14b", role=None)
                save = "Définir comme modèle préféré de Rook"
                ui.wait(lambda: ui.find("push button", save))
                if first:
                    ui.click(save)
                ui.wait(lambda: ui.find_label("Ollama · Préféré"))
                self.assertEqual(prefs.stat().st_mode & 0o777, 0o600)
                self.assertEqual((community / "world.json").read_bytes(), snapshot)
                ui.click("Fermer")
                ui.click("Quitter Carnet Echo")
                self.assertEqual(ui.process.wait(timeout=5), 0)

    def test_codex_selection_shows_persistent_notice_without_per_turn_prompt(self):
        directories, env = self.isolated_xdg()
        community = directories["data"] / "carnet-echo" / "community"
        community.mkdir(parents=True, mode=0o700)
        with (community / "models.json").open("x") as prefs:
            os.fchmod(prefs.fileno(), 0o600)
            json.dump({"version": 1, "personas": {"kit": {"provider": "codexluna"}}}, prefs)
        with self.launch(env) as ui:
            ui.wait(lambda: ui.find_status("Aucune conversation active"))
            ui.start_thread("Kit")
            ui.wait(lambda: ui.find_status("Codex · Luna · Messages transmis à OpenAI via Internet"))
            ui.wait(lambda: ui.find_label("Web : question seule"))
            self.assertIsNotNone(ui.find("push button", "Web"))
            ui.wait(lambda: ui.find_label("Question et extraits → Luna → OpenAI"))
            self.assertIsNone(ui.find("dialog", "Modèle distant : Codex · Luna"))
            snapshot = (community / "world.json").read_bytes()
            composer = ui.find("text", "Composer un message")
            self.assertTrue(composer.get_editable_text_iface().set_text_contents(DRAFT))
            self.assertIsNone(ui.find("dialog", "Vérifier l’envoi à OpenAI"))
            self.assertEqual((community / "world.json").read_bytes(), snapshot)
            self.assertEqual(ui.editable_text(composer), DRAFT)

    @contextmanager
    def search_session(self, mode=None):
        directories, env = self.isolated_xdg()
        community = directories["data"] / "carnet-echo" / "community"
        if mode:
            community.mkdir(parents=True, mode=0o700)
            with (community / "search.json").open("x") as prefs:
                os.fchmod(prefs.fileno(), 0o600)
                json.dump({"version": 1, "mode": mode}, prefs)
        with self.launch(env) as ui:
            ui.wait(lambda: ui.find_status("Aucune conversation active"))
            ui.start_thread("Rook")
            ui.wait(lambda: ui.find(None, "À propos de Rook"))
            ui.wait(lambda: ui.find_label("Web désactivé." if mode == "off" else
                                          "question seule aux moteurs externes via SearXNG"))
            composer = ui.wait(lambda: ui.find("text", "Composer un message"))
            world = community / "world.json"
            before = world.read_bytes()
            yield ui, composer, community
            self.assertEqual(world.read_bytes(), before)
            self.assertEqual(ui.find(None, "Transcription de la conversation").get_child_count(), 0)

    def test_manual_search_consent_by_button_and_keyboard(self):
        with self.search_session() as (ui, composer, _):
            ui.wait(lambda: ui.find_label("Question et extraits → Ollama local"))
            ui.wait(lambda: ui.find_label("Question et réponse conservées et réutilisables"))
            web = ui.find("push button", "Web")
            self.assertTrue(composer.get_editable_text_iface().set_text_contents(REQUEST))
            self.assertIsNone(ui.find("push button", ORDINARY))
            for keyboard in (False, True):
                if keyboard:
                    ui.wait_focused(composer)
                    ui.key(0xff0d)  # Return
                else:
                    ui.click("Envoyer le message à Rook")
                ui.wait(lambda: ui.find("push button", ORDINARY))
                ui.wait(lambda: ui.find(None, "Rechercher sur Internet ? Web enverra le brouillon tel quel."))
                self.assertIsNone(ui.find("text", QUERY))
                ui.wait_focused(web)
                if keyboard:
                    ui.key(0xff1b)  # Escape
                else:
                    ui.click("Annuler")
                ui.wait(lambda: not ui.find("push button", ORDINARY))
                ui.wait_focused(composer)
                self.assertEqual(ui.editable_text(composer), REQUEST)

    def test_search_settings_disable_probe_and_restore_manual(self):
        with self.search_session() as (ui, _, community):
            menu = ui.wait(lambda: next((node for node in descendants(ui.app)
                                        if node.get_name() == "Paramètres"
                                        and node.get_action_iface().get_n_actions()), None))
            self.assertTrue(menu.get_action_iface().do_action(0))
            ui.wait(lambda: ui.find("push button", "Recherche Internet…"))
            ui.click("Recherche Internet…")
            # GTK may expose both the mnemonic caption and explicit accessible label.
            label = "Mode de recherche"
            modes = ui.wait(lambda: ui.find("combo box", label)
                            or ui.find("combo box", f"{label} {label}"))
            probe = ui.wait(lambda: ui.find("push button", "Tester le service local"))
            ui.wait(lambda: ui.find_label("Il ne vérifie pas l’accès à Internet."))
            ui.wait(lambda: ui.find_label("SearXNG est un métamoteur local"))
            self.assertTrue(probe.get_state_set().contains(Atspi.StateType.SENSITIVE))
            prefs = community / "search.json"
            # GTK gives initial focus to the combo's internal toggle button.
            ui.wait(lambda: any(node.get_state_set().contains(Atspi.StateType.FOCUSED)
                                for node in descendants(modes)))
            for key, mode in ((0xff52, "off"), (0xff54, "manual")):  # Up, Down
                ui.key(key)
                ui.wait(lambda: prefs.exists() and json.loads(prefs.read_text()) ==
                        {"version": 1, "mode": mode})
                self.assertEqual(prefs.stat().st_mode & 0o777, 0o600)
                ui.wait(lambda: probe.get_state_set().contains(Atspi.StateType.SENSITIVE)
                        == (mode != "off"))
            ui.key(0xff1b)  # Escape
            ui.wait(lambda: not ui.find("push button", "Tester le service local"))
            self.assertIsNotNone(ui.find("push button", "Web"))

    def test_off_intercepts_request_and_opens_only_settings(self):
        with self.search_session("off") as (ui, composer, _):
            self.assertIsNone(ui.find("push button", "Web"))
            self.assertTrue(composer.get_editable_text_iface().set_text_contents(REQUEST))
            ui.click("Envoyer le message à Rook")
            ui.wait(lambda: ui.find(None, "Recherche désactivée. Ouvrez Réglages Web ou envoyez sans recherche."))
            self.assertIsNotNone(ui.find("push button", ORDINARY))
            ui.click("Annuler")
            ui.wait_focused(composer)
            ui.click("Réglages Web…")
            probe = ui.wait(lambda: ui.find("push button", "Tester le service local"))
            self.assertFalse(probe.get_state_set().contains(Atspi.StateType.SENSITIVE))
            ui.click("Fermer")
            ui.wait(lambda: not ui.find("push button", "Tester le service local"))
            self.assertEqual(ui.editable_text(composer), REQUEST)

    def test_assisted_preview_is_editable_without_replacing_draft(self):
        with self.search_session("assisted") as (ui, composer, _):
            # GTK does not implement AT-SPI GrabFocus for this text view.
            for _ in range(20):
                if composer.get_state_set().contains(Atspi.StateType.FOCUSED):
                    break
                ui.key(0xff09)  # Tab
                time.sleep(0.05)
            ui.wait_focused(composer)
            self.assertTrue(composer.get_editable_text_iface().set_text_contents(REQUEST))
            query = ui.wait(lambda: ui.find("text", QUERY))
            ui.wait_focused(composer)
            self.assertEqual(ui.editable_text(query), TOPIC)
            self.assertTrue(query.get_editable_text_iface().set_text_contents("Python stable"))
            ui.click("Envoyer le message à Rook")
            ui.wait_focused(query)
            self.assertEqual(ui.editable_text(query), "Python stable")
            self.assertIsNotNone(ui.find("push button", ORDINARY))
            ui.key(0xff1b)  # Escape
            ui.wait_focused(composer)
            self.assertIsNone(ui.find("text", QUERY))
            self.assertEqual(ui.editable_text(composer), REQUEST)
            self.assertTrue(composer.get_editable_text_iface().set_text_contents(REQUEST + " ?"))
            ui.wait(lambda: ui.find("text", QUERY))
            self.assertTrue(composer.get_editable_text_iface().set_text_contents(DRAFT))
            ui.wait(lambda: not ui.find("push button", ORDINARY))

    def test_assisted_zoom_200_long_query_on_1280x960(self):
        def geometry(*selector):
            info = subprocess.check_output(
                ["xwininfo", *selector], text=True, env=dict(os.environ, LC_ALL="C"), timeout=5)
            return tuple(int(re.search(rf"{field}:\s+(-?\d+)", info).group(1))
                         for field in ("Absolute upper-left X", "Absolute upper-left Y",
                                       "Width", "Height"))

        self.assertEqual(geometry("-root"), (0, 0, 1280, 960))
        with self.search_session("assisted") as (ui, composer, _):
            menu = ui.wait(lambda: next((node for node in descendants(ui.app)
                                        if node.get_name() == "Paramètres"
                                        and node.get_action_iface().get_n_actions()), None))
            self.assertTrue(menu.get_action_iface().do_action(0))
            ui.wait(lambda: ui.find("label", "100 %"))
            for percent in range(110, 201, 10):
                ui.click("Agrandir le texte (Ctrl++)")
                ui.wait(lambda: ui.find("label", f"{percent} %"))
            ui.click("Fermer")
            ui.wait(lambda: not ui.find("push button", "Fermer"))

            topic = "versions de Python " * 53 + "sur Debian ?"
            self.assertEqual(len(topic.encode()), 1019)
            draft = f"Regarde sur internet {topic}"
            self.assertTrue(composer.get_editable_text_iface().set_text_contents(draft))
            query = ui.wait(lambda: ui.find("text", QUERY))
            self.assertEqual(ui.editable_text(query), topic)
            edited = topic.replace("Debian", "Ubuntu")
            self.assertTrue(query.get_editable_text_iface().set_text_contents(edited))
            self.assertEqual(ui.editable_text(query), edited)
            disclosure = ("Web : question seule aux moteurs externes via SearXNG. "
                          "Question et extraits → Ollama local · qwen2.5:14b. "
                          "Question et réponse conservées et réutilisables. "
                          "Un envoi ordinaire peut inclure l’historique. Réglages Web")
            prompt = "Question modifiable : Web enverra et conservera ce texte à la place du brouillon."
            controls = {QUERY: query, **{name: ui.find("push button", name)
                                        for name in ("Web", ORDINARY, "Annuler")}}
            nodes = {**controls, "disclosure": ui.find("label", disclosure),
                     "prompt": ui.find("status bar", prompt)}
            for name, node in nodes.items():
                self.assertIsNotNone(node, name)

            # GTK4 reports window-relative extents. Check before Tab can scroll any target.
            def layout():
                bounds = {}
                for name, node in nodes.items():
                    rect = node.get_extents(Atspi.CoordType.WINDOW)
                    bounds[name] = (rect.x, rect.y, rect.width, rect.height)
                return geometry("-name", WINDOW_TITLE), bounds

            previous = layout()

            def settled():
                nonlocal previous
                current = layout()
                stable = current == previous and current[1][QUERY][3] > 0
                previous = current
                return current if stable else None

            (x, y, width, height), bounds = ui.wait(settled)
            for name, (dx, dy, w, h) in bounds.items():
                left, top = x + dx, y + dy
                right, bottom = left + w, top + h
                with self.subTest(control=name, bounds=(left, top, right, bottom),
                                  window=(x, y, width, height)):
                    self.assertTrue(max(0, x) <= left < right <= min(1280, x + width))
                    self.assertTrue(max(0, y) <= top < bottom <= min(960, y + height))

            controls["Réglages Web"] = nodes["disclosure"]
            remaining = set(controls)
            for _ in range(32):
                ui.key(0xff09)  # Tab only; never activate a send or search action.
                time.sleep(0.05)
                for name, node in controls.items():
                    if node.get_state_set().contains(Atspi.StateType.FOCUSED):
                        remaining.discard(name)
                if not remaining:
                    break
            with self.subTest(navigation="Tab"):
                self.assertFalse(remaining, f"Unreachable by Tab: {remaining}")
            self.assertEqual(ui.editable_text(query), edited)
            ui.key(0xff1b)  # Escape
            ui.wait_focused(composer)
            self.assertIsNone(ui.find("text", QUERY))
            self.assertIsNone(ui.find("push button", ORDINARY))
            self.assertEqual(ui.editable_text(composer), draft)

    def test_model_panel_toggles_and_closes_without_refresh_or_selection(self):
        _, env = self.isolated_xdg()
        model_name = "Local · qwen2.5:14b"
        with self.launch(env) as ui:
            ui.wait(lambda: ui.find("frame", WINDOW_TITLE))
            ui.wait(lambda: ui.find(None, model_name))
            self.assertIsNone(ui.find("push button", "Fermer"))
            for via_opener in (True, False):
                ui.click(model_name, role=None)
                ui.wait(lambda: ui.find("push button", "Fermer"))
                ui.wait(lambda: ui.find_label("La liste des modèles n’est consultée que sur demande."))
                if via_opener:
                    ui.click(model_name, role=None)
                else:
                    ui.click("Fermer")
                ui.wait(lambda: ui.find("push button", "Fermer") is None)
                self.assertIsNotNone(ui.find(None, model_name))

    def test_disclosure_controls_empty_send_and_durable_threads_without_drafts(self):
        directories, env = self.isolated_xdg()
        app_data = directories["data"] / "carnet-echo"
        community = app_data / "community"
        snapshot_path = community / "world.json"
        first_snapshot = None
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
                    for phrase in ("Persona artificielle", "Brouillons non enregistrés",
                                   "Aucun accès à la Library",
                                   "Luna : message et jusqu’à trois échanges récents, même locaux, envoyés à OpenAI via Internet · quota ChatGPT"):
                        self.assertIn(phrase, disclosure)
                    if run == 0:
                        ui.wait(lambda: ui.find_status("Aucune conversation active"))
                        ui.start_thread("Rook")
                    ui.wait(lambda: ui.find(None, "À propos de Rook"))
                    self.assertIsNotNone(ui.find(None, "Paramètres"))

                    transcript = ui.find(None, "Transcription de la conversation")
                    composer = ui.find("text", "Composer un message")
                    self.assertIsNotNone(transcript, "accessible transcript must be present")
                    self.assertIsNotNone(composer, "accessible message composer must be present")
                    for name in ("Envoyer le message à Rook",
                                 "Annuler la génération en cours",
                                 "Nouvelle conversation",
                                 "Quitter Carnet Echo"):
                        self.assertIsNotNone(ui.find("push button", name),
                                             f"accessible button {name!r} must be present")

                    ui.wait(lambda: ui.find_status("Conversation locale. Aucun envoi automatique."))
                    self.assertEqual(ui.editable_text(composer), "",
                                     "Draft must not survive restart")
                    self.assertTrue(ui.click("Envoyer le message à Rook"))
                    ui.wait(lambda: ui.find_status("Écrivez un message avant de l’envoyer."))
                    self.assertEqual(transcript.get_child_count(), 0)

                    self.assertTrue(composer.get_editable_text_iface().set_text_contents(DRAFT))
                    self.assertEqual(ui.editable_text(composer), DRAFT)
                    self.assertEqual(transcript.get_child_count(), 0, "draft must not become a turn")
                    if run == 0:
                        ui.start_thread("Kit")
                        ui.wait(lambda: ui.find(None, "À propos de Kit"))
                        ui.wait(lambda: ui.find("push button", "Envoyer le message à Kit"))
                        ui.wait(lambda: ui.editable_text(composer) == "")
                        self.assertEqual(ui.editable_text(composer), "", "New must open with an empty draft")
                        self.assertTrue(composer.get_editable_text_iface().set_text_contents(DRAFT))
                    self.assertTrue(ui.click("Quitter Carnet Echo"))
                    self.assertEqual(process.wait(timeout=5), 0)
                    self.assertEqual({path.name for path in app_data.iterdir()}, {"community"})
                    self.assertEqual({path.name for path in community.iterdir()},
                                     {"world.lock", "world.json"})
                    self.assertTrue((community / "world.lock").is_file())
                    snapshot = snapshot_path.read_bytes()
                    if run == 0:
                        first_snapshot = snapshot
                        self.assertEqual(json.loads(snapshot)["threads"], {
                            thread: {"persona_id": persona, "archived": False, "history": []}
                            for thread, persona in (("1", "rook"), ("2", "kit"))
                        })
                    else:
                        self.assertEqual(snapshot, first_snapshot,
                                         "Restart and drafts must not rewrite the snapshot")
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
                if name != "data":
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
                         if (role is None or node.get_role_name() == role)
                         and (name is None or node.get_name() == name)), None)

        def find_status(self, fragment):
            return next((node.get_name() for node in descendants(self.app)
                         if node.get_role_name() == "status bar"
                         and fragment in (node.get_name() or "")), None)

        def find_label(self, fragment):
            return next((node.get_name() for node in descendants(self.app)
                         if node.get_role_name() == "label"
                         and fragment in (node.get_name() or "")), None)

        def wait(self, operation):
            return wait_for(operation, self.process, self.diagnostics)

        def wait_focused(self, node):
            self.wait(lambda: node.get_state_set().contains(Atspi.StateType.FOCUSED))


        @staticmethod
        def key(keysym):
            if not Atspi.generate_keyboard_event(keysym, None, Atspi.KeySynthType.SYM):
                raise AssertionError(f"AT-SPI failed to synthesize key {keysym:#x}")

        def start_thread(self, persona):
            self.click("Nouvelle conversation")
            # GTK can expose the dialog action label twice through AT-SPI.
            label = f"Avec {persona}"
            button = self.wait(lambda: self.find("push button", label)
                               or self.find("push button", f"{label} {label}"))
            if not button.get_action_iface().do_action(0):
                raise AssertionError(f"AT-SPI action failed for {label!r}")

        def click(self, name, role="push button"):
            button = self.find(role, name)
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
