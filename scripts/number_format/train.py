"""Train and export the embedded Chinese ITN span classifier. Run from any directory."""
import argparse
from collections import Counter
from functools import lru_cache
import hashlib
import json
from pathlib import Path
import re
import time

import numpy as np
from scipy.sparse import csr_matrix
from sklearn.linear_model import LogisticRegression

from corpus import RESERVED, Row, corpus

HERE = Path(__file__).resolve().parent
DEST = HERE.parents[1] / "src-tauri/src/services/number_format"
CUES = [s.split() for s in (DEST / "cues.txt").read_text(encoding="utf-8").splitlines() if s]
WINDOW = 14
BREAKS = "，,。！？!?；;\r\n、：:《》“”\u201c\u201d"
SCALE = 16


def context(text, left):
    zone = text[-WINDOW:] if left else text[:WINDOW]
    for i, c in enumerate(reversed(zone) if left else zone):
        if c in BREAKS:
            if i == 0:
                return ""
            zone = zone[-i:] if left else zone[:i]
            break
    return zone.lower().strip(" \t") if zone.isascii() else "".join(
        c.lower() if c.isascii() else c for c in zone
    ).strip(" \t")


def ascii_word(c):
    return c.isascii() and c.isalnum()


def matches(word, text, left):
    if left:
        return text.endswith(word) and (
            not ascii_word(word[0]) or len(text) == len(word) or not ascii_word(text[-len(word)-1])
        )
    return text.startswith(word) and (
        not ascii_word(word[-1]) or len(text) == len(word) or not ascii_word(text[len(word)])
    )


def hashed(kind, slot, value):
    h = (2166136261 ^ (kind * 128 + slot)) * 16777619 & 0xffffffff
    for c in value:
        h = (h ^ ord(c)) * 16777619 & 0xffffffff
    return h ^ (h >> 16)


def group(clock, span):
    if not clock:
        return 0
    minute = span.split("点", 1)[1][:-1]
    # Bare single digits can denote tenths of a score or measured quantity.
    return 2 if len(minute) > 1 or minute == "十" else 1


@lru_cache(maxsize=32768)
def features(group_id, left, right):
    clock = group_id != 0
    result = []
    def add(slot, value=""):
        result.append(hashed(clock, slot, value))

    add(0)
    for side, zone in enumerate((left[::-1], right)):
        for size in range(1, min(4, len(zone)) + 1):
            add(1 + side, zone[:size])
        # Unpositioned nearby bigrams learn lexical evidence such as 扣分.
        for i in range(min(len(zone) - 1, 7)):
            add(3 + side, zone[i:i+2])
        if not zone:
            add(5 + side)
        elif ascii_word(zone[0]):
            add(7 + side)
    if clock:
        score = any(word in left for word in CUES[4])
        unit = any(right.startswith(word) for word in CUES[5])
        timing = any(word in left or word in right for word in CUES[6])
        mask = int(score) | int(unit) << 1 | int(timing) << 2
    else:
        brand = any(matches(w, left, True) for words in CUES[:2] for w in words)
        edition = any(matches(w, right, False) for words in CUES[2:4] for w in words)
        quantity = any(right.startswith(word) for word in CUES[7])
        mask = int(brand) | int(edition) << 1 | int(quantity) << 2
    # Each strong evidence category and its combination get learned coefficients.
    for i in range(3):
        if mask & (1 << i):
            add(9 + i)
    add(12 + mask)
    if clock:
        add(20 + group_id)
    return result


def matrix(rows, width):
    indices, indptr = [], [0]
    for row in rows:
        ids = features(group(row.clock, row.span), context(row.left, True), context(row.right, False))
        indices.extend(sorted({h % width for h in ids}))
        indptr.append(len(indices))
    return csr_matrix((np.ones(len(indices)), indices, indptr), shape=(len(rows), width))


def norm(text):
    return re.sub(r"\s+", "", text).lower()


def frame(row):
    return (row.clock, norm(row.left), norm(row.right))


def supplement():
    path = HERE / "extra_training.jsonl"
    rows = []
    for line in path.read_text(encoding="utf-8-sig").splitlines():
        obj = json.loads(line)
        left, span, right = (obj[k] for k in ("left", "span", "right"))
        label = obj["label"]
        if label not in {"model", "clock", "keep"}:
            raise ValueError(label)
        clock = "点" in span and span.endswith("分")
        if clock and label == "model" or not clock and label == "clock":
            raise ValueError(obj)
        if any(s in norm(left + span + right) for s in RESERVED):
            raise ValueError("Reserved example in training supplement")
        rows.append(Row("supplement", clock, label != "keep", left, span, right))
    return rows


