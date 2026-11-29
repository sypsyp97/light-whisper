"""Run the frozen transcript benchmark against the repository's Rust formatter.

Run from any directory with Python 3.9+ and rustc on PATH. The JSON output omits
transcript text. Use --require-exact to treat every holdout miss as a failure.
"""
import argparse
import difflib
import hashlib
import json
import os
import re
from pathlib import Path
import statistics
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "scripts/fixtures/number_format_holdout.json"

DRIVER = r'''
#[path = MODULE]
mod number_format;
use std::io::{self, BufRead};
use std::time::Instant;

fn main() {
    for line in io::stdin().lock().lines() {
        let bytes = line.unwrap();
        let decoded: Vec<u8> = (0..bytes.len()).step_by(2)
            .map(|i| u8::from_str_radix(&bytes[i..i + 2], 16).unwrap()).collect();
        let text = String::from_utf8(decoded).unwrap();
        let start = Instant::now();
        let result = number_format::format_numbers(&text);
        let elapsed = start.elapsed().as_nanos();
        print!("{} ", elapsed);
        for byte in result.bytes() { print!("{:02x}", byte); }
        println!();
    }
}
'''


def allowed_partial_output(source, expected, observed):
    # The frozen records contain separated spans. Accept any subset of their
    # reference edits when distinguishing abstention from an unexpected edit.
    pattern = []
    for tag, a, b, c, d in difflib.SequenceMatcher(None, source, expected,
                                                   autojunk=False).get_opcodes():
        before = re.escape(source[a:b])
        if tag == "equal":
            pattern.append(before)
        else:
            pattern.append("(?:" + before + "|" + re.escape(expected[c:d]) + ")")
    return re.fullmatch("".join(pattern), observed) is not None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture", type=Path, default=FIXTURE)
    parser.add_argument("--source", type=Path,
                        default=ROOT / "src-tauri/src/services/number_format.rs")
    parser.add_argument("--require-exact", action="store_true")
    args = parser.parse_args()
    records = json.loads(args.fixture.read_bytes())
    public = [("苹果十三 Pro Max", "苹果13 Pro Max"),
              ("九点二十五分", "9:25"), ("十二生肖", "十二生肖")]
    long_input = ("今天的记录会保留全部原文，稍后再核对十二生肖。" * 200
                  + "九点二十五分。")
    texts = ([r["input"] for r in records] + [s for s, _ in public]
             + [long_input] * 11)
    with tempfile.TemporaryDirectory() as temp:
        driver = Path(temp) / "driver.rs"
        driver.write_text(DRIVER.replace("MODULE", 'r#"' + args.source.resolve().as_posix()
                                         + '"#'), encoding="utf-8")
        binary = Path(temp) / ("bench.exe" if os.name == "nt" else "bench")
        subprocess.run(["rustc", "--edition=2021", "-O", str(driver), "-o", str(binary)],
                       check=True)
        rows = subprocess.run([str(binary)], check=True, capture_output=True,
                              input="".join(s.encode().hex() + "\n" for s in texts),
                              text=True).stdout.splitlines()
    if len(rows) != len(texts):
        raise RuntimeError("driver output count differs from request count")
    times, values = [], []
    for row in rows:
        nanos, encoded = row.split(" ", 1)
        times.append(int(nanos))
        values.append(bytes.fromhex(encoded).decode())
    groups = {}
    for record, value in zip(records, values):
        group = groups.setdefault(record["group"], {"exact": 0, "total": 0})
        group["total"] += 1
        group["exact"] += value == record["expected"]
    unexpected = sum(not allowed_partial_output(r["input"], r["expected"], v)
                     for r, v in zip(records, values))
    n = len(records)
    public_ok = [value == expected for (_, expected), value in zip(public, values[n:])]
    keep = groups["keep"]
    report = {"fixture_sha256": hashlib.sha256(args.fixture.read_bytes()).hexdigest(),
              "source_sha256": hashlib.sha256(args.source.read_bytes()).hexdigest(),
              "groups": groups, "sentences_with_unexpected_edits": unexpected,
              "keep_false_rewrites": keep["total"] - keep["exact"],
              "public_pass": public_ok, "holdout_median_us": statistics.median(times[:n])/1000,
              "long_chars": len(long_input), "long_warm_median_us": statistics.median(times[-10:])/1000,
              "long_exact": all(v == long_input[:-len("九点二十五分。")] + "9:25。"
                                for v in values[n + len(public):])}
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return int(not all(public_ok) or unexpected > 0 or (args.require_exact and
               (not report["long_exact"] or any(g["exact"] != g["total"] for g in groups.values()))))


if __name__ == "__main__":
    raise SystemExit(main())
