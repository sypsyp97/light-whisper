# Explicit number formatting model

The checker enumerates all ordered triples of six span classes (216 inputs).
Each transition consumes one complete span. The source cursor and copy cursor
in `format_numbers` implement this traversal. The input already specifies the
intended class. Corpus tests exercise the scanner and classifier that select it.

- `PrefixFaithful` checks span order, preservation and rendering after each step.
  The `rewrite`, `split`, `miss` and `time` configurations corrupt a protected
  word, rewrite a malformed span, omit an integer edit or render a decimal as a clock.
- `StableOutput` checks a second pass over rendered spans. The `again`
  configuration rewrites an already rendered integer.
- `NeighborStable` checks that a rendered numeric span keeps the same abstract
  numeric boundary seen by an adjacent span. This models the clipping in
  `gate_context`. The `leak` configuration exposes the numeral spelling to
  its neighbor. Public paired-sentence tests exercise this in the actual code.

Run from this directory with TLA+ Tools 1.7.4 (or a compatible version).

```sh
java -cp <tla2tools.jar> tla2sany.SANY ExplicitNumbers.tla
java -cp <tla2tools.jar> tlc2.TLC -workers 1 -config none.cfg ExplicitNumbers.tla
```

The positive configuration explores 864 distinct states. Replace `none.cfg`
with each negative configuration to reproduce its invariant violation (exit 12).
Unicode segmentation, minute arithmetic, classifier accuracy and the implementation
of clipping inside a span require separate executable tests.
