# Chinese number formatting for dictation

The desktop formatter reads a final transcript and decides which spoken Chinese numbers to write as digits. In “下午十六点零八分把苹果十三 Pro Max 带过来”, it can produce “下午16:08把苹果13 Pro Max 带过来”. It copies the surrounding characters, including “下午”, spaces, capitalization and punctuation. Ordinary expressions such as “十二生肖” stay in the input script.

## Supported forms

The scanner recognizes conventional Chinese cardinals from 1 through 99 as possible model numbers. It considers a clock only when it has the full form `H点M分`, with hours 0–23 and minutes 0–59. It accepts 零, 〇 and both forms of 两. An explicitly voiced zero in the minute field is supported. It renders a selected clock with an unpadded hour and two minute digits. Ambiguous small values such as “三点五分” can describe either 3:05 or a score of 3.5 and have their own confidence threshold. Prices, measurements, serial digits, dates, 半 and bare hours are outside the training target. Recognition errors in the transcript can change the decision.

The Rust scanner consumes complete numeral runs in order. It checks grammar and range, then reads at most 14 Unicode characters on either side up to a clause boundary. Inference uses the original transcript as context even when an earlier span has changed length. It has linear running time with fixed-size neighborhoods, one returned string and bounded per-candidate scratch space. The desktop process embeds all inference data.

## What the model learns

A binary logistic regression scores each eligible span. It uses nearby character sequences, word boundaries, the minute shape, and combinations of cues for products, editions, quantities, scoring, timing and words continuing after 分. The cue file contains 277 manually specified entries across eight groups. A cue contributes a feature; contextual weights determine the decision. ASCII case folding and trimming apply only to the features. Arithmetic supplies the output digits after the decision.

The artifact contains 8,192 learned coefficient slots. Fitting used L2 regularization, a fixed liblinear seed and binary features hashed under candidate type. Quantization rounds each coefficient times 16 to a signed byte. Of these coefficients, 1,863 are nonzero. An additional six bytes store three calibrated signed 16-bit cutoffs in little-endian order. Their integer values are 13 for models, 80 for ambiguous clocks and 1 for other clocks. Clearing all coefficients therefore abstains on every candidate. The artifact occupies 8,198 bytes and the cue table occupies 1,670 bytes in the measured checkout.

## Training data and development results

The training set contains 18,269 distinct normalized utterances. The local generator supplies 18,000. The other 269 are reviewed synthetic examples generated with `deepseek-v4.1-flash-at-hzdr` at Max reasoning. Three batches initially supplied 90 examples per label. Review aligned numeral spans and removed one example without a numeral. The checkpoint trains offline from the checked-in JSONL. Neither source uses recordings or user transcripts.

The generator uses separate sentence-frame and vocabulary banks for training and development, with common grammatical markers and the same declared cue inventory. It excludes public issue fragments such as 苹果十三, 九点二十五分 and 十二生肖 from training. Filtering preserves 5,494 of 5,500 generated development examples. The final splits share zero normalized whole utterances and zero normalized left/right frame pairs for the same candidate type. They contain 9,635 distinct training frames and 3,034 development frames. Case and whitespace variants count as duplicates. Both splits still share generator structure and subject matter.

For each setting, each cutoff was the smallest positive integer score above every development KEEP score in its group. All 24 settings consequently preserved 3,631/3,631 such examples by construction. The table gives correctly selected positive spans out of 1,863. The rows use nested training subsets in a fixed order.

| Training rows | 1,024 weights | 2,048 | 3,072 | 4,096 | 6,144 | 8,192 |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 520 | 1,410 | 1,473 | 1,356 | 1,698 | 1,490 | 1,703 |
| 2,079 | 1,414 | 1,483 | 1,399 | 1,713 | 1,563 | 1,722 |
| 8,314 | 1,337 | 1,469 | 1,441 | 1,673 | 1,478 | 1,699 |
| 18,269 | 1,369 | 1,423 | 1,439 | 1,672 | 1,468 | 1,701 |

The selection rule keeps all reviewed examples in the release fit and chooses the smallest width within one percentage point of the best full-data recall. The 8,192-weight fit selected 1,027/1,129 model spans and 674/734 clocks. It abstained on the remaining 102 models and 60 clocks. The 4,096-weight fit selected 1,672 combined, 1.56 points behind. Bucket collisions and thresholds recalibrated for each fit can make the curve nonmonotonic. Here 2,079 training examples already performed comparably, and increasing the template count produced no consistent gain. These measurements give no universal ratio of samples to parameters.

An independent executable comparison matched the Rust integer score and threshold decision to Python on all 5,494 development rows. In a separate run, clearing the learned coefficients while retaining all three cutoffs caused the public mixed model-and-clock regression to fail. The independently written evaluation sentences had zero normalized whole-text overlap with training.

The frozen Rust formatter produced the exact expected text on 77 of 86 independent evaluation sentences. It matched 16/16 model-only, 14/20 clock-only, 34/34 preservation and 13/16 mixed sentences. Thus six clock-only and three mixed sentences missed the expected output. A separate 4,607-character mixed passage matched exactly, with a warmed median around 359 µs. Training and model selection ended before this evaluation.

## Reproduction and cost

From the repository root, run the following in an environment with NumPy, SciPy and scikit-learn. The measured training environment used Python 3.13, NumPy 2.3.5, SciPy 1.17.0 and scikit-learn 1.8.0. The program prints every confusion matrix. `--reference` exports the quantized Python scores and decisions for comparison with Rust on the same raw contexts.

```sh
python scripts/number_format/train.py --report grid.json --reference dev-reference.jsonl
python scripts/number_format/train.py --export
rustc --edition=2021 -O scripts/number_format/benchmark.rs -o itn-bench
```

Two independent invocations produced the same artifact SHA-256, `fd52f986281603c70f69e829f61d839e1093b8eaa1ca75349c95b65c54906450`. The local `itn-bench` binary times only this Rust formatter. On a Core i5-13600KF with rustc 1.93.0, the median and 95th percentile over 101 warmed batches of 32 calls were as follows.

| Input | UTF-8 bytes | Median | 95th percentile |
| --- | ---: | ---: | ---: |
| 45-character mixed sentence | 119 | 8.05 µs | 8.66 µs |
| 1,440-character mixed paragraph | 3,808 | 260 µs | 344 µs |
| 736-character passage without numerals | 2,208 | 4.21 µs | 8.32 µs |

Names, ambiguous product terms and scoring language outside the training distribution can still be mistaken for a supported use. These synthetic development counts and CPU measurements describe text formatting only. Audio recognition quality and total dictation latency require measurements through the corresponding speech engine.
