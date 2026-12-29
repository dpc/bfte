# Bounded BFTE safety checks

Run `python3 formal/check.py` from the repository root with Nix flakes enabled.
`tools.nix` uses the flake’s locked JRE and pins TLC 1.8.0 by digest. The
runner prints the path to an artifact directory. The directory contains
the working revision, versions, checked sources and configs, logs with
state counts and depth, and JSON for each expected counterexample.
The gate fails on a timeout, an incomplete search, a wrong violation
or a missing witness.

## What this checks

`Tiny.tla` restricts delivery to keep breadth-first exploration small.
`Tiny.cfg` starts after a trusted, pinned, processed G0. Peers 0, 2 and 3
independently accept one of faulty leader 1’s two round-one proposals,
vote and optionally time out. Each can receive a matching third vote,
a dummy quorum or neither. Eligible peers sign and release finality
signatures. If a certificate can be assembled, all three peers receive it.
Separate schedules build X1/X2 or Y1/Y2 at peers 0 and 2.
Peer 3 receives the round-two certificate
before either block. It tries supplied histories (including the child
alone), reopens, replays the certificate and processes both blocks. Only
the tip needs a finality certificate. `Bootstrap.cfg` instead drives one
genesis through activation without a trusted block.

Terminal self-loops mark the end of these finite schedules. The model
assumes neither fairness nor GST, makes no progress claim, and does not
explore unrestricted network schedules. The separate
negated covers require witnesses for mixed voting, equivocation observed
at different peers, activation, history installation and replay. Two
independent controls change one guard each: authorizing after a local
dummy must violate `DummyExclusion`; accepting a disconnected history must
violate `CertifiedOutput` with a notarized child but no parent at peer 3.

## Mapping to Rust

`BfteCore.tla` provides actions for other schedulers. The corresponding
files live in `crates/consensus/src/consensus/`:

* `Vote` models `handle_vote.rs`, combining the local driver’s choice with
  durable acceptance for self votes. `Finish` models `finish_round.rs`;
  no future votes are buffered. `ImportQC`, `ImportDummy` and `Install`
  model `handle_notarized_block.rs`. A peer keeps a linear chain and
  a separate archive indexed by immutable block ID. The one-tip rewind
  is available but not exercised in Tiny. Only the anchor is pinned.
* `SignFinal`, `ReceiveFinal` and `Activate` model `handle_finality_vote.rs`.
  A round authorization, local signature and `Release` are distinct.
  `released` is monotonic, not a queue. Safety permits arbitrary assembly
  of released signatures, including by peer 1, which can sign any typed
  statement for itself. Local counts use only delivered or local facts.
  A liveness scheduler must also constrain retrieval by source.
* `Process` abstracts the application frontier at whole-block granularity.
  Rejection has no committed transition; a replay controller can check
  refusal and stutter. `Reopen` preserves durable state. No task, crash
  window, evidence pruning, RPC cursor or storage failure is modeled.

This fixed four-member committee uses three distinct signers per quorum.
Assume a single federation, no key reuse, unforgeable symbolic signatures,
correct decoding, collision-free IDs binding round, parent, committee and
opaque payload identity, atomic transactions and a nonbinding authentication
horizon. These checks do not validate wire data, establish Rust refinement
or provide an unbounded proof.

`Tiny.Probe` is a model-only check of activation with a staged child and
no parent, not a Rust history-installation transition. `Install` still
validates ancestry in both runs.
