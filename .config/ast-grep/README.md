# Imported ast-grep rules

Imported from `~/lab/tau/tau/.config/ast-grep` and `sgconfig.yml` on
2026-09-29, with source HEAD `28d9d2be1255e8738032d2976fae3aa1619d6d1a`.
All eight rule definitions, YAML test cases, and snapshots are copied unchanged.
No rules are excluded.

## Commands

Use the pinned Nix development shell (`nix develop`) for ast-grep and the
other tools:

- `just ast-grep-test`: rule/snapshot tests, path-filter fixtures,
  debug-assert suppression fixtures, and exact struct-count diagnostic tests.
  SelfCI runs this recipe, without requiring BFTE to satisfy the rules.
- `just ast-grep crates`: opt-in scan of BFTE source. Error-level matches
  make the command fail; warnings and hints remain advisory.
- `just ast-grep-debug-assert`: opt-in debug-assert scan plus checks against
  whole-file suppressions and multiple invocations per line.
- `just ast-grep-struct-fields`: opt-in exact field-count diagnostics for
  tracked Rust files.

The general scan recipe already comes from flakebox. Extra test and diagnostic
recipes live in `justfile-ast-grep`, imported through `flake.nix`.

## Policies and limitations

| Rule | Imported severity | Intent |
| --- | --- | --- |
| `no-inline-modules` | error | Require standalone module files; already a BFTE convention. |
| `no-tests-outside-test-files` | error | Require test functions in `tests.rs`, `*_tests.rs`, or `tests/**/*.rs`. |
| `debug-assert-expression-must-not-mutate` | error | Require an acknowledgment above every directly parsed `debug_assert!` invocation. **Does not prove nonmutation.** |
| `limit-rust-struct-fields` | error | Reject named and tuple structs with more than 30 fields. |
| `limit-rust-symbol-path-depth` | warning | Prefer imports/aliases over long symbol paths outside `use` declarations. |
| `silent-ok-discard` | warning | Flag bare `.ok();` error discards outside recognized test contexts. |
| `push-str-format` | warning | Flag temporary formatted strings appended inside `for` loops. |
| `prefer-less-than-comparisons` | hint | Prefer `<`/`<=` for simple values; already a BFTE convention. |

These are structural/lexical checks, not name-resolving semantic analysis.
See `debug-assert-acknowledgments.md` for macro and suppression limitations.
Newly imported policies remain opt-in; this import does not add baseline
suppressions or refactor existing source.

## Adaptations

- Added `--fixtures-only` to the debug-assert regression script so CI tests
  suppression behavior without checking BFTE's adoption of the policy.
  The default script still performs the source-policy preflights.
- Changed the temporary struct-test directory prefix from `tau-` to `bfte-`.
- Adjusted debug-assert documentation to describe opt-in BFTE use, without
  asserting an existing Clippy denial.
- Kept all rule path filters unchanged; their fixtures verify allowed and
  rejected standalone test filenames.

## Initial BFTE findings

`just ast-grep crates` with ast-grep 0.42.1 initially reports:

| Rule | Matches |
| --- | ---: |
| `limit-rust-symbol-path-depth` | 36 |
| `debug-assert-expression-must-not-mutate` | 10 |
| `no-tests-outside-test-files` | 5 |
| `prefer-less-than-comparisons` | 4 |
| `no-inline-modules` | 1 |
| Remaining three rules | 0 |

The scan exits 1 because of 16 error-level findings. Broad cleanup and making
source compliance a CI gate are separate rollout decisions.
