"""Merge a trained LoRA adapter into a standalone bf16 checkpoint.

    python scripts/itn_sft/merge_adapter.py --adapter tmp/itn_sft/out/adapter \
        --out tmp/itn_sft/out/merged

The merged directory keeps the tokenizer, the training system prompt and the
base model's chat template, so serving only needs the prompt builder in
train_lora.py.
"""
import argparse
import json
import shutil
from pathlib import Path

import torch
from peft import PeftModel
from transformers import AutoModelForCausalLM, AutoTokenizer


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", default="Qwen/Qwen3-0.6B")
    parser.add_argument("--adapter", type=Path, default=Path("tmp/itn_sft/out/adapter"))
    parser.add_argument("--out", type=Path, default=Path("tmp/itn_sft/out/merged"))
    args = parser.parse_args()

    tokenizer = AutoTokenizer.from_pretrained(args.model)
    model = AutoModelForCausalLM.from_pretrained(args.model, dtype=torch.bfloat16)
    model = PeftModel.from_pretrained(model, args.adapter)
    merged = model.merge_and_unload()
    merged.save_pretrained(args.out, safe_serialization=True)
    tokenizer.save_pretrained(args.out)
    prompt = args.adapter.parent / "system_prompt.txt"
    if prompt.exists():
        shutil.copyfile(prompt, args.out / "system_prompt.txt")
    metrics = args.adapter.parent / "train_metrics.json"
    if metrics.exists():
        data = json.loads(metrics.read_text(encoding="utf-8"))
        (args.out / "training_summary.json").write_text(
            json.dumps({k: data[k] for k in ("model", "tokens", "mfu", "lora_r",
                                            "trainable_parameters", "seq_len")}, indent=2) + "\n",
            encoding="utf-8")
    total = sum(p.numel() for p in merged.parameters())
    print(f"merged {total/1e6:.1f}M parameters -> {args.out}")


if __name__ == "__main__":
    main()
