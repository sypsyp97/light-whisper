"""Use the native scanner for complete-utterance calibration and selection."""
from collections import Counter
from pathlib import Path
import subprocess
import tempfile

from corpus import Row

HERE = Path(__file__).resolve().parent


def scan(rows):
    with tempfile.TemporaryDirectory() as tmp:
        exe = Path(tmp) / "candidates.exe"
        subprocess.run(["rustc", "--edition=2021", "-O", str(HERE / "candidates.rs"), "-o", str(exe)], check=True)
        data = b"".join(r.text.encode("utf-8") + b"\0" for r in rows)
        lines = subprocess.run([str(exe)], input=data, capture_output=True, check=True).stdout.splitlines()
    candidates, owners, targets, extras = [], [], [], Counter()
    for i, (row, line) in enumerate(zip(rows, lines, strict=True)):
        raw = row.text.encode("utf-8")
        target = len(row.left.encode("utf-8")), len((row.left + row.span).encode("utf-8"))
        for item in line.split():
            a, b, clock = map(int, item.split(b","))
            designated = (a, b) == target
            l, s, r = (x.decode("utf-8") for x in (raw[:a], raw[a:b], raw[b:]))
            candidates.append(Row(row.family, bool(clock), designated and row.positive, l, s, r))
            owners.append(i)
            targets.append(designated)
            if not designated:
                extras["other_clock" if clock else "other_cardinal"] += 1
    return candidates, owners, targets, dict(extras)
