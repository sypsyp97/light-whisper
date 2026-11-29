"""Compare, calibrate and export the embedded Chinese ITN classifier offline."""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import random
import re
from tempfile import NamedTemporaryFile

import numpy as np
from scipy.sparse import csr_matrix
from sklearn.linear_model import LogisticRegression

from corpus import RESERVED, Row, corpus
from features import DEST, HERE, SCALE, context, eligible, group, hashed, legacy_features, routed_features
from scanner import scan

WIDTHS = (2048, 4096, 6144, 8192)
RESIDUAL_SCALE = .375
TEMPLATE_BUDGET = 28000


def norm(text):
    return re.sub(r"\s+", "", text).lower()


def observations(row):
    return group(row.clock, row.span), context(row.left, True), context(row.right, False)


def supplement(path, source):
    rows = []
    for line in path.read_text(encoding="utf-8-sig").splitlines():
        obj = json.loads(line)
        left, span, right = (obj[k] for k in ("left", "span", "right"))
        label = obj["label"]
        clock = "点" in span and span.endswith("分")
        if label not in {"model", "clock", "keep"} or (
            label in {"model", "clock"} and clock != (label == "clock")
        ):
            raise ValueError(obj)
        family = f"dsh:{source}:{obj.get('batch', 'original')}:{label}"
        rows.append(Row(family, clock, label != "keep", left, span, right))
    return rows


def keys(row):
    return norm(row.text), (row.clock, norm(row.left), norm(row.right)), observations(row)


def disjoint(rows, previous):
    kept, texts, frames, windows = [], set(), set(), set()
    removed = Counter()
    annotations = {}
    for row in rows:
        text, frame, window = keys(row)
        annotation = (row.clock, row.positive, norm(row.left), norm(row.span), norm(row.right))
        if text in annotations and annotations[text] != annotation:
            raise ValueError(f"Conflicting normalized utterance in one split: {row.text}")
        annotations[text] = annotation
        if any(s in text for s in RESERVED):
            removed["reserved"] += 1
        elif text in texts or text in previous[0]:
            removed["text"] += 1
        elif frame in previous[1] or window in previous[2]:
            removed["cross_split_context"] += 1
        else:
            kept.append(row)
            texts.add(text)
            frames.add(frame)
            windows.add(window)
    return kept, (texts, frames, windows), dict(removed)


def stratified(rows):
    strata = defaultdict(list)
    for row in rows:
        strata[(row.family, row.positive, group(row.clock, row.span))].append(row)
    # Interleave shuffled strata at their empirical frequencies, independent of
    # JSONL batch order. Every prefix is nested and approximately proportional.
    order = []
    for key, bucket in sorted(strata.items()):
        random.Random(repr(key) + ":78299").shuffle(bucket)
        order.extend(((i + .5) / len(bucket), key, i, row) for i, row in enumerate(bucket))
    return [entry[-1] for entry in sorted(order, key=lambda entry: entry[:3])]


def splits(partial=False, *, rating_tables=False):
    def load_external(split):
        filename = HERE / f"extra_{split}_v2.jsonl"
        if partial and not filename.exists():
            return []
        return supplement(filename, split)

    # Preserve the validation population when changing fit size or architecture.
    empty = (set(), set(), set())
    val, vk, vd = disjoint(load_external("dev") + supplement(HERE / "extra_safety_dev.jsonl", "safety_dev")
                           + corpus("dev", 6400, rating_tables=rating_tables), empty)
    cal, ck, cd = disjoint(load_external("calibration") + supplement(HERE / "extra_safety_calibration.jsonl", "safety_cal")
                           + corpus("cal", 5600, rating_tables=rating_tables), vk)
    held = tuple(a | b for a, b in zip(vk, ck))
    ds = supplement(HERE / "extra_training.jsonl", "v1") + load_external("training")
    ds, dk, dd = disjoint(ds, held)
    templates, _, td = disjoint(corpus("train", 37000, rating_tables=rating_tables), tuple(a | b for a, b in zip(held, dk)))
    train = stratified(templates[:TEMPLATE_BUDGET] + ds)
    repeated = stratified(templates[:len(train)])
    tk = tuple(set(entries) for entries in zip(*(keys(r) for r in train)))
    leakage = {
        tag: [len(a & b) for a, b in zip(first, second)]
        for tag, first, second in (("train_cal", tk, ck), ("train_val", tk, vk), ("cal_val", ck, vk))
    }
    if any(n for counts in leakage.values() for n in counts):
        raise ValueError(f"Shared inputs across splits: {leakage}")
    return train, cal, val, repeated, dict(
        removed=dict(validation=vd, calibration=cd, train_dsh=dd, generated=td),
        leakage=leakage, unique_keys=dict(train=list(map(len, tk)), cal=list(map(len, ck)), val=list(map(len, vk))),
    )


