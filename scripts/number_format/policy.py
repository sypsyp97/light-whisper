"""Reproduce the fixed ambiguous-clock policy and evaluate full native outputs."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile

import numpy as np

from corpus import spoken
from features import DEST, EXTRA, HERE, clock_evidence, legacy_features
from train import matrix, observations, score_rows, source, splits

BASELINE_SHA256 = "fd52f986281603c70f69e829f61d839e1093b8eaa1ca75349c95b65c54906450"


def pack_baseline(path):
    blob = path.read_bytes()
    if hashlib.sha256(blob).hexdigest() != BASELINE_SHA256:
        raise ValueError("Expected the frozen first-generation weight artifact")
    return blob[2:6] + b"".join(
        i.to_bytes(2, "little") + bytes([v]) for i, v in enumerate(blob[6:]) if v
    )


def final_scores(rows):
    blob = (DEST / "weights.i8").read_bytes()
    coeff = np.frombuffer(blob[4:], dtype=np.int8)
    scores = score_rows(rows, matrix(rows, len(coeff), "routed"), coeff, "routed")
    sparse = (DEST / "legacy-clock.i8").read_bytes()
    previous = {int.from_bytes(sparse[i:i+2], "little"): int.from_bytes(sparse[i+2:i+3], "little", signed=True)
                for i in range(4, len(sparse), 3)}
    for i, row in enumerate(rows):
        g, left, right = observations(row)
        if not scores[i] or not row.clock or (g == 2 and "点零" not in row.span and "点〇" not in row.span):
            continue
        anchor, risk = clock_evidence(left, right)
        preamble = re.split(r"[。！？!?；;\r\n]", row.left[-40:])[-1]
        indexed = left in EXTRA[12] and any(w in preamble for w in EXTRA[15])
        buckets = {h % 8192 for h in legacy_features(g, left, right)}
        v1 = sum(previous.get(b, 0) for b in buckets)
        start = 2 * (g - 1)
        cutoff = int.from_bytes(sparse[start:start+2], "little", signed=True)
        if risk or indexed or not (anchor or (not left and not right) or v1 >= cutoff):
            scores[i] = 0
    return scores, np.frombuffer(blob[:4], dtype="<i2")


def native_report(rows):
    # The independent dataset labels name one target and preserve the rest.
    # Enumerating written cardinals supplies the expected arithmetic rendering.
    values = {spoken(n): n for n in range(100)}
    def number(s):
        s = s.replace("〇", "零").replace("两", "二").replace("兩", "二")
        if len(s) > 1 and s.startswith("零"):
            s = s[1:]
        return values[s[1:] if s.startswith("一十") else s]
    with tempfile.TemporaryDirectory() as tmp:
        exe = Path(tmp) / "format.exe"
        subprocess.run(["rustc", "--edition=2021", "-O", str(HERE / "candidates.rs"), "-o", str(exe)], check=True)
        data = b"".join(r.text.encode() + b"\0" for r in rows)
        outputs = subprocess.run([str(exe), "--format"], input=data, capture_output=True, check=True).stdout.decode().split("\0")[:-1]
    result = {}
    for row, output in zip(rows, outputs, strict=True):
        expected = row.text
        if row.positive:
            if row.clock:
                h, m = row.span[:-1].split("点")
                replacement = f"{number(h)}:{number(m):02}"
            else:
                replacement = str(number(row.span))
            expected = row.left + replacement + row.right
        tags = {"all", source(row), "clock" if row.clock else "model"}
        if row.family.startswith("dsh:"):
            tags.add(row.family.split(":")[1])
        for tag in tags:
            c = result.setdefault(tag, Counter())
            c["n"] += 1
            c["targets"] += row.positive
            c["exact"] += output == expected
            c["hit"] += row.positive and output == expected
            c["wrong"] += output != expected and output != row.text
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference", type=Path, help="write deployed policy scores on the fixed selection cohort")
    parser.add_argument("--report", type=Path, help="write native full-utterance counts")
    parser.add_argument("--pack-legacy", type=Path, help="repack a verified first-generation weights.i8")
    args = parser.parse_args()
    if args.pack_legacy:
        (DEST / "legacy-clock.i8").write_bytes(pack_baseline(args.pack_legacy))
    if args.reference or args.report:
        _, _, rows, _, _ = splits(rating_tables=True)
        if args.reference:
            scores, thresholds = final_scores(rows)
            with args.reference.open("w", encoding="utf-8") as f:
                for row, score in zip(rows, scores):
                    rid = int(row.clock)
                    obj = dict(left=row.left, span=row.span, right=row.right, clock=row.clock,
                               route=rid, score=int(score), rewrite=bool(score >= thresholds[rid]))
                    f.write(json.dumps(obj, ensure_ascii=False) + "\n")
        if args.report:
            result = native_report(rows)
            print(json.dumps(result))
            args.report.write_text(json.dumps(result, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
