# Chinese number formatting for dictation

The desktop formatter can turn “苹果十三 Pro Max，九点二十五分。” into “苹果13 Pro Max，9:25。” It copies the surrounding text byte for byte. “十二生肖” and conventional names such as “参宿四” retain their spelling. The selected policy matched **345/403** independently written full transcripts exactly, compared with **343/403** for the original model. This gain of two utterances, or 0.50 percentage points, was obtained on synthetic text.

## Forms and inference

The scanner visits Chinese cardinals from 1 through 99 and complete `H点M分` clocks with hours 0–23 and minutes 0–59. It accepts 零, 〇 and both forms of 两, including an explicitly voiced zero before a minute. A selected clock has an unpadded hour and two minute digits. Dates, prices, serial digit strings, bare hours and 半 are outside this formatter's scope.

A candidate sees up to 14 original Unicode characters on each side, clipped at a clause boundary. A possible product number needs evidence such as an adjacent brand, edition, model designation or device noun. Counters and ordinals can veto the edit. Clock decisions account for the minute shape, measurements, score predicates, temporal prepositions and event verbs. When a daypart stands by itself before a decimal-like candidate, a rating cue up to 40 characters back can veto an edit across a comma. This additional check stops at sentence endings, semicolons and line breaks. The scanner advances over complete runs in order.

Two compact logistic classifiers make independent predictions from the same training labels. The larger one has separate product and clock coefficient banks. Its semantic features have their own slots, and local character sequences up to trigrams share the remaining buckets. The smaller classifier uses only structural and semantic evidence. Native inference requires affirmative grammar and agreement from both classifiers, then compares their summed integer score to the appropriate calibrated cutoff. The trigger lists affect eligibility and features. They cannot select a rewrite by themselves. Rust performs the arithmetic rendering.

The primary model has **4,096 signed-byte coefficients**. The contextual classifier owns 3,840 slots and the structural classifier owns 256. Quantization at a scale of 16 leaves 2,753 nonzero coefficients. Two little-endian signed 16-bit thresholds add four bytes, giving a 4,100-byte artifact. The cutoffs are 1 for products and 107 for clocks. After the grammar checks, their respective calibration groups contained 1,339 positives and 514 negatives, and 779 positives and 64 negatives. Each threshold exceeds every negative score in its calibration group.

For a one-digit or zero-prefixed minute, the final policy checks for conflicting score, delta and measurement language. It then requires an attached time expression or event, an isolated complete clock phrase, or agreement from the frozen original classifier. A weak date or generic verb alone cannot qualify as an attached clock expression. The original classifier can only corroborate an edit already accepted by the primary model. Its sparse table preserves all 1,863 nonzero coefficients as little-endian unsigned 16-bit indices and signed-byte values, plus the two original clock cutoffs. It adds 5,593 bytes. Together the two weight files occupy **9,693 bytes**, with 4,616 nonzero coefficients. The UTF-8 cue tables add 1,670 and 4,055 bytes.

## Training and evaluation data

The local generator uses distinct sentence and vocabulary banks for training, calibration and validation. The DSH data are original synthetic utterances from `deepseek-v4.1-flash-at-hzdr` at Max reasoning. No recordings or user transcripts were sent to the provider. All retraining runs offline from the checked-in files.

The initial DSH set retained 269 examples from 270. A subsequent 24 topic batches supplied 2,160 examples. Review eliminated 54 misleading or out-of-scope examples and 66 alignment failures. The resulting training, calibration and validation files contain 1,695, 165 and 180 examples respectively. The last four topics were reserved for calibration and validation. Six additional batches supplied targeted safety cases. Review retained 231 for calibration and 118 for validation. These safety cases never enter the fit.

| Final split | Template utterances | DSH utterances | Total | Distinct normalized frames |
| --- | ---: | ---: | ---: | ---: |
| Train | 28,000 | 1,894 | 29,894 | 15,570 |
| Calibration | 5,590 | 388 | 5,978 | 3,028 |
| Validation | 6,400 | 298 | 6,698 | 3,777 |

All split pairs have zero overlap for normalized whole utterances, left/right frame pairs, and the local input neighborhoods actually seen by the scorer. Filtering dropped 70 DSH training examples with overlapping contexts. Validation retained all 298 DSH cases. The trainer interleaves nested subsets by source batch, semantic family, label and numeric shape. DSH samples have four times the training weight of template samples in each architecture. Public regression examples are reserved.

We calibrated separately from model selection. The native scanner identified 578 additional cardinals in calibration and 214 in validation. Whole-sentence selection counts a changed extra span as an incorrect edit. All additional spans in the DSH validation portion were cardinals. They included other uses such as “一栏”. At full training size, candidate selection first minimizes utterances with unintended edits in the DSH subset, then across all validation. Among these candidates it uses the smallest width within one percentage point of the best positive exact-output recall.

## Primary model selection

Each cell shows the number of correctly rewritten target utterances out of 2,674, followed by the number of utterances with an unintended edit out of 6,698. Both architectures use the same 29,894 training examples, split boundaries and candidates.

| Coefficient budget | Previous shared classifier, retrained | Two-view classifier |
| ---: | ---: | ---: |
| 2,048 | 1,439 / 2 | 2,377 / 0 |
| 4,096 | 1,700 / 2 | **2,448 / 0** |
| 6,144 | 1,708 / 6 | 2,442 / 0 |
| 8,192 | 1,861 / 16 | 2,440 / 0 |

