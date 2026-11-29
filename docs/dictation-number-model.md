# Local Mandarin number formatting

An optional setting formats explicit Mandarin numerals after transcription. Rust scans the complete candidate, preserves the surrounding text, and uses the pinned `text-processing-rs` cardinal parser for arithmetic. It recognizes quantities, model numbers, decimals and clock times. The setting also works when AI polish is off. Homophone repair is outside its scope.

## Model and training

A single bidirectional GRU reads up to ten characters on each side of the candidate. Character and bigram embeddings have width 36. A candidate-shape feature represents the entire numeral even when it exceeds the context window. Each GRU direction has 24 hidden units. The output head scores preservation, a number and a clock time. Rust renders the selected action after checking the grammar and range.

The model has 270,579 trainable parameters. The bundled signed 8-bit weights, scales and decision margins occupy 270,635 bytes. Inference runs locally on CPU. A proposed edit must beat both preservation and the other edit class. The calibrated margins in logit units are 4.75 and 2.5.

Fine-tuning used 68,986 labeled windows, including generated contrast pairs and 434 examples aligned with transcriptions of synthetic speech. Training, calibration and development use separate inputs. Calibration assigned a wrong edit a cost of 20 and a missed edit a cost of one. The examples and training code are included under `scripts/dictation_numbers`. The training-only starting weights are separate from the model embedded in the application.

With PyTorch and Rust installed, run these commands from the repository root.

```sh
python scripts/dictation_numbers/train.py --device cuda
python scripts/dictation_numbers/evaluate.py
```

Rust and the CPU PyTorch reference agreed on all 4,002 development candidates. The model SHA-256 is `db5f3531a6f2f7eb6b514bdde362945faf2798b29b68cc2edb1c87c0dd3fa3a8`.

## Evaluation

On 156 independently written sentences, the formatter rendered 68 of 73 requested spans correctly and made two extra edits. It preserved 84 of 86 sentences that called for no changes. This corresponds to 97.14% edit precision and 93.15% recall on this set. The two extra edits included 十万个为什么 and 三个字. The result is specific to this sample.

The constructed suite covers 425 sentences. An additional 12-case fixture checks the distinction between decimals and clock readings. The precision regression gate checks edit counts and repeat-application stability.

```sh
python scripts/check_dictation_numbers.py --synthetic
python scripts/check_dictation_numbers.py --fixture scripts/fixtures/explicit_numbers_clock_context.json
python scripts/check_dictation_numbers.py --fixture scripts/fixtures/explicit_numbers_precision.json --min-hits 68 --max-false-edits 2
```
