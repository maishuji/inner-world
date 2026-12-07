import importlib.util
import pathlib
import unittest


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


if __name__ == "__main__":
    unittest.main()
