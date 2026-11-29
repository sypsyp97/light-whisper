"""Score frozen sentence annotations against a JSON list of real formatter outputs.

Segments are either verbatim KEEP context or [type, source, canonical rendering].
Clock minutes explicitly spoken with a leading zero use HH:MM (hour unpadded).
Ratings use a decimal point. Standalone hours retain 点. Units/spacing are copied.
Run with --identity for the raw transcript baseline, --inputs for the formatter
input batch, or --predictions PATH for the JSON array of observed strings.
"""
import argparse
import difflib
import hashlib
import json
import re
from collections import Counter
from pathlib import Path

FIXTURE = Path(__file__).with_name("fixtures") / "explicit_numbers_holdout.json"


def outside_span(a, b, spans):
    """Does a diff touch any unannotated text? Adjacent edits share a boundary."""
    for lo, hi in spans:
        if a == b:
            if lo < a < hi:
                return False
        elif lo <= a < hi:
            a = min(hi, b)
            if a == b:
                return False
    return True


KEEP_NUMERAL = re.compile(r"[零〇一二两兩三四五六七八九十百千万萬亿億]+")


def score(records, outputs):
    if len(outputs) != len(records) or not all(isinstance(s, str) for s in outputs):
        raise ValueError("expected one output string for each sentence")
    totals, hits = Counter(), Counter()
    exact = keep = keep_changed = changed = outside = 0
    wrong_candidates = outside_edits = keep_runs = changed_keep_runs = 0
    for record, observed in zip(records, outputs):
        segments = record["segments"]
        source = "".join(s if isinstance(s, str) else s[1] for s in segments)
        expected = "".join(s if isinstance(s, str) else s[2] for s in segments)
        exact += observed == expected
        changed += observed != source
        if source == expected:
            keep += 1
            keep_changed += observed != source
        # Locate differences in the expected string. Charge each changed region
        # to all annotated spans it intersects. Insertions at shared boundaries
        # are context edits; a neighbor's correct rendering earns its credit.
        diffs = [(a, b) for tag, a, b, _, _ in difflib.SequenceMatcher(
            None, expected, observed, autojunk=False).get_opcodes() if tag != "equal"]
        # A false edit is one wrong attempted annotated span or one contiguous
        # source-to-output edit outside annotated spans. This is text-edit
        # precision, independent of any internal scanner candidate telemetry.
        source_diffs = [(a, b) for tag, a, b, _, _ in difflib.SequenceMatcher(
            None, source, observed, autojunk=False).get_opcodes() if tag != "equal"]
        spans, source_spans = [], []
        cursor = raw_cursor = 0
        for part in segments:
            if isinstance(part, str):
                for match in KEEP_NUMERAL.finditer(part):
                    lo, hi = raw_cursor + match.start(), raw_cursor + match.end()
                    keep_runs += 1
                    changed_keep_runs += any(a < hi and b > lo for a, b in source_diffs)
                cursor += len(part)
                raw_cursor += len(part)
                continue
            kind, original, target = part
            raw_end = raw_cursor + len(original)
            end = cursor + len(target)
            totals[kind] += 1
            correct = not any(a < end and b > cursor for a, b in diffs)
            touched = any(a < raw_end and b > raw_cursor for a, b in source_diffs)
            hits[kind] += correct
            wrong_candidates += touched and not correct
            source_spans.append((raw_cursor, raw_end))
            raw_cursor = raw_end
            spans.append((cursor, end))
            cursor = end
        # A maximal replacement in source coordinates can absorb an extra
        # output character. Expected coordinates expose that insertion.
        context_groups = max(sum(outside_span(a, b, source_spans) for a, b in source_diffs),
                             sum(outside_span(a, b, spans) for a, b in diffs))
        outside_edits += context_groups
        outside += context_groups > 0
    attempted = hits.total() + wrong_candidates + outside_edits
    return {"sentences": len(records), "exact": exact, "changed_sentences": changed,
            "keep_sentences": keep, "keep_over_edits": keep_changed,
            "protected_numeral_runs": keep_runs, "changed_protected_numeral_runs": changed_keep_runs,
            "sentences_with_context_errors": outside,
            "edit_hits": hits.total(), "edit_total": totals.total(),
            "edit_tpr": hits.total() / totals.total(),
            "wrong_candidate_edits": wrong_candidates, "outside_edit_groups": outside_edits,
            "edit_precision": hits.total() / attempted if attempted else None,
            "per_type": {k: [hits[k], n] for k, n in sorted(totals.items())}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--identity", action="store_true")
    mode.add_argument("--inputs", action="store_true")
    mode.add_argument("--predictions", type=Path)
    args = parser.parse_args()
    records = json.loads(FIXTURE.read_bytes())
    inputs = ["".join(s if isinstance(s, str) else s[1] for s in r["segments"])
              for r in records]
    if args.inputs:
        print(json.dumps(inputs))
        return
    outputs = inputs if args.identity else json.loads(args.predictions.read_bytes())
    report = score(records, outputs)
    report["fixture_sha256"] = hashlib.sha256(FIXTURE.read_bytes()).hexdigest()
    print(json.dumps(report, indent=2))
    raise SystemExit(int(report["exact"] != len(records)))


if __name__ == "__main__":
    main()
