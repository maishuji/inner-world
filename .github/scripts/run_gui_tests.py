#!/usr/bin/env python3
"""Run each ignored GTK binary test in its own isolated display process."""

import os
import re
import subprocess
import sys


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


def run(command):
    print("+", " ".join(command), flush=True)
    environment = os.environ.copy()
    environment.pop("CARNET_ECHO_LIVE_GUI", None)
    result = subprocess.run(
        command,
        check=False,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        env=environment,
    )
    print(result.stdout, end="", flush=True)
    if not is_single_test_success(result.returncode, result.stdout):
        print("GUI test did not execute exactly one passing test", file=sys.stderr)
        return 1
    return 0


def main():
    listing = subprocess.run(
        ["cargo", "test", "--locked", "--bin", "carnet-echo", "--", "--list", "--ignored"],
        check=False,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    )
    print(listing.stdout, end="", flush=True)
    if listing.returncode:
        return listing.returncode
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
