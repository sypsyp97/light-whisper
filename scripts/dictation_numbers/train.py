"""Train, calibrate, evaluate and export the local Mandarin dictation action gate."""

import argparse
from collections import Counter
import copy
import hashlib
import itertools
import json
import os
from pathlib import Path
import struct
import sys

os.environ.setdefault("CUBLAS_WORKSPACE_CONFIG", ":4096:8")
import torch
from torch import nn

from corpus import DECIMAL, DIGITS, HERE, HOUR, INTEGER, KEEP, NUMBER, POINT_FEN, TIME, samples
from precision_corpus import contrast_rows


WINDOW, BUCKETS, RESERVED, EMB, HID = 10, 7168, 96, 36, 24
SEED = 39627
ASSET = HERE.parents[1] / "src-tauri/src/services/number_format/context.bin"
REFERENCE_SHA = "c80337f36caba6e3231033ff9c6c771c9b31244b9ea8402e358c90d45f126f26"
ALIASES = str.maketrans({c: norm for norm, chars in [
    ("零", "〇"), ("一", "幺壹"), ("二", "两兩贰貳"), ("三", "叁參"),
    ("四", "肆"), ("五", "伍"), ("六", "陆陸"), ("七", "柒"), ("八", "捌"), ("九", "玖"),
    ("十", "拾"), ("百", "佰"), ("千", "仟"), ("万", "萬"), ("亿", "億"), ("点", "點"),
] for c in chars})
NUMERIC = set("零一二三四五六七八九十百千万亿0123456789０１２３４５６７８９") | {chr(c) for c in ALIASES if chr(c) != "點"}
BOUNDARY = NUMERIC | set("。！？!?，,；;：:\n\r")


def clip_context(left, right):
    """Mirror number_format.rs::gate_context for the offline candidate evaluator."""
    left = left[-WINDOW - 1:]
    for i in range(len(left) - 1, -1, -1):
        if left[i] in BOUNDARY:
            suffix = left[i + 1:]
            left = suffix.removeprefix("分") if left[i] in NUMERIC else suffix
            break
    right = right[:WINDOW]
    for i, char in enumerate(right):
        if char in BOUNDARY:
            right = right[:i]
            break
    return left[-WINDOW:], right


def bucket(a, b=0):
    # Namespaces are distinct before mixing; ASCII is case-insensitive in both runtimes.
    x = ((a * 0x9E3779B1) ^ (b * 0x85EBCA77)) & 0xFFFFFFFF
    return RESERVED + ((x ^ (x >> 16)) % BUCKETS)


def scalar(c):
    return ord(c.lower() if "A" <= c <= "Z" else c)


def shape(raw, form):
    n = raw.split("点", 1)[0]
    if form == POINT_FEN:
        minute = raw.partition("点")[2].removesuffix("分")
        clock_hour = ((len(n) == 1 and n in DIGITS) or n == "十" or
                      (len(n) == 2 and n[0] == "十" and n[1] in DIGITS) or
                      n in ("二十", "二十一", "二十二", "二十三"))
        base = 49 if clock_hour else 54
        if len(minute) == 1 and minute in DIGITS:
            return base
        return base + (1 if minute.startswith("零") else 2)
    if form == DECIMAL:
        return 52
    if len(n) == 1 and n in DIGITS + "十百千万亿":
        return (DIGITS + "十百千万亿").index(n)
    if len(n) == 2 and n[0] == "十" and n[1] in DIGITS:
        return 16 + DIGITS.index(n[1])
    if len(n) <= 3 and "十" in n:
        return 26
    # Long candidates are not truncated: classify the largest magnitude across
    # the full run. Arithmetic and validation belong to the Rust scanner.
    return next((i for i, ch in enumerate("亿万千百", 27) if ch in n), 31)


def encode(row):
    left, raw, right, form, _ = row
    left, right = clip_context(left, right)
    raw = raw.translate(ALIASES)
    def side(chars):
        result = [(0, 0, 0, 0)] * (WINDOW - len(chars))
        prev = 0
        for c in chars:
            curr = scalar(c)
            result.append((bucket(curr) if curr else 0, bucket(curr, prev) if curr and prev else 0, 0, 0))
            prev = curr
        return result
    left_edge = bucket(scalar(raw[0]), scalar(left[-1])) if raw and left else 0
    right_edge = bucket(scalar(right[0]), scalar(raw[-1])) if raw and right else 0
    return (side(left[-WINDOW:]) + [(1 + form, 8 + shape(raw, form), left_edge, right_edge)] +
            side(right[:WINDOW][::-1])[::-1])


