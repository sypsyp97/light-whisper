import contextlib
import io
import subprocess
import sys
import unittest
from unittest.mock import patch

import check_dictation_numbers

from evaluate_dictation_numbers import score


class DictationNumberMetrics(unittest.TestCase):
    def test_report_only_changes_corpus_verdict_but_propagates_driver_errors(self):
        def echo_driver(argv, **kwargs):
            return subprocess.CompletedProcess(argv, 0, stdout=kwargs.get("input", ""))

        for flags, expected in [([], 1), (["--report-only"], 0)]:
            with patch.object(sys, "argv", ["scanner", *flags]), \
                 patch.object(subprocess, "run", side_effect=echo_driver), \
                 contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(check_dictation_numbers.main(), expected)
        with patch.object(sys, "argv", ["scanner", "--report-only"]), \
             patch.object(subprocess, "run", side_effect=subprocess.CalledProcessError(1, "cargo")), \
             self.assertRaises(subprocess.CalledProcessError):
            check_dictation_numbers.main()

    def test_report_only_rejects_incomplete_second_driver_response(self):
        calls = 0

        def drop_second_pass(argv, **kwargs):
            nonlocal calls
            if "input" not in kwargs:
                return subprocess.CompletedProcess(argv, 0)
            calls += 1
            reply = kwargs["input"] if calls == 1 else ""
            return subprocess.CompletedProcess(argv, 0, stdout=reply)

        with patch.object(sys, "argv", ["scanner", "--report-only"]), \
             patch.object(subprocess, "run", side_effect=drop_second_pass), \
             contextlib.redirect_stdout(io.StringIO()), self.assertRaises(ValueError):
            check_dictation_numbers.main()

    def test_budget_requires_hits_limits_false_edits_and_requires_stability(self):
        for hits, wrong, outside, unstable, expected in [
            (68, 1, 1, False, 0), (67, 0, 0, False, 1),
            (0, 0, 0, False, 1), (68, 2, 1, False, 1),
            (68, 0, 0, True, 1),
        ]:
            with self.subTest(hits=hits, wrong=wrong, outside=outside, unstable=unstable):
                def driver(argv, **kwargs):
                    inputs = kwargs.get("input", "")
                    if unstable:
                        inputs = "".join(line + "61" + "\n" for line in inputs.splitlines())
                    return subprocess.CompletedProcess(argv, 0, stdout=inputs)

                report = {"exact": 0, "edit_hits": hits, "wrong_candidate_edits": wrong,
                          "outside_edit_groups": outside}
                with patch.object(sys, "argv", ["scanner", "--min-hits", "68",
                                                "--max-false-edits", "2"]), \
                     patch.object(subprocess, "run", side_effect=driver), \
                     patch.object(check_dictation_numbers, "score", return_value=report), \
                     contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(check_dictation_numbers.main(), expected)

    def test_adjacent_numeric_edits_and_extraneous_output(self):
        records = [{"segments": [["quantity", "三", "3"], ["quantity", "四", "4"]]}]
        for observed, hits, extra in [
            ("34", 2, 0), ("3四", 1, 0), ("三四", 0, 0),
            ("3@4", 2, 1), ("34!", 2, 1),
        ]:
            with self.subTest(observed=observed):
                report = score(records, [observed])
                self.assertEqual(report["edit_hits"], hits)
                self.assertEqual(report["outside_edit_groups"], extra)
                self.assertEqual(report["sentences_with_context_errors"], int(extra > 0))

    def test_reports_protected_runs_and_wrong_rendering_separately(self):
        records = [{"segments": ["三心二意，库存", ["quantity", "四", "4"], "个。"]}]
        report = score(records, ["3心二意，库存5个。"])
        self.assertEqual(report["edit_hits"], 0)
        self.assertEqual(report["wrong_candidate_edits"], 1)
        self.assertEqual(report["outside_edit_groups"], 1)
        self.assertEqual(report["protected_numeral_runs"], 2)
        self.assertEqual(report["changed_protected_numeral_runs"], 1)
        self.assertEqual(report["edit_precision"], 0)


if __name__ == "__main__":
    unittest.main()