At the selected size, a single pooled classifier using the expanded features yielded 1,878 exact positive utterances and five unintended edits. An equal-volume fit using template data alone yielded 2,460 and zero. On the 298 DSH validation utterances, adding varied DSH training examples increased positive exact matches from 111 to 116 and both fits had zero unintended edits. The improvement depended on the evaluation population.

| Training rows, 4,096 coefficients | DSH rows | Exact positives | Utterances with an unintended edit |
| ---: | ---: | ---: | ---: |
| 2,048 | 131 | 2,478 | 0 |
| 8,192 | 520 | 2,452 | 0 |
| 16,384 | 1,031 | 2,454 | 0 |
| 29,894 | 1,894 | 2,448 | 0 |

The selected full-data fit keeps all reviewed training topics. Extra instances of these templates produced no consistent improvement. These measurements support collecting varied language and independent negative cases. They do not establish a sample-to-parameter ratio.

On this primary-model selection population the fit matched 6,472/6,698 utterances exactly, including 1,436/1,548 device numbers, 1,012/1,126 clocks and all 4,024 designated KEEP utterances. Subsequent policy comparisons used the same 298 DSH utterances and a new set of 6,400 generated utterances with threshold and daypart-indexed rating scenarios.

## Final policy and full-transcript results

The following fixed-policy comparison used the same 6,698 final development transcripts for each row. The primary weights and the two numeric cutoffs stayed fixed for the last three rows. “Unintended edits” counts complete utterances with at least one incorrect change, including changes outside the designated target span.

| Policy | Correct targets / 2,393 | Unintended edits / 6,698 | Correct DSH targets / 175 | Unintended DSH edits / 298 |
| --- | ---: | ---: | ---: | ---: |
| Original classifier | 1,419 | 9 | 103 | 4 |
| Primary classifier alone | 2,168 | 51 | 116 | 0 |
| Require attached clock evidence or an isolated clock, with the rating veto | 1,976 | 0 | 95 | 0 |
| Also accept corroboration from the original classifier | **2,060** | **0** | **114** | **0** |

The selected native formatter matched 6,365/6,698 final development transcripts exactly. Model precision was 1,264/1,264 and recall was 1,264/1,381. Clock precision was 796/796 and recall was 796/1,012. On the more varied DSH transcripts it matched 237/298 exactly, including 40/88 model utterances, 74/87 clocks and all 123 KEEP utterances. Unfamiliar product names account for a large part of the remaining coverage gap. Short clocks can also remain in Chinese when timing evidence is weak or the surrounding language describes a score.

Independent exact-output checks covered four frozen cohorts. The original classifier matched 77/86, 125/148, 87/101 and 54/68. The final policy matched 77/86, 125/148, 88/101 and 55/68. Both had zero unintended edits across the 403 transcripts. Earlier cohort summaries informed development priorities across iterations, while the individual inputs remained unavailable to training. These finite synthetic results measure transcript formatting. They do not estimate real-world voice recognition accuracy or establish zero risk on new text.

The independent Rust and Python checks matched all 6,698 reference scores, routes and decisions, plus 3,030 additional boundary cases. Six public regressions passed. Clearing all primary coefficients, or only the 256 structural coefficients, caused both public conversion checks to fail. Clearing only the sparse corroborator changed full-reference decisions and failed the dedicated corroboration parity check. These controls verify that each learned component can affect the result.

## Reproduction and CPU cost

From the repository root, run the following with Python, NumPy, SciPy, scikit-learn and Rust installed. The measured environment used Python 3.13, NumPy 2.3.5, SciPy 1.17.0, scikit-learn 1.8.0 and rustc 1.93.0. The training report includes all 32 architecture/size/data settings, split contamination checks and whole-sentence counts. The reference JSONL contains Python integer scores and decisions for Rust parity.

```sh
python scripts/number_format/train.py --report primary-grid.json
python scripts/number_format/train.py --export
python scripts/number_format/policy.py --report final-native.json --reference final-reference.jsonl
rustc --edition=2021 -O scripts/number_format/benchmark.rs -o itn-bench
```

The primary artifact SHA-256 is `a169f522ffaa28cee8a25664a331a1454739806462e4cb297ad1eb4e14fe8c0b`. To reproduce the sparse table, pass the original `src-tauri/src/services/number_format/weights.i8` from commit `945c6cd99ff845abd703d5c70d68459730e0d1f4` to `policy.py --pack-legacy PATH`. The tool checks the source artifact SHA-256 and produces `0019a6f7dee5054bd9b0684a0d3def29d9181be3407a715deee4d5b96063466b`. The frozen Rust source SHA-256 is `74ca0b679c8c7bc9b9999f8e4690e5c0aa81282c551a12cd3664905278b48250` with LF line endings.

Timing covers the native text formatter, measured in 101 warmed batches of 32 calls on a Core i5-13600KF. It excludes ASR decoding and application delivery.

| Input | UTF-8 bytes | Median | 95th percentile |
| --- | ---: | ---: | ---: |
| 45-character mixed utterance | 119 | 7.79 µs | 9.75 µs |
| 1,440-character mixed paragraph | 3,808 | 248 µs | 288 µs |
| 4,680-character mixed paragraph | 12,376 | 818 µs | 876 µs |
| 736-character passage without numerals | 2,208 | 4.19 µs | 7.91 µs |
