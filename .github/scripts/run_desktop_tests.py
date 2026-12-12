#!/usr/bin/env python3
"""Run existing desktop tests without changing host accessibility settings.

From the repository root (build the normal debug binary first):
    python3 .github/scripts/run_desktop_tests.py
    python3 .github/scripts/run_desktop_tests.py tests/community_disclosure.py --timeout 120

Defaults to all seven allowlisted scripts. Requires Linux, a working inherited
X11/display authorization, dbus-run-session, the AT-SPI launcher, and Python GI.
No display server is started; windows still appear on the inherited display.
Exit codes: child failure unchanged (signals use 128+signal), 124 timeout,
127 missing dependency, 1 invalid evidence/setup, 2 invalid CLI arguments.
"""

import argparse
import ctypes
import os
from pathlib import Path
import re
import signal

import stat
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
LAUNCHER = "/usr/libexec/at-spi-bus-launcher"
TESTS = tuple("tests/" + name + ".py" for name in (
    "community_disclosure", "community_demo", "community_failures",
    "community_introductions", "community_local", "community_scripted", "desktop_launch",
))


def timeout_value(value):
    """Accept only bounded integral per-script timeouts."""
    try:
        number = int(value)
    except ValueError as error:
        raise argparse.ArgumentTypeError("timeout must be an integer") from error
    if not 1 <= number <= 600:
        raise argparse.ArgumentTypeError("timeout must be between 1 and 600 seconds")
    return number


def select_tests(paths):
    """Reject arbitrary commands, aliases, duplicates, and empty execution plans."""
    selected = list(paths) if paths else list(TESTS)
    if any(path not in TESTS for path in selected) or len(set(selected)) != len(selected):
        raise ValueError("choose distinct paths from: " + ", ".join(TESTS))
    return selected


def isolated_environment(root, inherited):
    """Preserve display/authentication while replacing persistence and bus state."""
    env = dict(inherited)
    for key in list(env):
        if key.startswith("DBUS_") or key in (
            "AT_SPI_BUS_ADDRESS", "CARNET_ECHO_LIVE_GUI", "CARNET_ECHO_NOTE",
            "CARNET_ECHO_THEME", "CARNET_ECHO_TEST_BINARY",
        ) or key.endswith(("_API_KEY", "_ACCESS_TOKEN", "_AUTH_TOKEN")):
            env.pop(key)
    for key, name in (("HOME", "home"), ("XDG_RUNTIME_DIR", "runtime"),
                      ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
                      ("XDG_CACHE_HOME", "cache"), ("TMPDIR", "tmp")):
        directory = root / name
        directory.mkdir(mode=0o700)
        env[key] = str(directory)
    env.update(GSETTINGS_BACKEND="memory", GTK_A11Y="atspi", GTK_USE_PORTAL="0",
               GIO_USE_VFS="local", NO_AT_BRIDGE="0", PYTHONDONTWRITEBYTECODE="1")
    return env


def private_address(address, runtime):
    """Require exactly one local socket at the launcher's private runtime path."""
    expected = str(Path(runtime) / "at-spi/bus_0")
    pattern = r"unix:path=" + re.escape(expected) + r"(?:,guid=[0-9a-fA-F]{32})?"
    if re.fullmatch(pattern, address) is None:
        raise ValueError("AT-SPI returned a non-private or unsupported address: " + repr(address))
    if not stat.S_ISSOCK(Path(expected).lstat().st_mode):
        raise ValueError("private AT-SPI endpoint is not a socket")
    return address


def exit_code(code):
    return code if code >= 0 else 128 - code


MAX_OUTPUT_BYTES = 1024 * 1024


def read_output(log):
    """Bound memory use; never accept evidence from truncated subprocess output."""
    log.seek(0)
    captured = log.read(MAX_OUTPUT_BYTES + 1)
    if len(captured) > MAX_OUTPUT_BYTES:
        raise ValueError(f"desktop output exceeded {MAX_OUTPUT_BYTES} bytes; refusing truncated evidence")
    return captured.decode("utf-8", errors="replace")


def test_result(code, output):
    """A zero process status alone is not evidence that unittest ran tests."""
    if code:
        return exit_code(code)
    lines = output.splitlines()
    ran = [index for index, line in enumerate(lines) if line.startswith("Ran ")]
    results = [index for index, line in enumerate(lines)
               if re.match(r"(?:OK|FAILED)\b", line)]
    terminal = re.search(
        r"(?:\A|\n)Ran ([1-9][0-9]*) tests? in [0-9]+(?:\.[0-9]+)?s\n\nOK\n*\Z",
        output,
    )
    if (len(ran) != 1 or len(results) != 1 or terminal is None
            or re.search(r"\bFAILED\b", output)):
        print("ERROR: expected one terminal nonzero Ran summary and exact OK; "
              "skips, qualified success, or conflicting results are not accepted", file=sys.stderr)
        return 1
    return 0


