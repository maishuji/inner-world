import contextlib
import importlib.util
import io
import os
import pathlib
import subprocess
import unittest
from unittest import mock


SCRIPT = pathlib.Path(__file__).with_name("run_gui_tests.py")
SPEC = importlib.util.spec_from_file_location("run_gui_tests", SCRIPT)
run_gui_tests = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(run_gui_tests)


class ParseIgnoredTestsTests(unittest.TestCase):
    def test_parses_ignored_test_listing(self):
        output = """community_ui::tests::reply_button_handler_persists_choice_for_reopening: test
library_ui::gtk_tests::confirmed_excerpt_and_review_survive_restart: test

2 tests, 0 benchmarks
"""
        self.assertEqual(
            run_gui_tests.parse_ignored_tests(output),
            [
                "community_ui::tests::reply_button_handler_persists_choice_for_reopening",
                "library_ui::gtk_tests::confirmed_excerpt_and_review_survive_restart",
            ],
        )

    def test_rejects_zero_tests(self):
        with self.assertRaises(ValueError):
            run_gui_tests.parse_ignored_tests("0 tests, 0 benchmarks\n")

    def test_rejects_duplicate_tests(self):
        output = "same::test: test\nsame::test: test\n\n2 tests, 0 benchmarks\n"
        with self.assertRaises(ValueError):
            run_gui_tests.parse_ignored_tests(output)

    def test_rejects_malformed_listing(self):
        with self.assertRaises(ValueError):
            run_gui_tests.parse_ignored_tests("not a cargo test listing\n")

    def test_rejects_a_count_mismatch(self):
        output = "one::test: test\n\n2 tests, 0 benchmarks\n"
        with self.assertRaises(ValueError):
            run_gui_tests.parse_ignored_tests(output)

    def test_accepts_only_one_reported_passing_test(self):
        output = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished"
        self.assertTrue(run_gui_tests.is_single_test_success(0, output))

    def test_rejects_failed_test_and_zero_selected_tests(self):
        self.assertFalse(
            run_gui_tests.is_single_test_success(
                101, "test result: FAILED. 0 passed; 1 failed; 0 ignored;"
            )
        )
        self.assertFalse(
            run_gui_tests.is_single_test_success(
                0, "test result: ok. 0 passed; 0 failed; 0 ignored;"
            )
        )