def matrix(rows, width, arch):
    indices, indptr = [], [0]
    for r in rows:
        g, left, right = observations(r)
        if arch == "v1":
            active = {h % width for h in legacy_features(g, left, right)}
        else:
            semantic, lexical = routed_features(g, left, right)
            if arch == "routed":
                half = (width - 256) // 2
                head = int(r.clock) * half
                buckets = half - 128
                active = {head + i for i in semantic}
                active.update(head + 128 + h % buckets for h in lexical)
                active.update(2 * half + int(r.clock) * 128 + i for i in semantic)
            elif arch == "pooled":
                # Feature-matched ablation. Both tasks compete for the same
                # slots, without collision-free semantic fields or disjoint heads.
                kind = int(r.clock)
                active = {hashed(kind, 70, chr(i)) % width for i in semantic}
                active.update(hashed(kind, 71, "") ^ h for h in lexical)
                active = {i % width for i in active}
            else:
                raise ValueError(arch)
        indices.extend(sorted(active))
        indptr.append(len(indices))
    return csr_matrix((np.ones(len(indices)), indices, indptr), shape=(len(rows), width))


def labels(rows):
    return np.array([r.positive for r in rows])


def source(row):
    return "dsh" if row.family.startswith("dsh:") else "template"


def fit(x, rows, width, arch):
    scale = np.ones(width)
    if arch == "routed":
        # Stronger shrinkage on sparse lexical evidence. Fold it into exported
        # coefficients so the native predictor only sums int8 values.
        half = (width - 256) // 2
        for head in (0, half):
            scale[head+128:head+half] = RESIDUAL_SCALE
    sample_weights = [4 if source(r) == "dsh" else 1 for r in rows]
    coeff = np.zeros(width)
    ranges = [(0, width-256), (width-256, width)] if arch == "routed" else [(0, width)]
    for a,b in ranges:
        model = LogisticRegression(fit_intercept=False, solver="liblinear", C=1, random_state=6279)
        model.fit(x[:,a:b].multiply(scale[a:b]), labels(rows), sample_weight=sample_weights)
        coeff[a:b] = model.coef_[0] * scale[a:b]
    return np.clip(np.rint(coeff * SCALE), -127, 127).astype(np.int8)


def score_rows(rows, x, weights, arch):
    if arch != "routed":
        return np.asarray(x @ weights, dtype=int)
    main = np.asarray(x[:,:-256] @ weights[:-256], dtype=int)
    structural = np.asarray(x[:,-256:] @ weights[-256:], dtype=int)
    admitted = np.array([eligible(*observations(r), r.span) for r in rows], dtype=bool)
    return np.where(admitted & (main > 0) & (structural > 0), main + structural, 0)


def route_ids(rows, arch):
    if arch == "v1":
        return np.array([group(r.clock, r.span) for r in rows])
    return np.array([int(r.clock) for r in rows])


def evaluate(rows, scores, cutoffs, arch):
    prediction = scores >= np.array(cutoffs)[route_ids(rows, arch)]
    positive = labels(rows)
    def metrics(mask):
        return [int(np.sum(mask & positive & prediction)), int(np.sum(mask & positive & ~prediction)),
                int(np.sum(mask & ~positive & prediction)), int(np.sum(mask & ~positive & ~prediction))]
    return {k: metrics(np.array(mask)) for k, mask in {
        "model": [not r.clock for r in rows], "clock": [r.clock for r in rows],
        "dsh": [source(r) == "dsh" for r in rows], "all": [True] * len(rows),
    }.items()}


def whole_metrics(rows, candidates, owners, designated, decisions):
    wrong, hit = set(), set()
    for r,i,target,decision in zip(candidates, owners, designated, decisions, strict=True):
        if decision:
            (hit if target and r.positive else wrong).add(i)
    def counts(ids):
        missed = {i for i in ids if rows[i].positive and i not in hit}
        return dict(n=len(ids), exact=len(ids - missed - wrong), wrong=len(ids & wrong),
                    positive_exact=len((ids & hit) - wrong))
    natural = {i for i,r in enumerate(rows) if source(r) == "dsh"}
    return dict(all=counts(set(range(len(rows)))), natural=counts(natural),
                original_dsh=counts({i for i in natural if rows[i].family.startswith("dsh:dev:")}),
                safety_dsh=counts({i for i in natural if rows[i].family.startswith("dsh:safety_dev:")}))


