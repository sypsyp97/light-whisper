import re
import unittest

from identifier_replay import new_rows, source_key


class IdentifierReplayTests(unittest.TestCase):
    def test_rescue_sources_and_contrasts(self):
        from identifier_replay import rescue_rows

        rows = rescue_rows(seed=17)
        self.assertEqual(rows, rescue_rows(seed=17))
        original_keys = {source_key(r["source"]) for r in new_rows()}
        rescue_keys = {source_key(r["source"]) for r in rows}
        self.assertEqual(len(rescue_keys), len(rows))
        self.assertTrue(original_keys.isdisjoint(rescue_keys))
        identity = [r for r in rows if r["category"] == "identity_contrast"]
        self.assertTrue(identity)
        for row in identity:
            self.assertEqual(row["source"], row["target"])
        self.assertTrue(any(r["category"] == "spoken_alias" and "爱疯" in r["source"]
                            and "iPhone" in r["target"] and "爱疯" not in r["target"]
                            for r in rows))
        technical = [r for r in rows if r["category"] == "technical"]
        for term in ("USB", "UTF"):
            with self.subTest(term=term):
                self.assertTrue(any(term in r["target"] and term not in r["source"]
                                    for r in technical))

    def test_source_key(self):
        self.assertEqual(source_key(" Ａ\tStraße\u3000２\n"), "astrasse2")
        self.assertNotEqual(source_key("1.02"), source_key("102"))

    def test_rows_are_reproducible_and_unique(self):
        rows = new_rows(seed=17)
        self.assertIsInstance(rows, list)
        self.assertEqual(rows, new_rows(seed=17))
        keys = set()
        for row in rows:
            self.assertIsInstance(row, dict)
            for field in ("source", "target", "category"):
                self.assertIsInstance(row[field], str)
                self.assertTrue(row[field].strip())
            key = source_key(row["source"])
            self.assertNotIn(key, keys, row["source"])
            keys.add(key)

    def test_multilingual_positive_and_protected_labels(self):
        rows = new_rows()
        for language in ("zh", "en", "de"):
            for kind, pattern in (("product", r"(?=[^\n]*[A-Za-z])(?=[^\n]*[0-9])"),
                                  ("version", r"[0-9]+\.[0-9]+")):
                category = f"{kind}_{language}"
                with self.subTest(category=category):
                    self.assertTrue(any(
                        row["category"] == category and row["source"] != row["target"]
                        and re.search(pattern, row["target"])
                        for row in rows
                    ))
        protected = [r for r in rows if r["category"] == "protected"]
        self.assertTrue(protected)
        for row in protected:
            self.assertEqual(row["source"], row["target"])
        self.assertTrue(any(r["category"] == "mixed" and r["source"] != r["target"]
                            for r in rows))