class RunnerOrchestrationTests(unittest.TestCase):
    def run_with_environment(self, environment, operation):
        output = io.StringIO()
        with mock.patch.dict(os.environ, environment, clear=True):
            with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
                result = operation()
        return result, output.getvalue()

    def test_gui_launch_failure_is_not_green(self):
        command = ["dbus-run-session", "--", "xvfb-run", "-a", "cargo"]
        with mock.patch.object(
            run_gui_tests.subprocess,
            "run",
            side_effect=OSError("missing runner"),
        ):
            result, output = self.run_with_environment(
                {"CARNET_ECHO_LIVE_GUI": "1"}, lambda: run_gui_tests.run(command)
            )
        self.assertNotEqual(result, 0)
        self.assertIn("missing runner", output)
        self.assertIn("dbus-run-session", output)

    def test_timeout_is_not_green_and_reports_captured_output(self):
        command = ["cargo", "test", "gui-test"]
        timeout = subprocess.TimeoutExpired(
            command, 180, output="partial stdout", stderr="partial stderr"
        )
        with mock.patch.object(run_gui_tests.subprocess, "run", side_effect=timeout):
            result, output = self.run_with_environment(
                {"CARNET_ECHO_LIVE_GUI": "1"}, lambda: run_gui_tests.run(command)
            )
        self.assertNotEqual(result, 0)
        self.assertIn("timed out", output)
        self.assertIn("partial stdout", output)
        self.assertIn("partial stderr", output)

    def test_nonzero_process_result_is_not_green(self):
        command = ["cargo", "test", "gui-test"]
        failed = subprocess.CompletedProcess(command, 101, stdout="test failed")
        with mock.patch.object(run_gui_tests.subprocess, "run", return_value=failed):
            result, output = self.run_with_environment(
                {"CARNET_ECHO_LIVE_GUI": "1"}, lambda: run_gui_tests.run(command)
            )
        self.assertNotEqual(result, 0)
        self.assertIn("test failed", output)

    def test_empty_discovery_is_not_green_and_does_not_launch_gui_tests(self):
        empty = subprocess.CompletedProcess(
            ["cargo", "test", "--", "--list", "--ignored"],
            0,
            stdout="0 tests, 0 benchmarks\n",
        )
        with mock.patch.object(run_gui_tests.subprocess, "run", return_value=empty) as process:
            result, output = self.run_with_environment({}, run_gui_tests.main)
        self.assertNotEqual(result, 0)
        self.assertEqual(process.call_count, 1)
        self.assertIn("discovered no ignored", output)

    def test_listing_launch_failure_timeout_and_nonzero_are_not_green(self):
        listing_command = [
            "cargo", "test", "--locked", "--bin", "carnet-echo",
            "--", "--list", "--ignored",
        ]
        failures = [
            (OSError("cargo missing"), "cargo missing"),
            (
                subprocess.TimeoutExpired(listing_command, 120, output="partial list"),
                "partial list",
            ),
            (subprocess.CompletedProcess(listing_command, 2, stdout="listing failed"), "listing failed"),
        ]
        for failure, expected in failures:
            with self.subTest(expected=expected):
                patch_options = (
                    {"return_value": failure}
                    if isinstance(failure, subprocess.CompletedProcess)
                    else {"side_effect": failure}
                )
                with mock.patch.object(
                    run_gui_tests.subprocess, "run", **patch_options
                ) as process:
                    result, output = self.run_with_environment({}, run_gui_tests.main)
                self.assertNotEqual(result, 0)
                self.assertIn(expected, output)
                self.assertEqual(process.call_count, 1)
                self.assertEqual(
                    process.call_args.kwargs["timeout"],
                    run_gui_tests.LIST_TIMEOUT_SECONDS,
                )

    def test_tests_run_separately_with_exact_selection_and_no_live_opt_in(self):
        listing = """community_ui::tests::reply_button_handler_persists_choice_for_reopening: test
library_ui::gtk_tests::confirmed_excerpt_and_review_survive_restart: test

2 tests, 0 benchmarks\n"""
        successful = (
            "test result: ok. 1 passed; 0 failed; 0 ignored; "
            "0 measured; 0 filtered out; finished"
        )
        results = [
            subprocess.CompletedProcess(["cargo", "test", "--", "--list"], 0, stdout=listing),
            subprocess.CompletedProcess(["cargo", "test", "first"], 0, stdout=successful),
            subprocess.CompletedProcess(["cargo", "test", "second"], 0, stdout=successful),
        ]
        with mock.patch.object(run_gui_tests.subprocess, "run", side_effect=results) as process:
            result, output = self.run_with_environment(
                {"CARNET_ECHO_LIVE_GUI": "1"}, run_gui_tests.main
            )
        self.assertEqual(result, 0, output)
        calls = process.call_args_list
        self.assertEqual(len(calls), 3)
        self.assertEqual(calls[0].kwargs["timeout"], run_gui_tests.LIST_TIMEOUT_SECONDS)
        self.assertNotIn("CARNET_ECHO_LIVE_GUI", calls[0].kwargs["env"])
        test_names = (
            "community_ui::tests::reply_button_handler_persists_choice_for_reopening",
            "library_ui::gtk_tests::confirmed_excerpt_and_review_survive_restart",
        )
        for call, test_name in zip(calls[1:], test_names):
            command = call.args[0]
            self.assertIn(test_name, command)
            cargo_separator = command.index("--", command.index("cargo"))
            self.assertEqual(command[cargo_separator + 1:], ["--ignored", "--exact"])
            self.assertEqual(call.kwargs["timeout"], run_gui_tests.GUI_TEST_TIMEOUT_SECONDS)
            self.assertNotIn("CARNET_ECHO_LIVE_GUI", call.kwargs["env"])


if __name__ == "__main__":
    unittest.main()
