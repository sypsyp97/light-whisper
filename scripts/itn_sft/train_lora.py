"""LoRA fine-tune of a small instruct model for Chinese dictation normalisation.

The task is a narrow rewrite: the model receives one dictated line and returns
the written form, changing only the spans the product normalises. The adapter
targets every linear projection, and the rank stays small because the delta is
a closed vocabulary of conventions, not new knowledge.

Throughput notes (the reason this file does not use a generic Trainer):

* examples are tokenised once and packed into rows of --seq-len, so no step
  pays for padding;
* with flash-attention-2 each packed document keeps its own position_ids, which
  Transformers turns into a varlen call; with SDPA that path is slow, so the
  flag is decided per device;
* --fused-ce routes the language-model head through Liger's chunked cross
  entropy, which never materialises the 151k-wide logits tensor. On a 0.6B
  model the head is the dominant activation, so this is the largest single win;
* bf16 weights, fused AdamW, no gradient checkpointing.

    python scripts/itn_sft/train_lora.py --data tmp/itn_sft/data --out tmp/itn_sft/out
"""
import argparse
import json
import math
import time
from pathlib import Path

import torch
from peft import LoraConfig, get_peft_model
from transformers import AutoModelForCausalLM, AutoTokenizer

SYSTEM = (
    "你是轻语的中文听写整理器。把口语数字写成书面形式：数量、日期、金额、编号用阿拉伯数字；"
    "时刻写成24小时制（晚上9点半→21:30）；毫升写成ml，升写成L；乘以写成×，除以写成÷，"
    "平方写成²；车型和型号用拉丁字符（宝马叉六→宝马X6、奥迪Q五→奥迪Q5）。"
    "成语、惯用语、量词前的汉字数字保持原样，已经写好的数字不要改动，其余字符逐字保留。"
    "只输出整理后的整句。"
)

PEAK_BF16 = {  # dense tensor-core bf16 TFLOP/s, used only for the MFU report
    "NVIDIA L4": 121.0,
    "NVIDIA A100-SXM4-40GB": 312.0,
    "NVIDIA A100-SXM4-80GB": 312.0,
    "NVIDIA A100-PCIE-40GB": 312.0,
    "NVIDIA GeForce RTX 4070 SUPER": 71.0,
    "Tesla T4": 65.0,
}


def chat_prompt(tokenizer, source):
    messages = [{"role": "system", "content": SYSTEM}, {"role": "user", "content": source}]
    try:
        return tokenizer.apply_chat_template(messages, tokenize=False,
                                             add_generation_prompt=True,
                                             enable_thinking=False)
    except TypeError:
        return tokenizer.apply_chat_template(messages, tokenize=False,
                                             add_generation_prompt=True)


def encode_rows(tokenizer, rows, seq_len, eos_id, reset_positions):
    """Tokenise every example once, then pack documents into fixed-length rows."""
    packed, ids, labels, positions = [], [], [], []
    for row in rows:
        prompt = tokenizer(chat_prompt(tokenizer, row["source"]), add_special_tokens=False)["input_ids"]
        answer = tokenizer(row["target"], add_special_tokens=False)["input_ids"] + [eos_id]
        if not answer or len(prompt) + len(answer) > seq_len:
            continue
        if ids and len(ids) + len(prompt) + len(answer) > seq_len:
            packed.append((ids, labels, positions))
            ids, labels, positions = [], [], []
        ids.extend(prompt + answer)
        labels.extend([-100] * len(prompt) + answer)
        positions.extend(range(len(prompt) + len(answer)))
    if ids:
        packed.append((ids, labels, positions))

    pad = tokenizer.pad_token_id
    inputs = torch.full((len(packed), seq_len), pad, dtype=torch.long)
    targets = torch.full((len(packed), seq_len), -100, dtype=torch.long)
    for i, (row_ids, row_labels, _) in enumerate(packed):
        n = len(row_ids)
        inputs[i, :n] = torch.tensor(row_ids)
        targets[i, :n] = torch.tensor(row_labels)
    if reset_positions:
        pos = torch.zeros((len(packed), seq_len), dtype=torch.long)
        for i, (_, row_labels, row_pos) in enumerate(packed):
            pos[i, :len(row_pos)] = torch.tensor(list(row_pos))
    else:
        pos = None
    return inputs, targets, pos


