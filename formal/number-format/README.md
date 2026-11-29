# Number formatter model

A source sequence contains three chunks. Each chunk belongs to one of five
classes: unchanged text, valid selected model number, valid selected clock time,
invalid candidate, or previously formatted text. The 125 initial sequences cover
all combinations of these classes.

`Consume` advances one logical chunk. In `src-tauri/src/services/number_format.rs`,
`format_numbers` advances a byte cursor over numeral runs and clock suffixes.
The logical output includes the untouched source between `copied` and the
current cursor. The Rust implementation writes that pending text when it next
emits a replacement or flushes the tail. The model's output records a rendering
decision per chunk. The Rust tests and held-out benchmark check the actual
characters and scanner decisions.

| Checked property | Observable obligation | Fault injection |
| --- | --- | --- |
| Contiguous | Consume every chunk exactly once, in order | `skip.cfg` advances twice |
| Preserved | Copy unchanged, invalid, and already formatted chunks | `rewrite.cfg` renders invalid input |
| Converted | Render accepted model and clock chunks using the correct form | `miss.cfg` drops a model rewrite |
| Finished | Reach end of finite input under weak fairness of Consume | Checked by `normal.cfg` |

Run from this directory with the project's pinned TLA+ tools JAR.

```sh
java -cp "$TLA_JAR" tla2sany.SANY NumberFormat.tla
java -cp "$TLA_JAR" tlc2.TLC -workers 1 -config normal.cfg NumberFormat.tla
```

The normal run visited 500 distinct states (625 generated). Repeating the TLC
command with `skip.cfg`, `rewrite.cfg`, and `miss.cfg` produced the specified
invariant violations. The bounded proof assumes preclassified chunks. Scanner
boundaries, learned classification, Unicode byte offsets and exact rendered text
need separate executable evidence. The regression benchmark compiles the actual
Rust module with `python scripts/evaluate_number_format.py` from the repository root.
