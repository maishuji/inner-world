"""Display-free tests: python3 -B -m unittest discover -s .github/scripts -p test_run_desktop_tests.py -v"""

import importlib.util
import os
from pathlib import Path
import signal
import socket
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch

SPEC = importlib.util.spec_from_file_location(
    "desktop_runner", Path(__file__).with_name("run_desktop_tests.py")
)
runner = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(runner)


class DesktopRunnerTests(unittest.TestCase):
    def test_allowlist_defaults_and_selection(self):
        self.assertEqual(len(runner.select_tests([])), 7)
        self.assertIn("tests/community_local.py", runner.TESTS)
        self.assertEqual(runner.select_tests(["tests/community_local.py"]),
                         ["tests/community_local.py"])
        self.assertEqual(runner.select_tests([runner.TESTS[0]]), [runner.TESTS[0]])
        for paths in (["../tests/community_demo.py"], ["tests/unknown.py"],
                      ["/bin/true"], [runner.TESTS[0]] * 2):
            with self.subTest(paths=paths), self.assertRaises(ValueError):
                runner.select_tests(paths)

    def test_timeout_validation(self):
        for value in ("0", "601", "nan", "1.5"):
            with self.subTest(value=value), self.assertRaises(Exception):
                runner.timeout_value(value)
        self.assertEqual(runner.timeout_value("600"), 600)

    def test_environment_isolation_preserves_display_auth(self):
        inherited = dict(DISPLAY=":0", XAUTHORITY="/original/auth", WAYLAND_DISPLAY="wayland-0",
                         DBUS_SESSION_BUS_ADDRESS="host", DBUS_STARTER_ADDRESS="host",
                         AT_SPI_BUS_ADDRESS="host", OPENAI_API_KEY="secret",
                         ANTHROPIC_API_KEY="secret", CODEX_API_KEY="secret",
                         GEMINI_API_KEY="secret", CARNET_ECHO_LIVE_GUI="1")
        with tempfile.TemporaryDirectory() as temporary:
            env = runner.isolated_environment(Path(temporary), inherited)
            self.assertEqual(env["GSETTINGS_BACKEND"], "memory")
            self.assertEqual(env["GTK_USE_PORTAL"], "0")
            for key in ("DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY"):
                self.assertEqual(env[key], inherited[key])
            for key in inherited:
                if key not in ("DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY"):
                    self.assertNotIn(key, env)
            self.assertEqual(Path(env["XDG_RUNTIME_DIR"]).stat().st_mode & 0o777, 0o700)
        self.assertEqual(inherited["OPENAI_API_KEY"], "secret")

    def test_private_address_requires_exact_socket(self):
        with tempfile.TemporaryDirectory() as temporary:
            runtime = Path(temporary)
            (runtime / "at-spi").mkdir()
            endpoint = runtime / "at-spi/bus_0"
            address = "unix:path=" + str(endpoint)
            with socket.socket(socket.AF_UNIX) as server:
                server.bind(str(endpoint))
                self.assertEqual(runner.private_address(address, runtime), address)
                self.assertEqual(runner.private_address(address + ",guid=" + "a" * 32, runtime),
                                 address + ",guid=" + "a" * 32)
                for invalid in ("unix:path=/run/user/1000/at-spi/bus_0", "tcp:host=localhost",
                                address + ";unix:path=/host", address + ",other=bad"):
                    with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                        runner.private_address(invalid, runtime)
            endpoint.unlink()
            endpoint.touch()
            with self.assertRaises(ValueError):
                runner.private_address(address, runtime)

    def test_summary_and_exit_propagation(self):
        good = "Ran 5 tests in 0.1s\n\nOK\n"
        self.assertEqual(runner.test_result(0, good), 0)
        for output in ("", "Ran 0 tests in 0.1s\nOK\n", "Ran 1 test in 0.1s\nFAILED\n",
                       good + good):
            with self.subTest(output=output):
                self.assertEqual(runner.test_result(0, output), 1)
        self.assertEqual(runner.test_result(7, good), 7)
        self.assertEqual(runner.test_result(-signal.SIGTERM, good), 143)
        self.assertEqual(runner.test_result(124, ""), 124)

    def test_output_reading_limit_accepts_exact_boundary(self):
        with tempfile.TemporaryFile(mode="w+b") as log:
            log.write(b"x" * 32)
            with patch.object(runner, "MAX_OUTPUT_BYTES", 32):
                self.assertEqual(runner.read_output(log), "x" * 32)

    def test_output_overflow_rejects_even_valid_success_suffix(self):
        with tempfile.TemporaryFile(mode="w+b") as log:
            log.write(b"x" * 33 + b"\nRan 1 test in 0.1s\n\nOK\n")
            with patch.object(runner, "MAX_OUTPUT_BYTES", 32):
                with self.assertRaisesRegex(ValueError, "refusing truncated evidence"):
                    runner.read_output(log)

    def test_rejects_all_skipped_summary(self):
        self.assertEqual(runner.test_result(0, "Ran 5 tests in 0.1s\n\nOK (skipped=5)\n"), 1)

    def test_rejects_partially_skipped_summary(self):
        self.assertEqual(runner.test_result(0, "Ran 5 tests in 0.1s\n\nOK (skipped=1)\n"), 1)

    def test_rejects_failure_followed_by_ok(self):
        self.assertEqual(runner.test_result(
            0, "Ran 5 tests in 0.1s\nFAILED (failures=1)\nOK\n"), 1)

    def test_rejects_other_incoherent_or_qualified_success(self):
        for output in (
            "Ran 5 tests in 0.1s\nOK (expected failures=1)\n",
            "Ran 5 tests in 0.1s\nOK (unexpected successes=1)\n",
            "Ran 5 tests in 0.1s\nOK\nOK\n",
            "OK\nRan 5 tests in 0.1s\nOK\n",
            "Ran 5 tests in 0.1s\nOK\nFAILED\n",
            "Ran 5 tests in 0.1s\nOK\ntrailing output\n",
            "Ran 5 tests in 0.1s\nRan 1 test in 0.1s\nOK\n",
        ):
            with self.subTest(output=output):
                self.assertEqual(runner.test_result(0, output), 1)

    @patch.object(runner.subprocess, "Popen")
    def test_overflow_preserves_child_failure_timeout_and_signal(self, popen):
        for status, expected in ((7, 7), (-signal.SIGTERM, 143), (0, 1), ("timeout", 124)):
            with self.subTest(status=status):
                process = Mock()
                if status == "timeout":
                    process.wait.side_effect = [subprocess.TimeoutExpired("fake", 1), -9]
                else:
                    process.wait.return_value = status

                def spawn(*args, **kwargs):
                    kwargs["stdout"].write(b"x" * 33)
                    return process

                popen.side_effect = spawn
                with patch.object(runner, "MAX_OUTPUT_BYTES", 32), \
                        patch("sys.stderr") as stderr:
                    self.assertEqual(runner.run_test(runner.TESTS[0], 1), expected)
                    self.assertIn("refusing truncated evidence", "".join(
                        call.args[0] for call in stderr.write.call_args_list
                    ))
                if status == "timeout":
                    process.kill.assert_called_once_with()
                    self.assertEqual(process.wait.call_count, 2)

    @patch.object(runner.subprocess, "Popen")
    def test_test_timeout_kills_and_reaps(self, popen):
        process = popen.return_value
        process.wait.side_effect = [subprocess.TimeoutExpired("fake", 1), -9]
        self.assertEqual(runner.run_test(runner.TESTS[0], 1), 124)
        process.kill.assert_called_once_with()
        self.assertEqual(process.wait.call_count, 2)

    @patch.object(runner.os, "waitpid", side_effect=ChildProcessError)
    @patch.object(runner.os, "killpg")
    @patch.object(runner.time, "sleep")
    def test_cleanup_signals_only_owned_group_and_reaps(self, sleep, killpg, waitpid):
        process = Mock(pid=4321)
        runner.cleanup_group(process)
        self.assertEqual(killpg.call_args_list,
                         [unittest.mock.call(4321, signal.SIGTERM),
                          unittest.mock.call(4321, signal.SIGKILL)])
        process.wait.assert_called_once_with(timeout=5)
        waitpid.assert_called_once_with(-4321, os.WNOHANG)

    def fake_private_run(self, wait_side_effect=None, code=0):
        process = Mock(pid=4321)
        process.wait.return_value = code
        if wait_side_effect:
            process.wait.side_effect = wait_side_effect
        observed = {}

        def spawn(command, **kwargs):
            observed["command"] = command
            observed["kwargs"] = kwargs
            config = Path(command[1].split("=", 1)[1])
            observed["config"] = config.read_text()
            observed["root"] = config.parent
            return process

        with patch.object(runner.ctypes, "CDLL") as libc, \
                patch.object(runner.subprocess, "Popen", side_effect=spawn), \
                patch.object(runner, "cleanup_group") as cleanup:
            libc.return_value.prctl.return_value = 0
            result = runner.run_private([runner.TESTS[0]], 1)
            cleanup.assert_called_once_with(process)
        self.assertFalse(observed["root"].exists())
        return result, observed

    def test_private_command_has_no_service_activation_and_preserves_exit(self):
        result, observed = self.fake_private_run(code=7)
        self.assertEqual(result, 7)
        self.assertNotIn("servicedir", observed["config"])
        self.assertNotIn("include", observed["config"])
        self.assertTrue(observed["kwargs"]["start_new_session"])
        self.assertEqual(observed["kwargs"]["env"]["GSETTINGS_BACKEND"], "memory")
        self.assertEqual(observed["command"][0], "dbus-run-session")

    def test_outer_timeout_still_cleans_group(self):
        result, _ = self.fake_private_run(subprocess.TimeoutExpired("fake", 26))
        self.assertEqual(result, 124)

    @patch.object(runner, "run_private", side_effect=FileNotFoundError("dbus-run-session"))
    def test_missing_dependency_is_not_success(self, private):
        self.assertEqual(runner.main([]), 127)

    @patch.object(runner, "run_private")
    def test_invalid_cli_never_launches(self, private):
        with self.assertRaises(SystemExit) as error:
            runner.main(["tests/unknown.py"])
        self.assertEqual(error.exception.code, 2)
        private.assert_not_called()

    def test_worker_rejects_address_before_test_spawn_and_cleans_launcher(self):
        repository = Mock()
        repository.GLib.Error = RuntimeError
        bus = repository.Gio.bus_get_sync.return_value
        bus.call_sync.return_value.unpack.return_value = ("unix:path=/host/socket",)
        with patch.dict("sys.modules", {"gi": Mock(), "gi.repository": repository}), \
                patch.dict(os.environ, {"XDG_RUNTIME_DIR": "/private/runtime"}), \
                patch.object(runner.subprocess, "Popen") as popen, \
                patch.object(runner, "run_test") as run_test:
            launcher = popen.return_value
            launcher.poll.return_value = None
            with self.assertRaises(ValueError):
                runner.worker([runner.TESTS[0]], 1)
            run_test.assert_not_called()
            popen.assert_called_once_with(
                [runner.LAUNCHER, "--launch-immediately", "--a11y=1"]
            )
            launcher.terminate.assert_called_once_with()
            launcher.wait.assert_called_once_with(timeout=3)

    @patch.object(runner, "worker")
    @patch.dict(os.environ, {"XDG_RUNTIME_DIR": "/run/user/1000"}, clear=True)
    def test_worker_rejects_host_runtime_before_launch(self, worker):
        self.assertEqual(runner.main(["--private-worker"]), 1)
        worker.assert_not_called()


if __name__ == "__main__":
    unittest.main()