class Gate(nn.Module):
    def __init__(self):
        super().__init__()
        self.embedding = nn.Embedding(RESERVED + BUCKETS, EMB, padding_idx=0)
        nn.init.normal_(self.embedding.weight, std=.15)
        with torch.no_grad():
            self.embedding.weight[0].zero_()
        self.context = nn.GRU(EMB, HID, batch_first=True, bidirectional=True)
        self.output = nn.Linear(2 * HID, 3)

    def forward(self, x):
        embedded = self.embedding(x).sum(dim=2)
        hidden, _ = self.context(embedded)
        return self.output(hidden[:, WINDOW])


def rows_tensor(rows, device):
    return (torch.tensor([encode(row) for row in rows], device=device, dtype=torch.long),
            torch.tensor([row[-1] for row in rows], device=device))


def quantize(model):
    """Export magic, eleven f32 scales and contiguous i8 arrays in parameter order."""
    scales, values = [], []
    for param in model.parameters():
        data = param.detach().cpu()
        scale = max(data.abs().max().item() / 127., 1e-12)
        q = (data / scale).round().clamp(-127, 127).to(torch.int8)
        scales.append(scale)
        values.append(q.numpy().tobytes())
        with torch.no_grad():
            param.copy_((q.float() * scale).to(param.device))
    return struct.pack("<4s" + "f" * len(scales), b"LWG2", *scales) + b"".join(values)


def load_bundle(bundle):
    """Reconstruct the training/reference model from the declared quantized format."""
    if bundle[:4] not in (b"LWG1", b"LWG2"):
        raise ValueError("unknown dictation gate bundle format")
    model = Gate().eval()
    params = list(model.parameters())
    scales = struct.unpack_from(f"<{len(params)}f", bundle, 4)
    at = 4 + 4 * len(params)
    with torch.no_grad():
        for p, scale in zip(params, scales, strict=True):
            quantized = torch.frombuffer(bytearray(bundle[at:at + p.numel()]), dtype=torch.int8)
            p.copy_(quantized.reshape(p.shape).float() * scale)
            at += p.numel()
    margins = struct.unpack("<f" if bundle[:4] == b"LWG1" else "<ff", bundle[at:])
    return model, margins


def selective(logits, keep_margin, rival_margin):
    keep, number, time = logits.unbind(-1)
    best = torch.maximum(number, time)
    action = torch.where(number >= time, NUMBER, TIME)
    return torch.where((best > keep + keep_margin) & ((number - time).abs() > rival_margin),
                       action, KEEP)


def calibrate(logits, y):
    # A wrong edit costs 20; declining a requested edit costs 1. Search the
    # small declared margin grid. Close NUMBER/TIME votes can abstain even
    # when both beat KEEP. Ties favor fewer wrong edits and the smaller margins.
    values = torch.arange(0., 8.25, .25, device=logits.device)
    keep, number, time = logits.unbind(1)
    delta = torch.maximum(number, time) - keep
    diff = (number - time).abs()
    wrong = torch.where(number >= time, NUMBER, TIME) != y
    allowed = diff[:, None] > values[None, 1:]
    best = None
    for margin in values:
        edited = (delta > margin)[:, None] & allowed
        errors = (edited & wrong[:, None]).sum(0)
        misses = (~edited & (y != KEEP)[:, None]).sum(0)
        costs = (20 * errors + misses).tolist()
        candidate = min((c, w, float(margin.item()), (i + 1) / 4)
                        for i, (c, w) in enumerate(zip(costs, errors.tolist(), strict=True)))
        if best is None or candidate < best:
            best = candidate
    return best


def metrics(y, pred):
    counts = torch.bincount(y * 3 + pred, minlength=9).reshape(3, 3)
    correct = int(counts[1, 1] + counts[2, 2])
    edits = int(counts[:, 1:].sum())
    wrong, misses = edits - correct, int(counts[1:, 0].sum())
    return {"confusion": counts.tolist(), "weighted_cost": 20 * wrong + misses,
            "correct_edits": correct, "wrong_edits": wrong, "missed_edits": misses,
            "emitted_edits": edits, "edit_precision": correct / edits if edits else None,
            "edit_coverage": edits / len(y),
            "accuracy": (pred == y).float().mean().item(),
            "correct_numeric_action_recall": int(counts[1, 1] + counts[2, 2]) / int(counts[1:].sum()),
            "lexical_false_positive_rate": int(counts[0, 1:].sum()) / int(counts[0].sum())}