def fit(rows, dev, width):
    start = time.perf_counter()
    model = LogisticRegression(fit_intercept=False, solver="liblinear", C=1, random_state=6279)
    model.fit(matrix(rows, width), [r.positive for r in rows])
    weights = np.clip(np.rint(model.coef_[0] * SCALE), -127, 127).astype(np.int8)
    scores = np.asarray(matrix(dev, width) @ weights, dtype=int)
    groups = np.array([group(r.clock, r.span) for r in dev])
    labels = np.array([r.positive for r in dev])
    # Set the three cutoffs on their own negative examples. A high-scoring
    # decimal ambiguity should not suppress clearly voiced MM in another group.
    cutoffs = [max(1, int(scores[(groups == g) & ~labels].max()) + 1) for g in range(3)]
    pred = scores >= np.array(cutoffs)[groups]
    parts = []
    for kind in (False, True):
        pos = np.array([r.clock == kind and r.positive for r in dev])
        neg = np.array([r.clock == kind and not r.positive for r in dev])
        parts.append(dict(tp=int(np.sum(pos & pred)), fn=int(np.sum(pos & ~pred)),
                          fp=int(np.sum(neg & pred)), tn=int(np.sum(neg & ~pred))))
    return weights, cutoffs, parts, round(time.perf_counter() - start, 3)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--export", action="store_true", help="replace packaged weights")
    parser.add_argument("--report", type=Path, help="write experiment metrics JSON")
    parser.add_argument("--reference", type=Path, help="write dev span/output pairs for Rust parity")
    args = parser.parse_args()
    generated = corpus("train", 18000)
    seen = {norm(r.text) for r in generated}
    train_frames = {frame(r) for r in generated}
    raw_dev = corpus("dev", 5500)
    dev = [r for r in raw_dev if norm(r.text) not in seen and frame(r) not in train_frames]
    dev_seen = {norm(r.text) for r in dev}
    dev_frames = {frame(r) for r in dev}
    extra = []
    for row in supplement():
        key = norm(row.text)
        if key not in seen and key not in dev_seen and frame(row) not in dev_frames:
            seen.add(key)
            train_frames.add(frame(row))
            extra.append(row)
    trained = {}
    results = []
    for n in (512, 2048, 8192, len(generated)):
        for width in (1024, 2048, 3072, 4096, 6144, 8192):
            fraction = max(1, round(len(extra) * n / len(generated)))
            rows = generated[:n] + extra[:fraction]
            weights, cutoffs, parts, seconds = fit(rows, dev, width)
            tp = sum(p["tp"] for p in parts)
            recall = tp / sum(p["tp"] + p["fn"] for p in parts)
            rec = dict(rows=len(rows), width=width, cutoffs=cutoffs, model=parts[0],
                       clock=parts[1], recall=round(recall, 6), fit_seconds=seconds)
            results.append(rec)
            print(json.dumps(rec), flush=True)
            if n == len(generated):
                trained[width] = weights, cutoffs, recall
    best = max(model[2] for model in trained.values())
    width, (weights, cutoffs, _) = next((w, v) for w, v in trained.items() if v[2] >= best - .01)
    header = b"".join(int(c).to_bytes(2, "little", signed=True) for c in cutoffs)
    artifact = header + weights.tobytes()
    info = dict(selected=width, cutoffs=cutoffs, bytes=len(artifact),
                sha256=hashlib.sha256(artifact).hexdigest(), train=len(generated)+len(extra),
                train_unique_normalized=len(seen), supplement=len(extra), raw_dev=len(raw_dev),
                dev=len(dev), cross_split_full_text_overlap=len(seen & dev_seen),
                train_unique_frames=len(train_frames), dev_unique_frames=len(dev_frames),
                cross_split_frame_overlap=len(train_frames & dev_frames),
                dev_labels=dict(Counter(r.family for r in dev)), grid=results)
    print(json.dumps({k:v for k,v in info.items() if k != "grid"}, ensure_ascii=False))
    if args.export:
        (DEST / "weights.i8").write_bytes(artifact)
    if args.report:
        args.report.write_text(json.dumps(info, indent=2), encoding="utf-8")
    if args.reference:
        # Use single-candidate utterances only. Python scores use the exported
        # quantized decision; candidate shape/range belongs to the Rust scanner.
        scores = matrix(dev, width) @ weights
        with args.reference.open("w", encoding="utf-8") as f:
            for r, score in zip(dev, scores):
                f.write(json.dumps(dict(left=r.left, span=r.span, right=r.right, clock=r.clock,
                                        score=int(score), rewrite=bool(score >= cutoffs[group(r.clock, r.span)])),
                                   ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
