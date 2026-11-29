"""Measure PyTorch/Rust action parity and CPU gate latency on the development split."""

import json
import os
import platform
from pathlib import Path
import statistics
import subprocess
import tempfile

import torch

from train import ASSET, HERE, clip_context, load_bundle, partitions, predict, rows_tensor, selective, sha


def main():
    torch.set_num_threads(2)
    bundle = ASSET.read_bytes()
    model, margins = load_bundle(bundle)
    _, _, dev = partitions(HERE / "asr_training.jsonl", True)
    x, _ = rows_tensor(dev, "cpu")
    expected = selective(predict(model, x), *margins).tolist()
    lines = []
    for left, raw, right, form, _ in dev:
        left, right = clip_context(left, right)
        lines.append(f"{form}\t{left}\t{raw}\t{right}\n")
    with tempfile.TemporaryDirectory() as tmp:
        exe = Path(tmp) / ("evaluate.exe" if os.name == "nt" else "evaluate")
        subprocess.run(["rustc", "--edition=2021", "-O", str(HERE / "evaluate.rs"), "-o", str(exe)],
                       check=True)
        execution = subprocess.run([str(exe)], input="".join(lines), check=True,
                                   capture_output=True, encoding="utf-8")
    native = [tuple(map(int, line.split())) for line in execution.stdout.splitlines()]
    elapsed = sorted(t for _, t in native[1:])
    disagreements = sum(p != q for p, (q, _) in zip(expected, native, strict=True))
    receipt = {"bundle_sha256": sha(bundle), "cases": len(native),
               "native_pytorch_cpu_action_disagreements": disagreements,
               "rustc": subprocess.check_output(["rustc", "--version"], text=True).strip(),
               "cpu": platform.processor() or platform.machine(), "platform": platform.platform(),
               "first_candidate_us": native[0][1] / 1000,
               "warm_median_candidate_us": statistics.median(elapsed) / 1000,
               "warm_p95_candidate_us": elapsed[int(.95 * len(elapsed))] / 1000}
    print(json.dumps(receipt, indent=2))
    if disagreements:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