def calibrated(train, cal, val, xs, width, arch, full):
    weights = fit(xs[0][:len(train)], train, width, arch)
    cal_scores = score_rows(cal, xs[1], weights, arch)
    group_ids = route_ids(cal, arch)
    cutoffs = []
    admitted = (np.array([eligible(*observations(r), r.span) for r in cal], dtype=bool)
                if arch == "routed" else np.ones(len(cal), dtype=bool))
    for g in range(3 if arch == "v1" else 2):
        local = group_ids == g
        negatives = cal_scores[local & admitted & ~labels(cal)]
        if len(negatives) < 12 or np.sum(local & admitted & labels(cal)) < 12:
            raise ValueError("Insufficient positive or negative calibration support")
        cutoffs.append(max(1, int(negatives.max()) + 1))
    val_scores = score_rows(val, xs[2], weights, arch)
    metrics = evaluate(val, val_scores, cutoffs, arch)
    candidates, owners, designated, _ = full
    scores = score_rows(candidates, xs[3], weights, arch)
    decisions = scores >= np.array(cutoffs)[route_ids(candidates, arch)]
    metrics["whole"] = whole_metrics(val, candidates, owners, designated, decisions)
    return weights, cutoffs, metrics


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--export", action="store_true")
    p.add_argument("--report", type=Path)
    p.add_argument("--reference", type=Path)
    p.add_argument("--partial", action="store_true", help="development dry run while external rows are being prepared")
    args = p.parse_args()
    if args.export and args.partial:
        p.error("--export requires all fixed external splits")
    train, cal, val, repeated, metadata = splits(args.partial)
    cal_sentences = cal
    cal, _, _, cal_extra = scan(cal_sentences)
    full = scan(val)
    metadata["additional_cal_candidates"] = cal_extra
    metadata["additional_val_candidates"] = full[3]
    grid, finalists = [], []
    for arch in ("v1", "routed"):
        for width in WIDTHS:
            xs = [matrix(rows, width, arch) for rows in (train, cal, val, full[0])]
            for n in (2048, 8192, 16384, len(train)):
                weights, cutoffs, metrics = calibrated(train[:n], cal, val, xs, width, arch, full)
                result = dict(arch=arch, width=width, rows=n, cutoffs=cutoffs, validation=metrics)
                grid.append(result)
                print(arch, width, n, metrics["all"], flush=True)
                if n == len(train):
                    finalists.append((result, weights))
    def counts(item):
        return item[0]["validation"]["all"]
    # A do-nothing fit cannot earn the preservation tie-break.
    finalists = [item for item in finalists if all(
        item[0]["validation"][k][0] > item[0]["validation"][k][1] for k in ("model", "clock")
    )]
    if not finalists:
        raise RuntimeError("No model recovered a majority in both target groups")
    def wrong(item):
        whole = item[0]["validation"]["whole"]
        return (whole["natural"]["wrong"], whole["all"]["wrong"])
    minimum = min(map(wrong, finalists))
    safe = [item for item in finalists if wrong(item) == minimum]
    def true_positives(item):
        return item[0]["validation"]["whole"]["all"]["positive_exact"]
    best_tp = max(map(true_positives, safe))
    margin = sum(r.positive for r in val) * .01
    choice, weights = min((item for item in safe if true_positives(item) >= best_tp - margin),
                          key=lambda item: (item[0]["width"], -true_positives(item)))
    width, arch, cutoffs = choice["width"], choice["arch"], choice["cutoffs"]
    cal_routes = route_ids(cal, arch)
    cal_admit = np.array([eligible(*observations(r), r.span) for r in cal], dtype=bool)
    matched = {}
    for label, inputs, form in (("volume_only", repeated, arch), ("pooled_features", train, "pooled")):
        xs = [matrix(rows, width, form) for rows in (inputs, cal, val, full[0])]
        _, _, matched[label] = calibrated(inputs, cal, val, xs, width, form, full)
    header = b"".join(int(c).to_bytes(2, "little", signed=True) for c in cutoffs)
    artifact = header + weights.tobytes()
    info = dict(choice=choice, bytes=len(artifact), nonzero=int(np.count_nonzero(weights)),
                sha256=hashlib.sha256(artifact).hexdigest(), split_metadata=metadata,
                sources={split: dict(Counter(source(r) for r in rows))
                         for split, rows in (("train", train), ("cal", cal_sentences), ("val", val))},
                subset_sources={n:dict(Counter(source(r) for r in train[:n]))
                                for n in (2048, 8192, 16384, len(train))},
                validation_families=dict(Counter(r.family for r in val)),
                calibration_negative_counts=[int(np.sum((cal_routes == i) & ~labels(cal)))
                                             for i in range(len(cutoffs))],
                calibration_admitted=[[int(np.sum((cal_routes == i) & cal_admit & cond))
                                       for cond in (labels(cal), ~labels(cal))] for i in range(len(cutoffs))],
                grid=grid, ablations=matched)
    print(json.dumps({k: v for k, v in info.items() if k != "grid"}, ensure_ascii=False))
    if args.export:
        if arch != "routed":
            raise SystemExit("Baseline won selection; retain it and review the native feature mapping before export")
        with NamedTemporaryFile(dir=DEST, delete=False) as tmp:
            tmp.write(artifact)
            name = Path(tmp.name)
        try:
            name.replace(DEST / "weights.i8")
        finally:
            name.unlink(missing_ok=True)
    if args.report:
        args.report.write_text(json.dumps(info, indent=2), encoding="utf-8")
    if args.reference:
        scores = score_rows(val, matrix(val, width, arch), weights, arch)
        with args.reference.open("w", encoding="utf-8") as f:
            for r, score, rid in zip(val, scores, route_ids(val, arch)):
                f.write(json.dumps(dict(left=r.left, span=r.span, right=r.right, clock=r.clock,
                                        route=int(rid), score=int(score), rewrite=bool(score >= cutoffs[rid])),
                                   ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