def batch(rows, size):
    for start in range(0, len(rows), size):
        yield rows[start:start + size]


def fused_ce():
    """Liger's chunked linear cross entropy, or None when unavailable."""
    try:
        from liger_kernel.transformers import LigerFusedLinearCrossEntropyFunction
    except Exception:
        return None

    def loss(hidden, weight, labels):
        return LigerFusedLinearCrossEntropyFunction.apply(hidden, weight, labels)

    return loss


def answer_only_ce(hidden, weight, labels, chunk=256):
    """Causal cross entropy over the rewritten span only.

    The product never needs a logit for the instruction, so gathering the
    labelled rows before the head removes about 60% of the head's work and
    keeps the 151k-wide logits tensor out of memory. Chunking bounds the
    transient allocation; the gradient still flows into every chunk.

    The logits are shifted exactly as in a causal language-model loss: the
    state at position t predicts the token at t+1.
    """
    flat = hidden[:, :-1, :].reshape(-1, hidden.shape[-1])
    target = labels[:, 1:].reshape(-1)
    mask = target != -100
    flat, target = flat[mask], target[mask]
    total = flat.new_zeros(())
    for piece, rows in zip(flat.split(chunk), target.split(chunk)):
        total = total + torch.nn.functional.cross_entropy(piece @ weight.T, rows, reduction="sum")
    return total / max(1, target.numel())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", default="Qwen/Qwen3-0.6B")
    parser.add_argument("--data", type=Path, default=Path("tmp/itn_sft/data"))
    parser.add_argument("--out", type=Path, default=Path("tmp/itn_sft/out"))
    parser.add_argument("--seq-len", type=int, default=2048)
    parser.add_argument("--batch-size", type=int, default=8)
    parser.add_argument("--grad-accum", type=int, default=1)
    parser.add_argument("--epochs", type=float, default=2.0)
    parser.add_argument("--lr", type=float, default=2e-4)
    parser.add_argument("--warmup", type=float, default=0.03)
    parser.add_argument("--lora-r", type=int, default=16)
    parser.add_argument("--lora-alpha", type=int, default=32)
    parser.add_argument("--lora-dropout", type=float, default=0.05)
    parser.add_argument("--limit", type=int, default=0, help="use only the first N examples")
    parser.add_argument("--steps", type=int, default=0, help="stop after N optimiser steps")
    parser.add_argument("--eval-rows", type=int, default=240)
    parser.add_argument("--no-eval", action="store_true")
    parser.add_argument("--ce", choices=["auto", "fused", "chunked", "model"], default="auto")
    parser.add_argument("--compile", action="store_true")
    parser.add_argument("--grad-checkpoint", action="store_true")
    parser.add_argument("--attn", default="auto", choices=["auto", "sdpa", "flash_attention_2"])
    parser.add_argument("--device", default="cuda")
    args = parser.parse_args()

    args.out.mkdir(parents=True, exist_ok=True)
    device = torch.device("cuda" if torch.cuda.is_available() and args.device != "cpu" else "cpu")
    torch.manual_seed(20261129)
    torch.set_float32_matmul_precision("high")

    attn = args.attn
    if attn == "auto":
        try:
            import flash_attn  # noqa: F401
            attn = "flash_attention_2"
        except Exception:
            attn = "sdpa"
    reset_positions = attn == "flash_attention_2"

    tokenizer = AutoTokenizer.from_pretrained(args.model)
    if tokenizer.pad_token_id is None:
        tokenizer.pad_token = tokenizer.eos_token
    model = AutoModelForCausalLM.from_pretrained(args.model, dtype=torch.bfloat16,
                                                 attn_implementation=attn)
    model.config.use_cache = False
    for param in model.parameters():
        param.requires_grad = False
    model = get_peft_model(model, LoraConfig(
        r=args.lora_r, lora_alpha=args.lora_alpha, lora_dropout=args.lora_dropout,
        bias="none", task_type="CAUSAL_LM",
        target_modules=["q_proj", "k_proj", "v_proj", "o_proj",
                        "gate_proj", "up_proj", "down_proj"]))
    model.to(device)
    if args.grad_checkpoint:
        # Recomputation buys the activation memory that a bigger batch needs.
        model.enable_input_require_grads()
        model.gradient_checkpointing_enable(gradient_checkpointing_kwargs={"use_reentrant": False})
    if args.compile:
        model = torch.compile(model)
    trainable = sum(p.numel() for p in model.parameters() if p.requires_grad)
    total = sum(p.numel() for p in model.parameters())
    ce_mode = args.ce
    if ce_mode == "auto":
        ce_mode = "fused" if fused_ce() is not None else "chunked"
    fused = fused_ce() if ce_mode == "fused" else None
    if ce_mode == "fused" and fused is None:
        raise SystemExit("--ce fused requires liger-kernel")
    causal = model.get_base_model()
    body = causal.model  # decoder stack; returns the normed final state without the head
    lm_head = causal.lm_head.weight
    print(f"attn {attn} ce {ce_mode} trainable {trainable/1e6:.2f}M / "
          f"{total/1e6:.1f}M ({100*trainable/total:.2f}%)")

    rows = [json.loads(line) for line in
            (args.data / "train.jsonl").read_text(encoding="utf-8").splitlines()]
    if args.limit:
        rows = rows[:args.limit]
    inputs, targets, positions = encode_rows(tokenizer, rows, args.seq_len,
                                             tokenizer.eos_token_id, reset_positions)
    print(f"packed {len(inputs)} rows x {args.seq_len} tokens "
          f"({len(inputs)*args.seq_len/1e6:.2f}M tokens, {len(rows)} examples)")

    tokenizer.save_pretrained(args.out / "tokenizer")
    (args.out / "system_prompt.txt").write_text(SYSTEM + "\n", encoding="utf-8")

    params = [p for p in model.parameters() if p.requires_grad]
    optim = torch.optim.AdamW(params, lr=args.lr, betas=(0.9, 0.95), weight_decay=0.0, fused=True)
    steps_per_epoch = math.ceil(len(inputs) / args.batch_size / args.grad_accum)
    total_steps = max(1, int(steps_per_epoch * args.epochs))
    if args.steps:
        total_steps = min(total_steps, args.steps)
    warmup = max(1, int(total_steps * args.warmup))

    def lr_at(step):
        if step < warmup:
            return args.lr * (step + 1) / warmup
        progress = (step - warmup) / max(1, total_steps - warmup)
        return args.lr * 0.5 * (1 + math.cos(math.pi * min(1.0, progress)))

    device_name = torch.cuda.get_device_name(0) if device.type == "cuda" else "cpu"
    peak = PEAK_BF16.get(device_name, 0.0)

    def forward_loss(ids, labels, pos):
        if ce_mode == "model":
            return model(input_ids=ids, labels=labels, position_ids=pos).loss
        # No language-model head here: the logits only ever exist for the
        # rewritten span, computed chunk by chunk below.
        hidden = body(input_ids=ids, position_ids=pos, use_cache=False).last_hidden_state
        if ce_mode == "fused":
            return fused(hidden[:, :-1, :].reshape(-1, hidden.shape[-1]), lm_head,
                         labels[:, 1:].reshape(-1))
        return answer_only_ce(hidden, lm_head, labels)

    step, seen_tokens, last_loss = 0, 0, 0.0
    started = time.time()
    window_start, window_tokens = started, 0
    micro = 0
    model.train()
    for _epoch in range(math.ceil(args.epochs)):
        order = torch.randperm(len(inputs)).tolist()
        for start in range(0, len(order) - args.batch_size + 1, args.batch_size):
            if step >= total_steps:
                break
            chunk = order[start:start + args.batch_size]
            for group in optim.param_groups:
                group["lr"] = lr_at(step)
            ids = inputs[chunk].to(device, non_blocking=True)
            labels = targets[chunk].to(device, non_blocking=True)
            pos = positions[chunk].to(device, non_blocking=True) if positions is not None else None
            with torch.autocast("cuda", dtype=torch.bfloat16, enabled=device.type == "cuda"):
                loss = forward_loss(ids, labels, pos) / args.grad_accum
            loss.backward()
            micro += 1
            if micro % args.grad_accum:
                continue
            torch.nn.utils.clip_grad_norm_(params, 1.0)
            optim.step()
            optim.zero_grad(set_to_none=True)
            step += 1
            seen_tokens += len(chunk) * args.seq_len
            window_tokens += len(chunk) * args.seq_len
            last_loss = float(loss.detach()) * args.grad_accum
            if step % 10 == 0 or step == 1:
                if torch.cuda.is_available():
                    torch.cuda.synchronize()
                now = time.time()
                elapsed = now - started
                steady = window_tokens / max(1e-9, now - window_start)
                mfu = (6 * total * steady) / (peak * 1e12) if peak else 0.0
                print(f"step {step}/{total_steps} loss {last_loss:.4f} "
                      f"lr {lr_at(step):.2e} {steady:,.0f} tok/s mfu {mfu:.1%} "
                      f"elapsed {elapsed/60:.1f}m", flush=True)
                window_start, window_tokens = now, 0
    train_seconds = time.time() - started
    tokens_done = seen_tokens
    achieved = (6 * total * tokens_done) / train_seconds
    mfu = achieved / (peak * 1e12) if peak else 0.0
    print(f"trained {tokens_done/1e6:.2f}M tokens in {train_seconds/60:.1f} min "
          f"({tokens_done/train_seconds:,.0f} tok/s, {achieved/1e12:.1f} TFLOP/s, MFU {mfu:.1%})")

    model.save_pretrained(args.out / "adapter")
    metrics = {"model": args.model, "device": device_name, "steps": step,
               "examples": len(rows), "tokens": tokens_done, "train_seconds": train_seconds,
               "tokens_per_second": tokens_done / train_seconds, "mfu": mfu,
               "peak_tflops": peak, "lora_r": args.lora_r, "lora_alpha": args.lora_alpha,
               "trainable_parameters": trainable, "total_parameters": total,
               "seq_len": args.seq_len, "batch_size": args.batch_size,
               "grad_accum": args.grad_accum, "attention": attn,
               "ce": ce_mode, "final_loss": last_loss,
               "peak_memory_gib": (torch.cuda.max_memory_allocated() / 2**30
                                   if device.type == "cuda" else 0.0)}
    if not args.no_eval:
        metrics["eval"] = evaluate(model, tokenizer, args, device)
    (args.out / "train_metrics.json").write_text(
        json.dumps(metrics, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({k: v for k, v in metrics.items() if k != "eval"}, ensure_ascii=False))


@torch.no_grad()
def generate(model, tokenizer, sources, device, batch_size=32, max_new_tokens=128):
    model.eval()
    tokenizer.padding_side = "left"
    outputs = []
    for chunk in batch(sources, batch_size):
        prompts = [chat_prompt(tokenizer, s) for s in chunk]
        encoded = tokenizer(prompts, return_tensors="pt", padding=True,
                            add_special_tokens=False).to(device)
        generated = model.generate(**encoded, max_new_tokens=max_new_tokens, do_sample=False,
                                   temperature=None, top_p=None, top_k=None,
                                   pad_token_id=tokenizer.eos_token_id)
        new_tokens = generated[:, encoded["input_ids"].shape[1]:]
        outputs.extend(tokenizer.batch_decode(new_tokens, skip_special_tokens=True))
    tokenizer.padding_side = "right"
    return [text.strip() for text in outputs]


def evaluate(model, tokenizer, args, device):
    report = {}
    for split in ["valid", "sealed"]:
        rows = [json.loads(line) for line in
                (args.data / f"{split}.jsonl").read_text(encoding="utf-8").splitlines()]
        if split == "valid":
            rows = rows[:args.eval_rows]
        outputs = generate(model, tokenizer, [r["source"] for r in rows], device)
        hits = sum(out == row["target"] for out, row in zip(outputs, rows))
        by_category = {}
        for out, row in zip(outputs, rows):
            bucket = by_category.setdefault(row["category"], [0, 0])
            bucket[0] += out == row["target"]
            bucket[1] += 1
        report[split] = {
            "rows": len(rows), "exact": hits, "exact_rate": hits / len(rows),
            "edited_rows": sum(out != row["source"] for out, row in zip(outputs, rows)),
            "per_category": {k: v for k, v in sorted(by_category.items())},
            "failures": [{"source": row["source"], "target": row["target"], "prediction": out}
                         for out, row in zip(outputs, rows) if out != row["target"]][:25]}
    return report


if __name__ == "__main__":
    main()
