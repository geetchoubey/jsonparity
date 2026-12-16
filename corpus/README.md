# Test corpus

## JSONTestSuite

`JSONTestSuite/test_parsing/` and `JSONTestSuite/LICENSE` are vendored from
[nst/JSONTestSuite](https://github.com/nst/JSONTestSuite) (MIT, Copyright (c)
2016 Nicolas Seriot).

- Source: https://github.com/nst/JSONTestSuite
- Commit: `1ef36fa01286573e846ac449e8683f8833c5b26a`
- Files: 318 (`y_` must be accepted, `n_` rejected, `i_` follow SPEC §21)

Used by `crates/core/tests/json_test_suite.rs`.

## pairs

`pairs/<case>/` holds hand-written diff cases: `a.json`, `b.json`,
`expected.ops.json` (the ops in the SPEC §12.2 wire format, in row order), an
optional `options.json` (SPEC §11.1 wire format) and an optional
`expected.warnings.json` (the summary's `warnings`, e.g. W004; when absent the
diff must raise none). Expected ops are derived
by hand from SPEC §10, not recorded from engine output. The `row` field is
omitted; the runner, `crates/core/tests/corpus.rs`, ignores it and compares
everything else exactly.

`expected.rows.txt` is the results view (SPEC §14) of the pair: all rows in
the initial state and after "Expand all", one text line per row (left line
number, kind mark, indented text, `│`, the same for the right, then
`op#i`, `fold#id …` and move badges). Marks: `+` add, `-` remove, `~` change,
`!` replace, `>` move, `#` shadowed. `crates/core/tests/view.rs` checks it
(run with `UPDATE_ROWS=1` to rewrite, then review the diff) and checks that
every op's `row` points at the row carrying it.