def sha(data):
    return hashlib.sha256(data).hexdigest()


@torch.no_grad()
def predict(model, x):
    return torch.cat([model(block) for block in x.split(256)])


def partitions(asr_path, include_asr, include_external=True):
    train, cal, dev = (samples(s, n) for s, n in (("train", 64000), ("cal", 3200), ("dev", 4000)))
    alignment = []
    if asr_path:
        for line in asr_path.read_text(encoding="utf-8").splitlines():
            split, left, raw, right, form, target = json.loads(line)
            if split != "train" or not raw or form not in range(4) or target not in range(3):
                raise ValueError("invalid ASR candidate annotation")
            alignment.append((left, raw, right, form, target))
    # No encoded candidate can appear in multiple partitions; deduplicate
    # calibration/development at model-input granularity too. Reserve both
    # training inputs in the clean-only ablation to keep evaluations paired.
    def key(row):
        return struct.pack("<84H", *itertools.chain.from_iterable(encode(row)))
    hard = contrast_rows("train")
    external_path = HERE / "precision_external.jsonl"
    external = []
    if external_path.exists():
        for line in external_path.read_text(encoding="utf-8").splitlines():
            split, left, raw, right, form, target = json.loads(line)
            if split != "train" or not raw or form not in range(4) or target not in range(3):
                raise ValueError("invalid train-only precision annotation")
            external.append((left, raw, right, form, target))
    train = sorted(set(train + hard))
    seen = {key(row) for row in train + alignment + external}
    if include_external:
        train = sorted(set(train + external))
    def independent(rows):
        result = []
        labeled = set()
        for row in rows:
            signature = key(row)
            if signature not in seen and (signature, row[-1]) not in labeled:
                labeled.add((signature, row[-1]))
                result.append(row)
        seen.update(signature for signature, _ in labeled)
        return result
    cal = independent(cal + contrast_rows("cal"))
    dev = independent(dev + contrast_rows("dev"))
    if include_asr:
        train = sorted(set(train + alignment))
    return train, cal, dev


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--device", default="cuda")
    parser.add_argument("--asr", type=Path, default=HERE / "asr_training.jsonl")
    parser.add_argument("--without-asr", action="store_true")
    parser.add_argument("--without-external", action="store_true", help="exclude additional train-only precision annotations")
    parser.add_argument("--model-out", type=Path, default=ASSET)
    parser.add_argument("--report-out", type=Path, default=HERE / "report.json")
    args = parser.parse_args()
    torch.set_num_threads(2)
    torch.manual_seed(SEED)
    torch.use_deterministic_algorithms(True)
    torch.backends.cudnn.benchmark = False

    original = (HERE / "warm_start.i8").read_bytes()
    if sha(original) != REFERENCE_SHA:
        raise ValueError("expected frozen LWG1 baseline " + REFERENCE_SHA)
    reference, (old_offset,) = load_bundle(original)
    train, cal, dev = partitions(args.asr, not args.without_asr, not args.without_external)
    x, y = rows_tensor(train, args.device)
    cx, cy = rows_tensor(cal, args.device)
    dx, dy = rows_tensor(dev, "cpu")
    calibration_x, calibration_y = cx.cpu(), cy.cpu()
    original_cal = predict(reference, calibration_x)
    original_policy = calibrate(original_cal, calibration_y)

    # Fine-tune the same architecture and quantized starting weights. Select
    # using calibration only, then open development predictions for reporting.
    model = copy.deepcopy(reference).to(args.device)
    model.context.flatten_parameters()
    optim = torch.optim.AdamW(model.parameters(), lr=.0008)
    best_quality, best_epoch, state = None, 0, None
    for epoch in range(16):
        model.train()
        for indices in torch.randperm(len(y), device=args.device).split(256):
            optim.zero_grad(set_to_none=True)
            loss = nn.functional.cross_entropy(model(x[indices]), y[indices])
            loss.backward()
            nn.utils.clip_grad_norm_(model.parameters(), 2.)
            optim.step()
        model.eval()
        logits = predict(model, cx)
        quality = (*calibrate(logits, cy)[:2], nn.functional.cross_entropy(logits, cy).item())
        if best_quality is None or quality < best_quality:
            best_quality, best_epoch = quality, epoch + 1
            state = {k: v.detach().clone() for k, v in model.state_dict().items()}
        print(f"epoch {epoch + 1}, calibration cost {quality[0]}, wrong edits {quality[1]}", flush=True)
        if epoch + 1 >= best_epoch + 4:
            break
    model.load_state_dict(state)
    model.cpu().eval()
    tuned_bytes = quantize(model)
    tuned_cal = predict(model, calibration_x)
    tuned_policy = calibrate(tuned_cal, calibration_y)
    choose_tuned = tuned_policy[:2] < original_policy[:2]
    if choose_tuned:
        selected, chosen_logits, chosen_policy, payload = model, tuned_cal, tuned_policy, tuned_bytes
    else:
        selected, chosen_logits, chosen_policy = reference, original_cal, original_policy
        payload = b"LWG2" + original[4:-4]
    margins = chosen_policy[2:]
    bundle = payload + struct.pack("<ff", *margins)
    tmp = args.model_out.with_suffix(".tmp")
    tmp.write_bytes(bundle)
    tmp.replace(args.model_out)

    # All following development comparisons use the policy frozen above.
    original_dev, tuned_dev = predict(reference, dx), predict(model, dx)
    def old(logits):
        return (logits + logits.new_tensor([old_offset, 0, 0])).argmax(1)
    def compare(gold, v1, v2):
        return {"deployed_v1": metrics(gold, old(v1)),
                "unchanged_weights_selective": metrics(gold, selective(v1, *original_policy[2:])),
                "retrained_selective": metrics(gold, selective(v2, *tuned_policy[2:]))}
    def row_digest(rows):
        return sha(json.dumps(rows, ensure_ascii=False, separators=(",", ":")).encode())
    files = [HERE / "train.py", HERE / "corpus.py", HERE / "precision_corpus.py", HERE / "annotated.jsonl", args.asr]
    if (HERE / "precision_external.jsonl").exists():
        files.append(HERE / "precision_external.jsonl")
    dev_logits = tuned_dev if choose_tuned else original_dev
    ablated = copy.deepcopy(selected)
    with torch.no_grad():
        ablated.output.weight.copy_(selected.output.weight[[0, 2, 1]])
        ablated.output.bias.copy_(selected.output.bias[[0, 2, 1]])
        swap = selective(predict(ablated, dx), *margins)
        for p in ablated.parameters():
            p.zero_()
        zero = selective(predict(ablated, dx), *margins)
    report = {
        "seed": SEED, "torch": str(torch.__version__), "python": sys.version.split()[0],
        "reference_sha256": REFERENCE_SHA, "asr_augmented": not args.without_asr,
        "external_augmented": not args.without_external and (HERE / "precision_external.jsonl").exists(),
        "source_sha256": {p.name: sha(p.read_bytes()) for p in files},
        "training_device": torch.cuda.get_device_name() if args.device.startswith("cuda") else args.device,
        "epochs": epoch + 1, "best_epoch": best_epoch, "parameters": sum(p.numel() for p in selected.parameters()),
        "corpus_counts": {s: dict(Counter(row[-1] for row in rows)) for s, rows in
                          (("train", train), ("cal", cal), ("dev", dev))},
        "corpus_sha256": {s: row_digest(rows) for s, rows in (("train", train), ("cal", cal), ("dev", dev))},
        "bundle_sha256": sha(bundle), "bundle_bytes": len(bundle), "chosen": "retrained" if choose_tuned else "original",
        "keep_margin": margins[0], "rival_edit_margin": margins[1],
        "original_calibrated_margins": list(original_policy[2:]), "retrained_calibrated_margins": list(tuned_policy[2:]),
        "calibration": metrics(calibration_y, selective(chosen_logits, *margins)),
        "calibration_comparison": compare(calibration_y, original_cal, tuned_cal),
        "dev": metrics(dy, selective(dev_logits, *margins)), "dev_comparison": compare(dy, original_dev, tuned_dev),
        "without_rival_margin": metrics(dy, selective(dev_logits, margins[0], -1.)),
        "zero_weights": metrics(dy, zero), "swapped_number_time_heads": metrics(dy, swap),
    }
    args.report_out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
