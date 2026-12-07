#!/usr/bin/env python3
"""Run each ignored GTK binary test in its own isolated display process."""

import os
import re
import subprocess
import sys


LIST_TIMEOUT_SECONDS = 120
GUI_TEST_TIMEOUT_SECONDS = 180
SUMMARY = re.compile(r"^(\d+) tests?, (\d+) benchmarks?$", re.MULTILINE)
TEST = re.compile(r"^([A-Za-z0-9_:]+): test$", re.MULTILINE)


def parse_ignored_tests(output):
    """Return test names from Cargo's ignored-test listing, rejecting ambiguity."""
    names = TEST.findall(output)
    summaries = SUMMARY.findall(output)
    if len(summaries) != 1:
        raise ValueError("expected exactly one Cargo test summary")
    test_count, _benchmark_count = map(int, summaries[0])
    if test_count == 0:
        raise ValueError("Cargo discovered no ignored binary tests")
    if len(names) != test_count:
        raise ValueError(
            f"Cargo reported {test_count} tests but listed {len(names)} test names"
        )
    if len(set(names)) != len(names):
        raise ValueError("Cargo listed duplicate ignored test names")
    return names


def is_single_test_success(returncode, output):
    """Require Cargo to report exactly one executed, passing test."""
    return returncode == 0 and re.search(
        r"^test result: ok\. 1 passed; 0 failed; 0 ignored;",
        output,
        re.MULTILINE,
    ) is not None


def _display_output(label, output):
    if output:
        if isinstance(output, bytes):
            output = output.decode(errors="replace")
        print(f"{label}:\n{output}", file=sys.stderr, flush=True)


def _report_timeout(context, command, error):
    print(
        f"{context} timed out after {error.timeout} seconds. Command: {command!r}",
        file=sys.stderr,
        flush=True,
    )
    _display_output("Captured stdout", error.stdout or error.output)
    _display_output("Captured stderr", error.stderr)


def run(command):
    print("+", " ".join(command), flush=True)
    environment = os.environ.copy()
    environment.pop("CARNET_ECHO_LIVE_GUI", None)
    try:
        result = subprocess.run(
            command,
            check=False,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            env=environment,
            timeout=GUI_TEST_TIMEOUT_SECONDS,
        )
    except subprocess.TimeoutExpired as error:
        _report_timeout("GUI test", command, error)
        return 1
    except OSError as error:
        print(
            f"Unable to launch GUI test. Command: {command!r}. Error: {error}",
            file=sys.stderr,
            flush=True,
        )
        return 1

    print(result.stdout, end="", flush=True)
    if result.returncode:
        print(
            f"GUI test command exited with status {result.returncode}. Command: {command!r}",
            file=sys.stderr,
            flush=True,
        )
        return 1
    if not is_single_test_success(result.returncode, result.stdout):
        print("GUI test did not execute exactly one passing test", file=sys.stderr)
        return 1
    return 0


def main():
    listing_command = [
        "cargo", "test", "--locked", "--bin", "carnet-echo", "--", "--list", "--ignored"
    ]
    listing_environment = os.environ.copy()
    listing_environment.pop("CARNET_ECHO_LIVE_GUI", None)
    try:
        listing = subprocess.run(
            listing_command,
            check=False,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            env=listing_environment,
            timeout=LIST_TIMEOUT_SECONDS,
        )
    except subprocess.TimeoutExpired as error:
        _report_timeout("Ignored GUI test discovery", listing_command, error)
        return 1
    except OSError as error:
        print(
            f"Unable to launch ignored GUI test discovery. Command: {listing_command!r}. Error: {error}",
            file=sys.stderr,
            flush=True,
        )
        return 1

    print(listing.stdout, end="", flush=True)
    if listing.returncode:
        print(
            f"Ignored GUI test discovery exited with status {listing.returncode}. "
            f"Command: {listing_command!r}",
            file=sys.stderr,
            flush=True,
        )
        return 1
    try:
        tests = parse_ignored_tests(listing.stdout)
    except ValueError as error:
        print(f"GUI test discovery failed: {error}", file=sys.stderr)
        return 1

    for name in tests:
        command = [
            "dbus-run-session",
            "--",
            "xvfb-run",
            "-a",
            "cargo",
            "test",
            "--locked",
            "--bin",
            "carnet-echo",
            name,
            "--",
            "--ignored",
            "--exact",
        ]
        if run(command):
            return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
