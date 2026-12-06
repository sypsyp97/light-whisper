"""Score a trained adapter on the frozen cohorts and the reported sentences.

The Rust scanner and the model answer the same question, so the frozen fixtures
are reused as-is: every fixture row is a dictation line plus the expected
written form. The model is scored with the same span-aware metric the scanner
uses, and rows whose period word (晚上/下午/...) the model turns into a 24-hour
timestamp are reported separately, because that is a deliberate contract
difference rather than an error.

    python scripts/itn_sft/evaluate_model.py --adapter tmp/itn_sft/out/adapter
"""
import argparse
import json
import re
import sys
from pathlib import Path

import torch
from peft import PeftModel
from transformers import AutoModelForCausalLM, AutoTokenizer

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from evaluate_dictation_numbers import score  # noqa: E402  (same span metric)
from rewrite_guard import guard_output

ANCHOR = re.compile(r"凌晨|清晨|早上|上午|今早|明早|中午|下午|傍晚|晚上|今晚|昨晚|明晚|半夜")
CLOCK = re.compile(r"(凌晨|清晨|早上|上午|今早|明早|中午|下午|傍晚|晚上|今晚|昨晚|明晚|半夜)"
                   r"[0-9一二三四五六七八九十]{1,2}点")


def system_prompt(adapter: Path) -> str:
    prompt = adapter.parent / "system_prompt.txt"
    if prompt.exists():
        return prompt.read_text(encoding="utf-8").strip()
    raise SystemExit(f"missing {prompt}")


def chat(tokenizer, system, source):
    messages = [{"role": "system", "content": system}, {"role": "user", "content": source}]
    try:
        return tokenizer.apply_chat_template(messages, tokenize=False,
                                             add_generation_prompt=True, enable_thinking=False)
    except TypeError:
        return tokenizer.apply_chat_template(messages, tokenize=False, add_generation_prompt=True)


@torch.no_grad()
def run(model, tokenizer, system, sources, device, batch_size=32, max_new_tokens=160):
    model.eval()
    tokenizer.padding_side = "left"
    out = []
    for start in range(0, len(sources), batch_size):
        chunk = sources[start:start + batch_size]
        encoded = tokenizer([chat(tokenizer, system, s) for s in chunk], return_tensors="pt",
                            padding=True, add_special_tokens=False).to(device)
        generated = model.generate(**encoded, max_new_tokens=max_new_tokens, do_sample=False,
                                   temperature=None, top_p=None, top_k=None,
                                   pad_token_id=tokenizer.eos_token_id)
        out.extend(tokenizer.batch_decode(generated[:, encoded["input_ids"].shape[1]:],
                                         skip_special_tokens=True))
    tokenizer.padding_side = "right"
    return [text.strip() for text in out]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", default="Qwen/Qwen3-0.6B")
    parser.add_argument("--adapter", type=Path, default=Path("tmp/itn_sft/out/adapter"))
    parser.add_argument("--data", type=Path, default=Path("tmp/itn_sft/data"))
    parser.add_argument("--fixtures", type=Path, default=Path("scripts/fixtures"))
    parser.add_argument("--out", type=Path, default=Path("tmp/itn_sft/out/model_report.json"))
    parser.add_argument("--batch-size", type=int, default=32)
    parser.add_argument("--guarded", action="store_true",
                        help="reject unsupported rewrites and keep the input on rejection")
    args = parser.parse_args()

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    tokenizer = AutoTokenizer.from_pretrained(args.model)
    if tokenizer.pad_token_id is None:
        tokenizer.pad_token = tokenizer.eos_token
    model = AutoModelForCausalLM.from_pretrained(args.model, dtype=torch.bfloat16).to(device)
    model = PeftModel.from_pretrained(model, args.adapter).to(device)
    system = system_prompt(args.adapter)

    def predict(sources):
        predictions = run(model, tokenizer, system, sources, device, args.batch_size)
        if args.guarded:
            return [guard_output(source, prediction)
                    for source, prediction in zip(sources, predictions, strict=True)]
        return predictions

    report = {}
    for path in sorted(args.fixtures.glob("explicit_numbers_*.json")):
        records = json.loads(path.read_bytes())
        sources = ["".join(s if isinstance(s, str) else s[1] for s in r["segments"]) for r in records]
        expected = ["".join(s if isinstance(s, str) else s[2] for s in r["segments"]) for r in records]
        predictions = predict(sources)
        overall = score(records, predictions)
        anchored = [i for i, text in enumerate(sources) if CLOCK.search(text)]
        keep = [i for i in range(len(records)) if i not in set(anchored)]
        without = score([records[i] for i in keep], [predictions[i] for i in keep]) if keep else None
        report[path.stem] = {
            "rows": len(records), "exact": overall["exact"],
            "exact_rate": overall["exact"] / len(records),
            "edit_precision": overall["edit_precision"], "edit_tpr": overall["edit_tpr"],
            "keep_over_edits": overall["keep_over_edits"],
            "anchored_clock_rows": len(anchored),
            "without_anchored": None if without is None else {
                "rows": without["sentences"], "exact": without["exact"],
                "exact_rate": without["exact"] / without["sentences"],
                "edit_precision": without["edit_precision"], "edit_tpr": without["edit_tpr"],
                "keep_over_edits": without["keep_over_edits"]},
            "failures": [{"source": sources[i], "expected": expected[i], "prediction": predictions[i],
                          "anchored_clock": i in set(anchored)}
                         for i in range(len(records)) if predictions[i] != expected[i]][:12],
        }

    hand_written = args.data / "holdout.jsonl"
    if not hand_written.exists():
        hand_written = args.data / "sealed.jsonl"
    sealed = [json.loads(line) for line in hand_written.read_text(encoding="utf-8").splitlines()]
    outputs = predict([r["source"] for r in sealed])
    hits = sum(o == r["target"] for o, r in zip(outputs, sealed))
    report["sealed"] = {"rows": len(sealed), "exact": hits, "exact_rate": hits / len(sealed),
                        "failures": [{"source": r["source"], "expected": r["target"], "prediction": o}
                                     for o, r in zip(outputs, sealed) if o != r["target"]]}

    reported = [json.loads(line) for line in (args.data / "train.jsonl").read_text(encoding="utf-8").splitlines()
                if '"category": "reported"' in line]
    outputs = predict([r["source"] for r in reported])
    hits = sum(o == r["target"] for o, r in zip(outputs, reported))
    report["reported"] = {"rows": len(reported), "exact": hits,
                          "failures": [{"source": r["source"], "expected": r["target"], "prediction": o}
                                       for o, r in zip(outputs, reported) if o != r["target"]]}

    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    for name, value in report.items():
        print(f"{name:28s} exact {value['exact']:3d}/{value['rows']:3d} "
              f"({100*value['exact']/value['rows']:5.1f}%)"
              + (f"  edits p={value['edit_precision']:.2f} r={value['edit_tpr']:.2f}"
                 if value.get("edit_precision") is not None else ""))


if __name__ == "__main__":
    main()