def run_test(path, timeout):
    print("TEST " + path, flush=True)
    # A file avoids unbounded pipe waits if a descendant inherits stdout.
    with tempfile.TemporaryFile(mode="w+b") as log:
        process = subprocess.Popen([sys.executable, str(ROOT / path), "-v"],
                                   cwd=ROOT, stdout=log, stderr=subprocess.STDOUT)
        try:
            code = process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            print(f"ERROR: {path} exceeded {timeout}s", file=sys.stderr)
            process.kill()
            process.wait(timeout=5)
            code = 124
        try:
            output = read_output(log)
        except ValueError as error:
            print(f"ERROR: {path}: {error}", file=sys.stderr)
            return exit_code(code) if code else 1
        print(output, end="", flush=True)
        return test_result(code, output)


def worker(paths, timeout):
    # GI is imported only in the private session; unit tests need no GI/display.
    from gi.repository import Gio, GLib

    launcher = subprocess.Popen([LAUNCHER, "--launch-immediately", "--a11y=1"])
    try:
        bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        deadline = time.monotonic() + 10
        address = None
        while time.monotonic() < deadline:
            if launcher.poll() is not None:
                raise RuntimeError("AT-SPI launcher exited before publishing its address")
            try:
                address = bus.call_sync(
                    "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus", "GetAddress",
                    None, GLib.VariantType.new("(s)"), Gio.DBusCallFlags.NO_AUTO_START,
                    500, None,
                ).unpack()[0]
                break
            except GLib.Error:
                time.sleep(0.05)
        if address is None:
            raise RuntimeError("private AT-SPI address unavailable after 10s")
        os.environ["AT_SPI_BUS_ADDRESS"] = private_address(address, os.environ["XDG_RUNTIME_DIR"])
        print("Private AT-SPI endpoint verified", flush=True)
        for path in paths:
            code = run_test(path, timeout)
            if code:
                return code
        return 0
    finally:
        launcher.terminate()
        try:
            launcher.wait(timeout=3)
        except subprocess.TimeoutExpired:
            launcher.kill()
            launcher.wait(timeout=3)


def cleanup_group(process):
    """Kill only our new session group and reap adopted descendants (Linux)."""
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(process.pid, sig)
        except ProcessLookupError:
            pass
        if sig == signal.SIGTERM:
            time.sleep(0.2)
    process.wait(timeout=5)
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        try:
            pid, _ = os.waitpid(-process.pid, os.WNOHANG)
        except ChildProcessError:
            return
        if pid == 0:
            time.sleep(0.02)
    raise RuntimeError("private process group did not finish cleanup within 5s")


def run_private(paths, timeout):
    # Become a subreaper so orphaned registry/daemon children can be reaped.
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.prctl(36, 1, 0, 0, 0) != 0:  # Linux PR_SET_CHILD_SUBREAPER
        raise OSError(ctypes.get_errno(), "cannot enable private child reaping")
    with tempfile.TemporaryDirectory(prefix="carnet-desktop-") as temporary:
        root = Path(temporary)
        env = isolated_environment(root, os.environ)
        config = root / "session.conf"
        config.write_text(
            "<busconfig><type>session</type><listen>unix:path="
            + str(root / "runtime/session-bus")
            + "</listen><auth>EXTERNAL</auth><policy context=\"default\">"
            "<allow send_destination=\"*\"/><allow receive_sender=\"*\"/>"
            "<allow own=\"*\"/></policy></busconfig>", encoding="utf-8",
        )
        command = ["dbus-run-session", "--config-file=" + str(config), "--",
                   sys.executable, str(Path(__file__).resolve()), "--private-worker",
                   "--timeout", str(timeout), *paths]
        process = subprocess.Popen(command, cwd=ROOT, env=env, start_new_session=True)
        try:
            return exit_code(process.wait(timeout=20 + len(paths) * (timeout + 5)))
        except subprocess.TimeoutExpired:
            print("ERROR: private desktop session exceeded its overall deadline", file=sys.stderr)
            return 124
        finally:
            cleanup_group(process)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("paths", nargs="*", help="allowlisted test paths; default: all seven")
    parser.add_argument("--timeout", type=timeout_value, default=120,
                        help="per-script deadline, 1–600 seconds (default: 120)")
    parser.add_argument("--private-worker", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    try:
        paths = select_tests(args.paths)
    except ValueError as error:
        parser.error(str(error))
    try:
        if args.private_worker:
            # This entry is internal; do not allow it to use a host runtime/bus.
            runtime = Path(os.environ.get("XDG_RUNTIME_DIR", "/"))
            if (not runtime.parent.name.startswith("carnet-desktop-")
                    or runtime.name != "runtime"
                    or os.environ.get("GSETTINGS_BACKEND") != "memory"
                    or os.environ.get("DBUS_SESSION_BUS_ADDRESS", "").split(",")[0]
                    != "unix:path=" + str(runtime / "session-bus")):
                raise ValueError("private worker requires the isolated parent environment")
            return worker(paths, args.timeout)
        return run_private(paths, args.timeout)
    except (FileNotFoundError, ImportError) as error:
        print(f"ERROR: missing desktop dependency: {error}", file=sys.stderr)
        return 127
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as error:
        print(f"ERROR: desktop runner: {error}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    raise SystemExit(main())
