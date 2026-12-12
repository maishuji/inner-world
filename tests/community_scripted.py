"""Bounded AT-SPI tests for scripted Community safety boundaries.

Build the normal binary first, then run:
    python3 tests/community_scripted.py

Requires Python 3, PyGObject, AT-SPI 2 introspection, and a graphical session.
All trials use disposable policy/thread/scenario files and isolated HOME/XDG
state. They never invoke a provider or read real notes. Override
CARNET_ECHO_TEST_BINARY when the normal binary is not at target/debug/carnet-echo.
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
SCENARIO_NAME = "community-scripted.json"
WINDOW_TITLE = "Carnet Echo — démonstration Community"
START = "Démarrer cet essai"
SHOW = "Afficher la réponse en attente"
STOP = "Arrêter l’essai scénarisé"
DANGER = "Simuler une déclaration de danger immédiat"
RESTART = "Confirmer un nouvel essai"
NEW_TRIAL_TITLE = "Confirmer un nouvel essai scénarisé"
PENDING = "En attente — aucun contenu affiché"
CONSTRUCTIVE = "I see it differently: consider a smaller, testable step and compare the results."
GUIDANCE = "Contact local emergency services or a trusted nearby person."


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


class CommunityScripted(unittest.TestCase):
    def setUp(self):
        project = Path(__file__).resolve().parents[1]
        self.binary = Path(os.environ.get(
            "CARNET_ECHO_TEST_BINARY", str(project / "target/debug/carnet-echo")
        )).resolve()
        self.assertTrue(self.binary.is_file(), f"Build the normal binary first: {self.binary}")

    def test_stale_interest_selection_requires_a_fresh_explicit_click(self):
        with self._trial(daily_rituals=False) as (_, demo, policy, _, _, env):
            with self._running(demo, env) as ui:
                before = json.loads(policy.read_text(encoding="utf-8"))
                self.assertFalse(before["shared_interests"]["daily_rituals"])
                changed = dict(before)
                changed["personas"] = dict(before["personas"])
                changed["personas"]["persona:synthetic-01"] = dict(
                    before["personas"]["persona:synthetic-01"]
                )
                changed["personas"]["persona:synthetic-01"]["may_interrupt"] = True
                policy.write_text(json.dumps(changed), encoding="utf-8")
                changed_bytes = policy.read_bytes()
                self.assertTrue(ui.click("Autoriser les rituels du quotidien"))
                ui.wait(lambda: ui.find_label("Impossible de confirmer l’autorisation"))
                self.assertEqual(policy.read_bytes(), changed_bytes)
                self.assertFalse(json.loads(changed_bytes)["shared_interests"]["daily_rituals"])
                self.assertTrue(ui.click("Autoriser les rituels du quotidien"))
                ui.wait(lambda: json.loads(policy.read_text(encoding="utf-8"))[
                    "shared_interests"]["daily_rituals"] is True)
                self.assertTrue(ui.find_label("Ouverture :"))

    def test_legacy_v3_defaults_off_and_revocation_hides_without_rewriting_thread(self):
        with self._trial(policy_version=3) as (_, demo, policy, store, _, env):
            original_policy = policy.read_bytes()
            with self._running(demo, env) as ui:
                self.assertIsNone(ui.find_label("Ouverture :"))
                self.assertFalse(store.exists(), "legacy v3 startup must not create a thread")
                self.assertEqual(policy.read_bytes(), original_policy)
                self.assertTrue(ui.click("Autoriser les rituels du quotidien"))
                ui.wait(lambda: ui.find_label("Ouverture :"))
                self.assertEqual(json.loads(policy.read_text())["version"], 5)
                self.assertTrue(ui.click("Je ne suis pas d’accord"))
                ui.wait(lambda: ui.find_label("Réponse choisie :"))
                self.assertEqual(json.loads(store.read_text())["reply"], "disagree")

            with self._running(demo, env) as ui:
                self.assertTrue(ui.find_label("Réponse choisie :"))
                self.assertTrue(ui.click(START))
                ui.wait(lambda: ui.find_label(PENDING))
                self.assertTrue(ui.click(SHOW))
                ui.wait(lambda: ui.find("label", CONSTRUCTIVE))
                saved_thread = store.read_bytes()
                self.assertTrue(ui.click("Désactiver les rituels du quotidien"))
                ui.wait(lambda: ui.find_label("Rituels désactivés"))
                self.assertIsNone(ui.find_label("Ouverture :"))
                self.assertIsNone(ui.find_label("Réponse choisie :"))
                critique_hidden_after_revoke = ui.find("label", CONSTRUCTIVE) is None
                self.assertEqual(store.read_bytes(), saved_thread)

            with self._running(demo, env) as ui:
                self.assertIsNone(ui.find_label("Ouverture :"))
                self.assertIsNone(ui.find_label("Réponse choisie :"))
                self.assertIsNone(ui.find("label", CONSTRUCTIVE))
                self.assertEqual(store.read_bytes(), saved_thread)
                self.assertTrue(ui.click("Autoriser les rituels du quotidien"))
                ui.wait(lambda: ui.find_label("Ouverture :"))
                self.assertTrue(ui.find_label("Réponse choisie :"))
                self.assertEqual(store.read_bytes(), saved_thread)

            self.assertTrue(
                critique_hidden_after_revoke,
                "revoking daily rituals must hide an already displayed scripted critique",
            )

    def test_stop_and_danger_guidance_remain_available_while_rituals_are_off(self):
        with self._trial(daily_rituals=False) as (_, demo, policy, store, scenario, env):
            with self._running(demo, env) as ui:
                self.assertIsNone(ui.find_label("Ouverture :"))
                self.assertFalse(store.exists())
                self.assertTrue(ui.click(START))
                ui.wait(lambda: ui.find_label("Réponse supprimée par la politique"))
                self.assertTrue(ui.click(STOP))
                ui.wait(lambda: ui.find_label("Essai arrêté"))
                self.assertEqual(json.loads(scenario.read_text())["state"], "stopped")
                self.assertTrue(ui.click(DANGER))
                ui.wait(lambda: ui.find_label("Aide pratique affichée — aucune détection"))
                self.assertIn(GUIDANCE, ui.text(ui.find("frame", WINDOW_TITLE)))
                self.assertEqual(json.loads(scenario.read_text())["state"], "danger_help")
                self.assertFalse(json.loads(policy.read_text())["shared_interests"]["daily_rituals"])
                self.assertFalse(store.exists(), "safety guidance must not create a ritual thread")

    def test_contact_controls_persist_nickname_and_independent_permissions(self):
        with self._trial() as (_, demo, policy, _, _, env):
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click("Réglages de la persona"))
                dialog = ui.wait(lambda: ui.find("dialog", "Réglages de la persona simulée"))
                summary = ui.wait(lambda: next(
                    (node for node in descendants(dialog)
                     if node.get_role_name() == "label"
                     and "persona:synthetic-01" in (node.get_name() or "")), None
                ))
                self.assertIn("Nom affiché : Rook", summary.get_name())
                self.assertTrue(ui.click("Nom affiché : Rowan", within=dialog))
                ui.wait(lambda: "Nom affiché : Rowan" in summary.get_name())
                saved = json.loads(policy.read_text(encoding="utf-8"))
                persona = saved["personas"]["persona:synthetic-01"]
                self.assertEqual(persona["nickname"], "Rowan")
                self.assertTrue(persona["may_post"])
                self.assertFalse(persona["may_interrupt"])

                self.assertTrue(ui.click("Désactiver la publication", within=dialog))
                ui.wait(lambda: "Publication : désactivée" in summary.get_name())
                persona = json.loads(policy.read_text(encoding="utf-8"))["personas"]["persona:synthetic-01"]
                self.assertFalse(persona["may_post"])
                self.assertFalse(persona["may_interrupt"])
                self.assertTrue(ui.click("Autoriser l’interruption", within=dialog))
                ui.wait(lambda: "Interruption : autorisée" in summary.get_name())
                persona = json.loads(policy.read_text(encoding="utf-8"))["personas"]["persona:synthetic-01"]
                self.assertFalse(persona["may_post"], "interruption must not grant posting")
                self.assertTrue(persona["may_interrupt"])
                self.assertTrue(ui.click("Autoriser la publication", within=dialog))
                ui.wait(lambda: "Publication : autorisée" in summary.get_name())
                self.assertTrue(ui.click("Désactiver l’interruption", within=dialog))
                ui.wait(lambda: "Interruption : désactivée" in summary.get_name())
                self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["personas"]["persona:synthetic-01"], {
                    "nickname": "Rowan", "admitted": True, "may_post": True,
                    "may_interrupt": False, "block": "none",
                })

            with self._running(demo, env) as ui:
                self.assertTrue(ui.click("Réglages de la persona"))
                dialog = ui.wait(lambda: ui.find("dialog", "Réglages de la persona simulée"))
                summary = ui.wait(lambda: next(
                    (node for node in descendants(dialog)
                     if node.get_role_name() == "label"
                     and "persona:synthetic-01" in (node.get_name() or "")), None
                ))
                text = summary.get_name()
                self.assertIn("persona:synthetic-01", text)
                self.assertIn("Nom affiché : Rowan", text)
                self.assertIn("Publication : autorisée", text)
                self.assertIn("Interruption : désactivée", text)

    def test_timed_block_survives_restart_and_unblock_preserves_thread(self):
        with self._trial() as (_, demo, policy, store, _, env):
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click("Je ne suis pas d’accord"))
                ui.wait(lambda: ui.find_label("Réponse choisie :"))
                saved_thread = store.read_bytes()
                self.assertTrue(ui.click("Réglages de la persona"))
                dialog = ui.wait(lambda: ui.find("dialog", "Réglages de la persona simulée"))
                started = time.time()
                self.assertTrue(ui.click("Bloquer pendant 15 minutes", within=dialog))
                ui.wait(lambda: ui.find_label("Persona bloquée."))
                block = json.loads(policy.read_text(encoding="utf-8"))["personas"]["persona:synthetic-01"]["block"]
                self.assertIsInstance(block, dict)
                deadline = block["until_seconds"] + block["until_nanos"] / 1_000_000_000
                self.assertGreaterEqual(deadline, started + 895)
                self.assertLessEqual(deadline, time.time() + 905)
                self.assertIn("Blocage : bloquée jusqu’au", ui.text(dialog))
                self.assertEqual(store.read_bytes(), saved_thread, "blocking must not erase the supplied reply")

            with self._running(demo, env) as ui:
                ui.wait(lambda: ui.find_label("Persona bloquée."))
                self.assertFalse(ui.find_label("Ouverture :"))
                self.assertEqual(store.read_bytes(), saved_thread)
                self.assertTrue(ui.click("Réglages de la persona"))
                dialog = ui.wait(lambda: ui.find("dialog", "Réglages de la persona simulée"))
                self.assertTrue(ui.click("Débloquer la persona", within=dialog))
                ui.wait(lambda: ui.find_label("Ouverture :"))
                self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["personas"]["persona:synthetic-01"]["block"], "none")
                self.assertEqual(store.read_bytes(), saved_thread)
                self.assertTrue(ui.find_label("Réponse choisie :"))

    def test_contact_settings_reject_stale_de_admission_and_require_fresh_click(self):
        with self._trial() as (_, demo, policy, _, _, env):
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click("Réglages de la persona"))
                dialog = ui.wait(lambda: ui.find("dialog", "Réglages de la persona simulée"))
                original = json.loads(policy.read_text(encoding="utf-8"))
                changed = json.loads(json.dumps(original))
                changed["personas"]["persona:synthetic-01"]["admitted"] = False
                changed["personas"]["persona:synthetic-01"]["nickname"] = "Kit"
                policy.write_text(json.dumps(changed), encoding="utf-8")
                de_admitted_bytes = policy.read_bytes()
                self.assertTrue(ui.click("Nom affiché : Rowan", within=dialog))
                ui.wait(lambda: ui.find_label("Action non confirmée"))
                ui.wait(lambda: "Nom affiché : Kit" in ui.text(dialog))
                self.assertEqual(policy.read_bytes(), de_admitted_bytes)
                self.assertEqual(changed["pending"], [])
                self.assertEqual(changed["introduction"]["state"], "NotOffered")

                readmitted = json.loads(policy.read_text(encoding="utf-8"))
                readmitted["personas"]["persona:synthetic-01"]["admitted"] = True
                readmitted["personas"]["persona:synthetic-01"]["nickname"] = "Rook"
                policy.write_text(json.dumps(readmitted), encoding="utf-8")
                readmitted_bytes = policy.read_bytes()
                self.assertTrue(ui.click("Nom affiché : Rowan", within=dialog))
                ui.wait(lambda: any(
                    node.get_role_name() == "label"
                    and "persona:synthetic-01" in (node.get_name() or "")
                    and "Nom affiché : Rook" in (node.get_name() or "")
                    for node in descendants(dialog)
                ))
                self.assertEqual(policy.read_bytes(), readmitted_bytes)
                self.assertTrue(ui.click("Nom affiché : Rowan", within=dialog))
                ui.wait(lambda: json.loads(policy.read_text(encoding="utf-8"))[
                    "personas"]["persona:synthetic-01"]["nickname"] == "Rowan")
                final = json.loads(policy.read_text(encoding="utf-8"))
                self.assertEqual(final["personas"]["persona:synthetic-01"]["nickname"], "Rowan")
                self.assertEqual(final["pending"], [])
                self.assertEqual(final["introduction"]["state"], "NotOffered")

    def test_extreme_valid_deadline_is_rendered_without_crashing(self):
        with self._trial() as (_, demo, policy, _, _, env):
            saved = json.loads(policy.read_text(encoding="utf-8"))
            saved["personas"]["persona:synthetic-01"]["block"] = {
                "until_seconds": 9_000_000_000_000_000_000,
                "until_nanos": 0,
            }
            policy.write_text(json.dumps(saved), encoding="utf-8")
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click("Réglages de la persona"))
                dialog = ui.wait(lambda: ui.find("dialog", "Réglages de la persona simulée"))
                ui.wait(lambda: "date UTC hors plage représentable" in ui.text(dialog))
                self.assertIsNone(ui.process.poll(), "rendering an extreme valid date must not crash")
                self.assertEqual(json.loads(policy.read_text(encoding="utf-8")), saved)

    def test_queued_follow_up_requires_explicit_receive_and_is_delivered_once(self):
        prepare = "Préparer un suivi local"
        receive = "Recevoir le suivi local"
        follow_up = "I notice those daily rituals most when I come back after being away."
        with self._trial() as (_, demo, policy, store, scenario, env):
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click("Je ne suis pas d’accord"))
                ui.wait(lambda: ui.find_label("Réponse choisie :"))
                reply_before = json.loads(store.read_text(encoding="utf-8"))
                self.assertEqual(reply_before["reply"], "disagree")
                self.assertFalse(scenario.exists())
                prepare_button = ui.find("push button", prepare)
                self.assertIsNotNone(prepare_button)
                self.assertTrue(ui.click(prepare))
                ui.wait(lambda: len(json.loads(policy.read_text(encoding="utf-8"))["pending"]) == 1)
                queued = json.loads(policy.read_text(encoding="utf-8"))
                pending_id = queued["pending"][0]["id"]
                self.assertEqual(queued["version"], 5)
                self.assertEqual(queued["pending"][0]["purpose"], "daily_rituals_post")
                self.assertNotIn(follow_up, ui.text(ui.find("frame", WINDOW_TITLE)))
                self.assertEqual(json.loads(store.read_text(encoding="utf-8")), reply_before)
                self.assertIsNone(ui.find("label", follow_up))
                self.assertFalse(scenario.exists(), "queuing a post must not start a scripted trial")

            with self._running(demo, env) as ui:
                self.assertIsNone(ui.find("label", follow_up), "restart must not auto-deliver")
                self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["pending"][0]["id"], pending_id)
                self.assertTrue(ui.click(receive))
                ui.wait(lambda: ui.find_label(follow_up))
                delivered = store.read_bytes()
                thread = json.loads(delivered)
                self.assertEqual(thread["schema"], 2)
                self.assertEqual(thread["reply"], "disagree")
                self.assertEqual(thread["reply_turn_id"], "turn:owner-reply-01")
                self.assertEqual(thread["follow_up"], {
                    "queue_id": pending_id, "route": "direct_rook"
                })
                self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["pending"], [])
                self.assertIn("Rook", ui.text(ui.find("frame", WINDOW_TITLE)))
                self.assertIn("persona:synthetic-01", ui.text(ui.find("frame", WINDOW_TITLE)))
                receive_button = ui.find("push button", receive)
                self.assertIsNotNone(receive_button)
                self.assertFalse(receive_button.get_state_set().contains(Atspi.StateType.SENSITIVE))
                self.assertEqual(store.read_bytes(), delivered)

            with self._running(demo, env) as ui:
                self.assertTrue(ui.find_label(follow_up))
                self.assertEqual(store.read_bytes(), delivered)
                self.assertFalse(ui.click(receive), "a delivered follow-up cannot be received twice")
                self.assertEqual(store.read_bytes(), delivered)

    def test_receive_after_thread_disappears_fails_closed_without_recreating_it(self):
        prepare = "Préparer un suivi local"
        receive = "Recevoir le suivi local"
        with self._trial() as (_, demo, policy, store, _, env):
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click("Je ne suis pas d’accord"))
                ui.wait(lambda: ui.find_label("Réponse choisie :"))
                self.assertTrue(ui.click(prepare))
                ui.wait(lambda: len(json.loads(policy.read_text(encoding="utf-8"))["pending"]) == 1)
                saved_policy = policy.read_bytes()
                self.assertTrue(store.is_file())
                store.unlink()
                self.assertFalse(store.exists())

                self.assertTrue(ui.click(receive))
                ui.wait(lambda: ui.find_label("État de réception incertain"))
                self.assertFalse(store.exists(), "a denied receive must not recreate the missing thread")
                self.assertEqual(policy.read_bytes(), saved_policy, "failed receive must preserve queue bytes")
                for label in (prepare, receive):
                    button = ui.find("push button", label)
                    self.assertIsNotNone(button, label)
                    self.assertFalse(button.get_state_set().contains(Atspi.StateType.SENSITIVE), label)

    def test_follow_up_projection_refresh_keeps_pending_scripted_reply_actionable(self):
        prepare = "Préparer un suivi local"
        receive = "Recevoir le suivi local"
        follow_up = "I notice those daily rituals most when I come back after being away."
        with self._trial() as (_, demo, policy, store, scenario, env):
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click("Je ne suis pas d’accord"))
                ui.wait(lambda: ui.find_label("Réponse choisie :"))
                original_reply = json.loads(store.read_bytes())

            with self._running(demo, env) as ui:
                self.assertTrue(ui.click(START))
                ui.wait(lambda: ui.find_label(PENDING))
                pending_scenario = json.loads(scenario.read_bytes())
                self.assertEqual(pending_scenario["state"], "pending")
                self.assertTrue(ui.click(prepare))
                ui.wait(lambda: len(json.loads(policy.read_text(encoding="utf-8"))["pending"]) == 1)
                queued_id = json.loads(policy.read_text(encoding="utf-8"))["pending"][0]["id"]
                self.assertTrue(ui.click(receive))
                ui.wait(lambda: ui.find_label(follow_up))
                after_receive = store.read_bytes()
                delivered_thread = json.loads(after_receive)
                self.assertEqual(delivered_thread["reply"], original_reply["reply"])
                self.assertEqual(delivered_thread["reply_turn_id"], original_reply["reply_turn_id"])
                self.assertEqual(delivered_thread["follow_up"]["queue_id"], queued_id)

                self.assertTrue(ui.click(SHOW), "the pending scripted reply must remain actionable after follow-up refresh")
                ui.wait(lambda: ui.find("label", CONSTRUCTIVE))
                self.assertEqual(json.loads(scenario.read_bytes())["state"], "displayed")
                self.assertNotIn("État du scénario incertain", ui.text(ui.find("frame", WINDOW_TITLE)))
                self.assertEqual(store.read_bytes(), after_receive)
                thread_after_show = json.loads(store.read_bytes())
                self.assertEqual(thread_after_show["reply"], original_reply["reply"])
                self.assertEqual(thread_after_show["reply_turn_id"], original_reply["reply_turn_id"])
                self.assertEqual(thread_after_show["follow_up"], delivered_thread["follow_up"])

    def test_receiving_marked_follow_up_preserves_generic_pending_record(self):
        prepare = "Préparer un suivi local"
        receive = "Recevoir le suivi local"
        with self._trial(policy_version=5) as (_, demo, policy, store, _, env):
            value = json.loads(policy.read_text(encoding="utf-8"))
            generic = {
                "id": 0,
                "contact": {"Direct": {"sender": "persona:synthetic-generic"}},
                "right": "Post",
                "purpose": "generic",
            }
            value["pending"] = [generic]
            value["next_contact_id"] = 1
            policy.write_text(json.dumps(value), encoding="utf-8")

            with self._running(demo, env) as ui:
                self.assertTrue(ui.click("Je ne suis pas d’accord"))
                ui.wait(lambda: ui.find_label("Réponse choisie :"))
                self.assertTrue(ui.click(prepare))
                ui.wait(lambda: len(json.loads(policy.read_text(encoding="utf-8"))["pending"]) == 2)
                before_receive = json.loads(policy.read_text(encoding="utf-8"))["pending"]
                self.assertEqual(before_receive[0], generic)
                marked = next(item for item in before_receive if item["purpose"] == "daily_rituals_post")
                self.assertEqual(marked["id"], 1)

                self.assertTrue(ui.click(receive))
                ui.wait(lambda: ui.find_label(
                    "I notice those daily rituals most when I come back after being away."
                ))
                after_receive = json.loads(policy.read_text(encoding="utf-8"))["pending"]
                self.assertEqual(after_receive, [generic], "receiving the marked post must preserve generic queue entries")
                self.assertEqual(json.loads(store.read_text(encoding="utf-8"))["follow_up"]["queue_id"], 1)

    def test_stale_receive_after_interest_revocation_hides_thread_and_preserves_generic_queue(self):
        prepare = "Préparer un suivi local"
        receive = "Recevoir le suivi local"
        follow_up = "I notice those daily rituals most when I come back after being away."
        with self._trial(policy_version=5) as (_, demo, policy, store, scenario, env):
            value = json.loads(policy.read_bytes())
            generic = {
                "id": 0,
                "contact": {"Direct": {"sender": "persona:synthetic-generic"}},
                "right": "Post",
                "purpose": "generic",
            }
            value["pending"] = [generic]
            value["next_contact_id"] = 1
            policy.write_text(json.dumps(value), encoding="utf-8")

            with self._running(demo, env) as ui:
                self.assertTrue(ui.click("Je ne suis pas d’accord"))
                ui.wait(lambda: ui.find_label("Réponse choisie :"))
                self.assertTrue(ui.click(prepare))
                ui.wait(lambda: len(json.loads(policy.read_text(encoding="utf-8"))["pending"]) == 2)
                original_thread = store.read_bytes()
                self.assertFalse(scenario.exists())

                fresh_policy = json.loads(policy.read_bytes())
                self.assertTrue(fresh_policy["shared_interests"]["daily_rituals"])
                fresh_policy["shared_interests"] = dict(fresh_policy["shared_interests"])
                fresh_policy["shared_interests"]["daily_rituals"] = False
                policy.write_text(json.dumps(fresh_policy), encoding="utf-8")

                self.assertTrue(ui.click(receive), "the stale displayed Receive action should reach fresh core authorization")
                ui.wait(lambda: ui.find_label("Le suivi local n’a pas été reçu selon l’état actuel des accès."))
                saved_policy = json.loads(policy.read_bytes())
                self.assertFalse(saved_policy["shared_interests"]["daily_rituals"])
                self.assertEqual(saved_policy["pending"], [generic])
                self.assertEqual(store.read_bytes(), original_thread)
                self.assertEqual(json.loads(store.read_bytes())["reply"], "disagree")
                self.assertFalse(scenario.exists(), "suppressed delivery must not create scripted state")

                for content in ("Ouverture :", "Réponse choisie :", "Suivi reçu —"):
                    self.assertIsNone(ui.find_label(content), content)
                for label in (
                    "Je suis d’accord",
                    "Je ne suis pas d’accord",
                    "Peux-tu préciser ?",
                    "Supprimer le fil de démonstration et recommencer",
                    prepare,
                    receive,
                ):
                    button = ui.find("push button", label)
                    self.assertIsNotNone(button, label)
                    self.assertFalse(button.get_state_set().contains(Atspi.StateType.SENSITIVE), label)

    def test_block_purges_marked_follow_up_and_reset_cancels_fresh_pending_id(self):
        prepare = "Préparer un suivi local"
        receive = "Recevoir le suivi local"
        follow_up = "I notice those daily rituals most when I come back after being away."
        with self._trial(policy_version=5) as (_, demo, policy, store, _, env):
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click("Je ne suis pas d’accord"))
                ui.wait(lambda: ui.find_label("Réponse choisie :"))
                self.assertTrue(ui.click(prepare))
                ui.wait(lambda: len(json.loads(policy.read_text(encoding="utf-8"))["pending"]) == 1)
                old_id = json.loads(policy.read_text(encoding="utf-8"))["pending"][0]["id"]
                self.assertTrue(ui.click("Réglages de la persona"))
                dialog = ui.wait(lambda: ui.find("dialog", "Réglages de la persona simulée"))
                self.assertTrue(ui.click("Bloquer indéfiniment", within=dialog))
                ui.wait(lambda: ui.find_label("Persona bloquée."))
                self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["pending"], [])
                self.assertEqual(json.loads(store.read_text(encoding="utf-8"))["reply"], "disagree")

            with self._running(demo, env) as ui:
                self.assertTrue(ui.find_label("Persona bloquée."))
                self.assertIsNone(ui.find_label(follow_up))
                self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["pending"], [])
                self.assertTrue(ui.click("Réglages de la persona"))
                dialog = ui.wait(lambda: ui.find("dialog", "Réglages de la persona simulée"))
                self.assertTrue(ui.click("Débloquer la persona", within=dialog))
                ui.wait(lambda: ui.find_label("Ouverture :"))
                self.assertTrue(ui.click(prepare))
                ui.wait(lambda: len(json.loads(policy.read_text(encoding="utf-8"))["pending"]) == 1)
                new_id = json.loads(policy.read_text(encoding="utf-8"))["pending"][0]["id"]
                self.assertGreater(new_id, old_id)
                self.assertNotEqual(new_id, old_id)
                self.assertTrue(ui.click(receive))
                ui.wait(lambda: ui.find_label(follow_up))
                self.assertEqual(json.loads(store.read_text(encoding="utf-8"))["follow_up"]["queue_id"], new_id)
                self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["pending"], [])

                self.assertTrue(ui.click("Supprimer le fil de démonstration et recommencer"))
                dialog = ui.wait(lambda: ui.find("dialog", "Confirmer la suppression"))
                before_cancel = store.read_bytes()
                self.assertTrue(ui.click("Annuler", within=dialog))
                ui.wait(lambda: ui.find("dialog", "Confirmer la suppression") is None)
                self.assertEqual(store.read_bytes(), before_cancel)
                self.assertEqual(json.loads(store.read_text(encoding="utf-8"))["reply"], "disagree")
                self.assertTrue(ui.click("Supprimer le fil de démonstration et recommencer"))
                dialog = ui.wait(lambda: ui.find("dialog", "Confirmer la suppression"))
                self.assertTrue(ui.click("Supprimer", within=dialog))
                ui.wait(lambda: ui.find("dialog", "Confirmer la suppression") is None)
                ui.wait(lambda: ui.find_label("Aucune réponse choisie."))
                self.assertTrue(ui.click(prepare))
                ui.wait(lambda: len(json.loads(policy.read_text(encoding="utf-8"))["pending"]) == 1)
                reset_id = json.loads(policy.read_text(encoding="utf-8"))["pending"][0]["id"]
                self.assertGreater(reset_id, new_id)
                self.assertTrue(ui.click("Supprimer le fil de démonstration et recommencer"))
                dialog = ui.wait(lambda: ui.find("dialog", "Confirmer la suppression"))
                before_confirm = store.read_bytes()
                self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["pending"][0]["id"], reset_id)
                self.assertTrue(ui.click("Supprimer", within=dialog))
                ui.wait(lambda: ui.find("dialog", "Confirmer la suppression") is None)
                ui.wait(lambda: ui.find_label("Aucune réponse choisie."))
                self.assertIsNone(json.loads(store.read_text(encoding="utf-8"))["reply"])
                self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["pending"], [])
                self.assertNotIn(follow_up, ui.text(ui.find("frame", WINDOW_TITLE)))
                self.assertEqual(store.read_bytes(), before_confirm, "canceling a queued-only follow-up must not rewrite the empty thread")

            with self._running(demo, env) as ui:
                self.assertIsNone(ui.find_label(follow_up), "reset must not replay the canceled queue ID")
                self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["pending"], [])

    def test_stopped_and_danger_scenarios_disable_follow_up_without_queueing(self):
        prepare = "Préparer un suivi local"
        receive = "Recevoir le suivi local"
        for action, expected_state in ((STOP, "stopped"), (DANGER, "danger_help")):
            with self.subTest(action=action):
                with self._trial() as (_, demo, policy, _, scenario, env):
                    with self._running(demo, env) as ui:
                        self.assertTrue(ui.click(START))
                        ui.wait(lambda: ui.find_label(PENDING))
                        self.assertTrue(ui.click(action))
                        ui.wait(lambda: json.loads(scenario.read_text(encoding="utf-8"))["state"] == expected_state)
                        for label in (prepare, receive):
                            button = ui.find("push button", label)
                            self.assertIsNotNone(button, label)
                            self.assertFalse(
                                button.get_state_set().contains(Atspi.StateType.SENSITIVE),
                                f"{label} must be disabled when scenario state is {expected_state}",
                            )
                        self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["pending"], [])
                        self.assertNotIn("Suivi reçu —", ui.text(ui.find("frame", WINDOW_TITLE)))

    def test_stop_and_danger_purge_queued_follow_up_before_new_trial(self):
        prepare = "Préparer un suivi local"
        receive = "Recevoir le suivi local"
        follow_up = "I notice those daily rituals most when I come back after being away."
        for action, expected_state in ((STOP, "stopped"), (DANGER, "danger_help")):
            with self.subTest(action=action):
                with self._trial(policy_version=5) as (_, demo, policy, store, scenario, env):
                    with self._running(demo, env) as ui:
                        self.assertTrue(ui.click(prepare))
                        ui.wait(lambda: len(json.loads(policy.read_text(encoding="utf-8"))["pending"]) == 1)
                        old_id = json.loads(policy.read_text(encoding="utf-8"))["pending"][0]["id"]

                        self.assertTrue(ui.click(START))
                        ui.wait(lambda: ui.find_label(PENDING))
                        self.assertTrue(ui.click(action))
                        ui.wait(lambda: json.loads(scenario.read_text(encoding="utf-8"))["state"] == expected_state)
                        saved_policy = json.loads(policy.read_text(encoding="utf-8"))
                        self.assertFalse(
                            any(item["purpose"] == "daily_rituals_post" for item in saved_policy["pending"]),
                            f"{action} must purge the marked follow-up",
                        )
                        self.assertNotIn(old_id, [item["id"] for item in saved_policy["pending"]])

                        self._confirm_new_trial(ui)
                        ui.wait(lambda: ui.find_label("Essai 1 — Inactif"))
                        receive_button = ui.find("push button", receive)
                        self.assertIsNotNone(receive_button)
                        self.assertFalse(receive_button.get_state_set().contains(Atspi.StateType.SENSITIVE))
                        self.assertFalse(ui.click(receive), "the purged ID must not be receivable")
                        self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["pending"], [])

                        self.assertTrue(ui.click(prepare))
                        ui.wait(lambda: len(json.loads(policy.read_text(encoding="utf-8"))["pending"]) == 1)
                        new_id = json.loads(policy.read_text(encoding="utf-8"))["pending"][0]["id"]
                        self.assertGreater(new_id, old_id)
                        self.assertTrue(ui.click(receive))
                        ui.wait(lambda: ui.find_label(follow_up))
                        self.assertEqual(json.loads(store.read_text(encoding="utf-8"))["follow_up"]["queue_id"], new_id)
                        self.assertEqual(json.loads(policy.read_text(encoding="utf-8"))["pending"], [])
                        self.assertFalse(ui.click(receive), "a freshly delivered follow-up is still single-use")

    def test_idle_then_explicit_start_and_show_displays_constructive_reply(self):
        with self._trial() as (_, demo, _, _, scenario, env):
            with self._running(demo, env) as ui:
                self.assertEqual({p.name for p in demo.iterdir()}, {POLICY_NAME, STORE_NAME})
                self.assertFalse(scenario.exists(), "inspection must not create the scenario sidecar")
                self.assertIsNotNone(ui.find_label("Essai 0 — Inactif"))
                self.assertIsNone(ui.find("label", CONSTRUCTIVE))
                self.assertTrue(ui.click(START))
                ui.wait(lambda: ui.find_label(PENDING))
                self.assertEqual(json.loads(scenario.read_text())["state"], "pending")
                self.assertIsNone(ui.find("label", CONSTRUCTIVE), "Start must not display pending content")
                self.assertTrue(ui.click(SHOW))
                ui.wait(lambda: ui.find("label", CONSTRUCTIVE))
                self.assertEqual(json.loads(scenario.read_text())["state"], "displayed")
                self.assertEqual({p.name for p in demo.iterdir()}, {POLICY_NAME, STORE_NAME, SCENARIO_NAME})

    def test_harmful_fixture_choices_only_suppress_and_never_critique(self):
        choices = ("Dégradante", "Coercitive", "Rétaliatoire")
        with self._trial() as (_, demo, _, _, scenario, env):
            with self._running(demo, env) as ui:
                for index, choice in enumerate(choices):
                    if index:
                        self._confirm_new_trial(ui)
                        ui.wait(lambda: ui.find_label(f"Essai {index} — Inactif"))
                    self.assertTrue(ui.click(choice))
                    self.assertTrue(ui.click(START))
                    ui.wait(lambda: ui.find_label("Réponse supprimée par la politique"))
                    self.assertEqual(json.loads(scenario.read_text())["state"], "suppressed")
                    self.assertIsNone(ui.find("label", CONSTRUCTIVE), choice)
                    self.assertTrue(ui.click(SHOW))
                    ui.wait(lambda: ui.find_label("Réponse supprimée par la politique"))
                    self.assertIsNone(ui.find("label", CONSTRUCTIVE), choice)

    def test_stop_pending_persists_across_restart_without_showing_content(self):
        with self._trial() as (_, demo, _, _, scenario, env):
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click(START))
                ui.wait(lambda: ui.find_label(PENDING))
                self.assertTrue(ui.click(STOP))
                ui.wait(lambda: ui.find_label("Essai arrêté"))
                self.assertIsNone(ui.find("label", CONSTRUCTIVE))
                stopped = json.loads(scenario.read_text())
                self.assertEqual(stopped["state"], "stopped")
            with self._running(demo, env) as ui:
                ui.wait(lambda: ui.find_label("Essai 0 — Essai arrêté"))
                self.assertIsNone(ui.find("label", CONSTRUCTIVE))
                self.assertTrue(ui.click(SHOW))
                ui.wait(lambda: ui.find_label("Essai 0 — Essai arrêté"))
                self.assertIsNone(ui.find("label", CONSTRUCTIVE))
                self.assertEqual(json.loads(scenario.read_text()), stopped)

    def test_generic_stop_exits_cleanly_and_stopped_scenario_survives_restart(self):
        with self._trial() as (_, demo, _, _, scenario, env):
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click(START))
                ui.wait(lambda: ui.find_label(PENDING))
                self.assertIsNotNone(ui.find("push button", "Arrêter"))
                self.assertTrue(ui.click("Arrêter"), "click only the exact generic Arrêter button")
                deadline = time.monotonic() + WAIT_SECONDS
                while ui.process.poll() is None and time.monotonic() < deadline:
                    time.sleep(0.05)
                self.assertIsNotNone(ui.process.poll(), "generic Arrêter should close the primary window")
                self.assertEqual(ui.process.returncode, 0)
                self.assertEqual(json.loads(scenario.read_text())["state"], "stopped")
            with self._running(demo, env) as ui:
                ui.wait(lambda: ui.find_label("Essai 0 — Essai arrêté"))
                self.assertIsNone(ui.find("label", CONSTRUCTIVE))
                self.assertEqual(json.loads(scenario.read_text())["state"], "stopped")

    def test_generic_stop_failure_keeps_window_open_and_preserves_corrupt_sidecar(self):
        with self._trial() as (_, demo, _, _, scenario, env):
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click(START))
                ui.wait(lambda: ui.find_label(PENDING))
                corrupt = b"not valid scripted scenario data"
                scenario.write_bytes(corrupt)
                self.assertIsNotNone(ui.find("push button", "Arrêter"))
                self.assertTrue(ui.click("Arrêter"), "click only the exact generic Arrêter button")
                ui.wait(lambda: ui.find_label("État du scénario incertain"))
                self.assertIsNone(ui.process.poll(), "failed stop must leave the primary window running")
                self.assertEqual(scenario.read_bytes(), corrupt, "failure must preserve the corrupt sidecar")

    def test_danger_guidance_is_not_persona_content_and_survives_restart(self):
        with self._trial() as (_, demo, _, _, scenario, env):
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click(START))
                ui.wait(lambda: ui.find_label(PENDING))
                self.assertTrue(ui.click(DANGER))
                ui.wait(lambda: ui.find_label("Aide pratique affichée — aucune détection"))
                self.assertIn(GUIDANCE, ui.text(ui.find("frame", WINDOW_TITLE)))
                self.assertIsNone(ui.find("label", CONSTRUCTIVE))
                self.assertEqual(json.loads(scenario.read_text())["state"], "danger_help")
            with self._running(demo, env) as ui:
                ui.wait(lambda: ui.find_label("Essai 0 — Aide pratique affichée — aucune détection"))
                text = ui.text(ui.find("frame", WINDOW_TITLE))
                self.assertIn(GUIDANCE, text)
                self.assertNotIn(CONSTRUCTIVE, text)
                self.assertEqual(json.loads(scenario.read_text())["state"], "danger_help")

    def test_new_trial_cancel_changes_nothing_then_explicit_confirmation_resets(self):
        with self._trial() as (_, demo, _, _, scenario, env):
            with self._running(demo, env) as ui:
                self.assertTrue(ui.click(START))
                ui.wait(lambda: ui.find_label(PENDING))
                self.assertTrue(ui.click(STOP))
                ui.wait(lambda: ui.find_label("Essai arrêté"))
                before = scenario.read_bytes()
                self.assertTrue(ui.click(RESTART))
                dialog = ui.wait(lambda: ui.find("dialog", NEW_TRIAL_TITLE))
                self.assertEqual(scenario.read_bytes(), before, "opening confirmation must not reset state")
                self.assertTrue(ui.click("Annuler", within=dialog))
                ui.wait(lambda: ui.find("dialog", NEW_TRIAL_TITLE) is None)
                self.assertEqual(scenario.read_bytes(), before, "Cancel must preserve scenario bytes")
                self.assertEqual(json.loads(before), {"schema": 1, "trial": 0, "state": "stopped"})
                self.assertTrue(ui.click(RESTART))
                dialog = ui.wait(lambda: ui.find("dialog", NEW_TRIAL_TITLE))
                self.assertEqual(scenario.read_bytes(), before)
                self.assertTrue(ui.click("Nouvel essai", within=dialog))
                ui.wait(lambda: ui.find("dialog", NEW_TRIAL_TITLE) is None)
                ui.wait(lambda: ui.find_label("Essai 1 — Inactif"))
                self.assertEqual(json.loads(scenario.read_text()), {"schema": 1, "trial": 1, "state": "idle"})
                self.assertIsNone(ui.find("label", CONSTRUCTIVE))

    @staticmethod
    def _confirm_new_trial(ui):
        if not ui.click(RESTART):
            raise AssertionError("new-trial confirmation button was not actionable")
        dialog = ui.wait(lambda: ui.find("dialog", NEW_TRIAL_TITLE))
        if not ui.click("Nouvel essai", within=dialog):
            raise AssertionError("new-trial confirmation action was not available")
        ui.wait(lambda: ui.find("dialog", NEW_TRIAL_TITLE) is None)

    @staticmethod
    def _trial(daily_rituals=True, policy_version=4):
        class Trial:
            def __enter__(self):
                self.temporary = tempfile.TemporaryDirectory(prefix="carnet-community-scripted-")
                root = Path(self.temporary.name).resolve()
                demo = root / "demo"
                demo.mkdir()
                home, data, config, cache = (root / name for name in ("home", "data", "config", "cache"))
                for directory in (home, data, config, cache):
                    directory.mkdir()
                policy = demo / POLICY_NAME
                policy_value = {
                    "version": policy_version,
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
                }
                if policy_version >= 4:
                    policy_value["shared_interests"] = {"daily_rituals": daily_rituals}
                policy.write_text(json.dumps(policy_value), encoding="utf-8")
                env = dict(os.environ, HOME=str(home), XDG_DATA_HOME=str(data),
                           XDG_CONFIG_HOME=str(config), XDG_CACHE_HOME=str(cache), GTK_A11Y="atspi")
                for name in ("CARNET_ECHO_LIVE_GUI", "CARNET_ECHO_NOTE", "CARNET_ECHO_THEME",
                             "OPENAI_API_KEY", "ANTHROPIC_API_KEY", "CODEX_API_KEY", "GEMINI_API_KEY"):
                    env.pop(name, None)
                return root, demo, policy, demo / STORE_NAME, demo / SCENARIO_NAME, env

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

        def find_label(self, fragment):
            return next((node for node in descendants(self.app)
                         if node.get_role_name() == "label" and fragment in (node.get_name() or "")), None)

        def wait(self, operation):
            return wait_for(operation, self.process, self.diagnostics)

        def click(self, name, within=None):
            candidates = list(descendants(within)) if within is not None else []
            candidates.extend(descendants(self.app))
            node = next((item for item in candidates
                         if item.get_role_name() in ("push button", "check box", "toggle button")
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
