"""Compile the production scanner in isolation and score the frozen cohorts.

--legacy-ref accepts a git revision containing the previous standalone Rust scanner.
The default builds the working tree scanner with the same pinned dependency.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

from evaluate_dictation_numbers import FIXTURE, score
from dictation_number_cases import generated_records

ROOT = Path(__file__).resolve().parents[1]
SERVICE = Path("src-tauri/src/services")
DRIVER = r"""
mod number_format;
use std::io::{self, BufRead};
fn main() {
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let bytes: Vec<u8> = (0..line.len()).step_by(2).map(|i|
            u8::from_str_radix(&line[i..i+2], 16).unwrap()).collect();
        let input = String::from_utf8(bytes).unwrap();
        let output = number_format::format_numbers(&input);
        for b in output.bytes() { print!("{b:02x}"); }
        println!();
    }
}
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--legacy-ref")
    parser.add_argument("--report-only", action="store_true",
                        help="report cohort disagreements with success status")
    parser.add_argument("--min-hits", type=int, help="minimum number of correctly rendered spans")
    parser.add_argument("--max-false-edits", type=int, help="maximum wrong span edits plus outside edit groups")
    parser.add_argument("--unit", action="store_true", help="run the Rust public contract tests")
    parser.add_argument("--dependency-path", type=Path, help="local checkout of text-processing-rs 0.3.4")
    parser.add_argument("--source", type=Path, default=ROOT / SERVICE / "number_format.rs")
    cohort = parser.add_mutually_exclusive_group()
    cohort.add_argument("--fixture", type=Path, default=FIXTURE)
    cohort.add_argument("--synthetic", action="store_true")
    args = parser.parse_args()
    budgeted = args.min_hits is not None or args.max_false_edits is not None
    if budgeted and (args.report_only or args.unit):
        parser.error("edit budgets apply to scored cohorts")
    if budgeted and (args.min_hits is None or args.max_false_edits is None
                     or min(args.min_hits, args.max_false_edits) < 0):
        parser.error("provide nonnegative --min-hits and --max-false-edits together")
    records = list(generated_records()) if args.synthetic else json.loads(args.fixture.read_bytes())
    with tempfile.TemporaryDirectory() as directory:
        tmp = Path(directory)
        source = args.source.resolve()
        if args.legacy_ref:
            files = subprocess.check_output(["git", "ls-tree", "-r", "--name-only",
                args.legacy_ref, str(SERVICE / "number_format").replace("\\", "/")], cwd=ROOT)
            for rel in files.decode().splitlines() + [(SERVICE / "number_format.rs").as_posix()]:
                target = tmp / Path(rel).relative_to(SERVICE)
                target.parent.mkdir(exist_ok=True)
                target.write_bytes(subprocess.check_output(["git", "show",
                    f"{args.legacy_ref}:{rel}"], cwd=ROOT))
            source = tmp / "number_format.rs"
        main_rs = tmp / "main.rs"
        main_rs.write_text(DRIVER.replace("mod number_format;",
            f'#[path=r#"{source.as_posix()}"#] mod number_format;'), encoding="utf-8")
        if args.unit:
            test_source = (ROOT / SERVICE / "number_format_tests.rs").as_posix()
            with main_rs.open("a", encoding="utf-8") as driver:
                driver.write(f'\n#[cfg(test)] #[path=r#"{test_source}"#] mod contract;\n')
        if args.legacy_ref:
            binary = tmp / ("scanner.exe" if os.name == "nt" else "scanner")
            subprocess.run(["rustc", *(["--test"] if args.unit else []), "--edition=2021", "-O", str(main_rs),
                            "-o", str(binary)], check=True)
        else:
            path_spec = (",path=" + json.dumps(args.dependency_path.resolve().as_posix())
                         if args.dependency_path else "")
            (tmp / "Cargo.toml").write_text(
                '[package]\nname="itn-probe"\nversion="0.0.0"\nedition="2021"\n'
                '[[bin]]\nname="itn-probe"\npath="main.rs"\n[dependencies]\n'
                'text-processing-rs={version="=0.3.4",default-features=false' + path_spec + '}\n')
            if args.unit:
                return subprocess.run(["cargo", "test", "--offline", "--manifest-path",
                                       str(tmp / "Cargo.toml"), "--target-dir", str(tmp / "target")]).returncode
            subprocess.run(["cargo", "build", "--offline", "--manifest-path",
                            str(tmp / "Cargo.toml"), "--target-dir", str(tmp / "target")], check=True)
            binary = tmp / "target/debug" / ("itn-probe.exe" if os.name == "nt" else "itn-probe")
        if args.unit:
            return subprocess.run([str(binary)]).returncode
        inputs = ["".join(s if isinstance(s, str) else s[1] for s in r["segments"])
                  for r in records]
        def predict(texts):
            response = subprocess.run([str(binary)], input="".join(
                s.encode().hex() + "\n" for s in texts), text=True, check=True,
                capture_output=True)
            lines = response.stdout.splitlines()
            if len(lines) != len(texts):
                raise ValueError("formatter returned a different number of outputs")
            return [bytes.fromhex(line).decode() for line in lines]
        outputs = predict(inputs)
        report = score(records, outputs)
        report["idempotence_failures"] = sum(a != b for a, b in zip(outputs, predict(outputs)))
        print(json.dumps(report, indent=2))
        if budgeted:
            false_edits = report["wrong_candidate_edits"] + report["outside_edit_groups"]
            return int(report["edit_hits"] < args.min_hits or false_edits > args.max_false_edits
                       or report["idempotence_failures"] > 0)
        return int(not args.report_only and (report["exact"] != len(records) or
                                             report["idempotence_failures"] > 0))


if __name__ == "__main__":
    raise SystemExit(main())
