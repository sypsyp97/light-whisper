# Local dictation normalisation model

## Release r2

The [Q8_0 model](https://huggingface.co/yipengsun/light-whisper-itn)
is an optional text formatter for Mandarin dictation, including device names
and software versions spoken with mixed-language number readings. The
Windows installer carries the CPU inference runtime. Enable **Local number
formatting** in **Settings → Input Method** and select **Download from
Hugging Face** to install the model. The rules remain available offline
before the download. Version 1.8.5 requires a one-time 639 MB download
even if you previously downloaded BF16. The older file remains available
for earlier versions.

Q8_0 is a llama.cpp quantization of the same r2 weights. On a local Windows
CPU run with application checks enabled, both files produced identical final
text on 141 inputs and matched 137 targets. This comparison covers only
those inputs.

The public weights start from the original Qwen3-0.6B checkpoint. Rank-8
LoRA with alpha 16 trains in BF16 on synthetic spoken and written text pairs,
including unchanged text, model names, version numbers and approximate
counts. The first run uses 70,756 distinct inputs and 82,317 weighted rows.
The adapter merges into the base and is exported as BF16 GGUF. Public human
recordings are used for evaluation. The application validates suggested
edits against the transcript before applying them.

## Initial training experiment

An optional 0.6B model rewrites one dictated line into the written form the
product promises. It complements, rather than replaces, the deterministic
scanner in `src-tauri/src/services/number_format.rs`: the scanner is
microsecond-fast and exact on the patterns it knows, while the model covers what
a rule library dares not encode — a single 叉 read as X inside a badge, a spoken
badge split into digits, a homophone only the sentence disambiguates.

## Why a model at all

| Class of rewrite | Example | Owner |
| --- | --- | --- |
| Standard ITN | 二零二六 → 2026, 一点五 → 1.5 | either; the scanner is already exact |
| Units and operators | 五百毫升 → 500ml, 三十乘以二十五 → 30×25 | scanner |
| Semantic or colloquial | 宝马叉六 → 宝马X6, 奥迪Q五 → 奥迪Q5, 举马过河 → 车马过河 | model |
| Suppression | 一点（a little）, 十二生肖, 叉车, 三下五除二 | both, and the model is the weaker side |

A rule library cannot map a bare 叉 or a bare 六 without breaking 叉车,
三叉神经, 六神 and 一举两得. That residue is a language-modelling problem.

## Base model

`Qwen/Qwen3-0.6B` (Apache-2.0): strong Chinese coverage for its size, a ChatML
template that already separates system and user turns, and a size that
fine-tunes on a single 12 GB card.

## Data

`scripts/itn_sft/build_dataset.py` and `scripts/itn_sft/lexicon.py` build the
corpus in one pass: 77,579 training pairs over 26 families, plus a reserved
validation split (915 rows) and a hand-written holdout (29 rows) that training
never sees.

| Group | Rows | Contents |
| --- | --- | --- |
| quantities, 两-counters, decimals, scores | 12.4k | counters, zero-rich cardinals, 分 readings |
| clocks | 9.6k | bare hours keep 点, explicit minutes become HH:MM |
| period-anchored clocks | 5.2k | 晚上9点半 → 21:30, anchor consumed |
| units, arithmetic, percent, money, dates | 10.4k | ml/L, ×÷²³, 5%, 2026年11月29日 |
| ordinals, ranges, versions | 2.6k | 第三章第二节 → 第3章第2节, 30到50个 |
| brands, badges, sizes, identifiers, QQ | 10.2k | 宝马七三零, 奥迪Q五, 五 XL, 工号, QQ |
| suppression | 22.0k | idioms, natural 一/两 phrases, 一点, 叉车, already-written digits |
| composed | 7.3k | two families merged into one breath, both edits independent |
| reported | 14 | the sentences that started this work |

Design points that matter:

* suppression is 28% of the corpus and oversampled where banks repeat, because
  declining an edit is the behaviour that protects the user's text;
* idioms are split by index, so the validation score measures whether
  suppression generalises rather than whether a term repeats;
* `lexicon.KEEP_SENTENCES` is hand-written natural usage ("师傅三下五除二就把
  轮胎换好了"), not a term dropped into a frame;
* identifier cues containing numerals (卡号后四位) are excluded — a cue that
  itself holds a numeral teaches the model to rewrite the wrong span;
* the builder refuses to emit a validation row whose source already appears in
  training, and drops the ones that collide.

## Adapter rank

The task delta is a closed list of conventions plus their context conditions,
not new knowledge, so the adapter only needs to rotate a small number of
directions per projection. Rank 8 with alpha 16 over all seven linear
projections gives 5.05 M trainable parameters (0.84% of the base), and the final
adapter is trained at that rank.

Measured at an identical budget on the previous corpus, rank 8 scored 397/400 on
reserved validation and 17/18 on the handwritten set, while rank 16 scored
394/400 and 18/18 — a difference inside sampling noise, which is the useful
result: the corpus carries about rank-8 worth of information. Rank 16 buys a
margin, rank 32 would only add capacity for memorising templates.

## Training and throughput

| Setting | Value |
| --- | --- |
| precision / attention | bf16, SDPA |
| packing | 2048 tokens per row, documents concatenated |
| loss | chunked cross entropy over the rewritten span only |
| optimiser | fused AdamW, lr 2e-4 cosine, 3% warmup |
| batch | 2 × 2048 tokens, 1400 steps (5.73 M tokens) |
| hardware | RTX 4070 SUPER, 12 GB |
| throughput | 7.9 k tokens/s, 28.6 of 71 TFLOP/s |
| MFU | 40.3% |
| peak memory | 10.3 GiB |
| wall clock | 12.0 min |

Shape sweep on the same card:

| Configuration | Tokens/step | Throughput | MFU | Verdict |
| --- | --- | --- | --- | --- |
| 2048 × 2 | 4096 | 7.9 k tok/s | 40.3% | adopted |
| 3072 × 2 | 6144 | — | — | exceeds 12 GB |
| 2048 × 3 | 6144 | — | — | exceeds 12 GB |
| 4096 × 1 | 4096 | — | — | overflows into shared memory |
| 2048 × 4 + gradient checkpointing | 8192 | 5.0 k tok/s | 25.7% | recomputation makes it slower |

Three things set the 40% figure. The language-model head never runs over the
prompt: only the labelled answer rows reach it, in chunks, which removes the
151k-wide logits tensor that otherwise dominates activations on a 0.6B model.
With `position_ids` reset per packed document, the SDPA path in Transformers
builds an explicit mask and runs 3× slower, so the default is contiguous
positions. And 4096 tokens per step is the memory ceiling here: anything larger
either fails or silently spills into shared memory and collapses to about
1 k tok/s.

What is left for speed is not MFU but arithmetic: the model's loss saturates
within a few hundred steps, so the wall clock is simply steps × 0.52 s. A
larger card is the only real multiplier — an A100 40 GB with flash-attention-2
would take 16k tokens per step and roughly a quarter of the time.

## Results

| Set | Rows | Exact | Notes |
| --- | --- | --- | --- |
| reserved validation | 915 | 99.6% | unseen bank wording, held-out idioms |
| handwritten holdout | 29 | 96.6% | template-free, written after the conventions |
| reported sentences | 14 | 100% | the lines from review |

The frozen cohorts under `scripts/fixtures` were written against the scanner and
therefore encode its anchor-preserving clock style. Excluding the rows whose
period word the model turns into a 24-hour timestamp:

| Fixture | Exact (all) | Exact (no anchor rows) | Edit precision | Edit recall |
| --- | --- | --- | --- | --- |
| blind | 78/95 | 78/88 (88.6%) | 0.85 | 0.99 |
| precision | 137/156 | 137/146 (93.8%) | 0.86 | 0.89 |
| confirmation | 27/30 | 27/28 (96.4%) | 0.92 | 1.00 |
| sealed | 51/62 | 51/58 (87.9%) | 0.70 | 0.87 |
| holdout | 13/19 | 13/18 (72.2%) | 0.70 | 1.00 |
| clock context | 6/12 | 6/9 (66.7%) | 0.60 | 0.67 |

The scanner is exact on those files by construction, so the honest reading is
that rules still win on patterns a rule library already encodes; the model earns
its place on the residue. The residual model errors are concentrated in two
places: a clock whose lead word is outside the training vocabulary is read as a
decimal (about 0.4% of validation), and one holdout row keeps a space before 和
after a size token.

## Reproducing

```sh
python scripts/itn_sft/build_dataset.py --out tmp/itn_sft/data
python scripts/itn_sft/train_lora.py --data tmp/itn_sft/data --out tmp/itn_sft/final \
    --lora-r 8 --lora-alpha 16 --steps 1400
python scripts/itn_sft/evaluate_model.py --adapter tmp/itn_sft/final/adapter
python scripts/itn_sft/merge_adapter.py --adapter tmp/itn_sft/final/adapter \
    --out tmp/itn_sft/final/merged
```
