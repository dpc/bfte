# BFTE safety checks

* `nix develop -c bash formal/suite.sh ci` runs the SelfCI `formal` job:
  tiny safety checks, mutants, covers and bidirectional fork replay.
* `nix develop -c bash formal/suite.sh full` adds pacing, membership,
  real-horizon adversarial replay and TLAPS. Run this separately from CI.

`python3 formal/prove.py` uses TLAPS (Zenon and Z3) to prove honest
quorum intersection for any finite nonempty committee with fewer than
one-third faulty members. Given `SingleChoice` and `Exclusive`, it proves
unique real notarization and dummy/finality exclusion per round.

`Signing.tla` establishes those signing premises for `BfteCore` under
`CommitteeOK`. This assumption carries through the induction: `Peers`
and its faulty subset are fixed but arbitrary within the same size and
fault bounds as the intersection theorem. It excludes reconfiguration.
`Initial`, `Step`, `SigningDiscipline` and
`Certificates` cover `Init` and arbitrary sequences of steps, each a
stutter or an action from one of the nine core action families. This
scope extends beyond TLC schedules.
`Signing.Next` quantifies over typed inputs, including in-range rounds
for `SignFinal`, and excludes test probes. The proof requires disjoint
real, dummy and finality IDs, with dummy and finality IDs bound to their
rounds. It covers all modeled rounds for arbitrary finite `MaxRound`. The
union of private and released signatures grows monotonically, so
certificates and existing proposal justifications persist.

`Ancestry.tla` also assumes that each honest real vote has a notarized
parent (or the common root) and dummy certificates for skipped rounds.
Given these premises in one signature history, every higher notarization
descends from each finalized block, even if the lower certificate forms
later. Complete parent-linked notarized outputs ending at the root or a
finalized tip agree up to the shorter length. TLC checks related premises
on bounded schedules.

`RoundAncestry.tla` proves `AncestryQC` and output prefix `Agreement`
conditional on one committee schedule and signature history through round
`h`. Each round in `Base..h` uses its own committee, including for parent
and skipped-round certificates. Committees need not overlap. Fewer than
one third of each committee may be faulty for that round, counting keys
that can violate its signing rules even after removal. The remaining
members must respect the same signing and justification rules as above.
Taking `h = r - 1` requires no
agreement on round `r` (and allows an empty range at bootstrap). This
does not prove that peers authenticate the same schedule or that dynamic
transitions preserve those rules.

`ScheduleStability.tla` proves equal full snapshots at round `r` when
both observers satisfy `r < frontier + Delay` and their activated outputs
are prefix-comparable. `CertifiedLookup` derives prefix comparability from
`RoundAncestry` through `h`, which can be `r - 1`.
`Applied` assumes increasing block rounds,
a processed frontier within the output, deterministic net writes for
completed blocks, and a shared initial snapshot. Even partial writes must
activate at least `Delay` rounds after the source block, not the cursor.
The proof models resolved snapshots, not hash storage.

`FirstAuthentication.tla` derives a witness for any authenticated `r`
on a finite local trace from the anchor. The proof assumes `Applied`
throughout the trace, append-only output, a nondecreasing frontier, and
authentication of each new tip **before** the frontier advances, including
on imports. This check establishes that the new tip's round is within
the old horizon; it does not verify the tip's certificate.
At first authentication, the entire activated suffix lies below `r`,
and its lookup matches the observer's later lookup. The processed
prefix needs no separate tip finality certificate. For example, with
pinned genesis, `Base = 1`, and `Delay = 4`, processing genesis moves
the frontier from 0 to 1. At that point, importing round 4 across a gap
becomes possible. Partial writes from that block cannot affect rounds
below 8. Finishing the block moves the frontier to 5 and authenticates
rounds 5 through 8 together.

`DynamicAgreement.tla` proves `SnapshotAgreement` by induction on rounds.
`Views` includes historical observations along each local trace.
For each authenticated round, `Selector` can pick any observed committee,
independent of its choices in other rounds. It requires neither agreement
nor a committee for unseen rounds.
If `r` were the first round with a disagreement, every earlier live round
would have an observer. Agreement in those rounds lets the proof transfer
each local certificate to the selected committee. Both first-authentication
outputs therefore satisfy `CertifiedLookup` through `r - 1`, ruling out
the disagreement even at bootstrap.
The theorem proves equality of full authenticated snapshots, including peer
order. Pending schedules and speculative lookups are outside its scope.

`OutputAgreement` proves prefix agreement for any increasing, parent-linked
outputs from the common anchor that have local notarizations and tip
finality, even before activation. Each certificate, including imports and
dummy gaps supporting honest votes, needs a quorum under some historically
authenticated snapshot for the certificate's round in the same signature
history. `Signers` maps snapshots to stable member keys.
`Premises` assumes these local output and signing rules at historical
views, the per-round fault bounds above, and the trace assumptions of
`FirstAuthentication`. Neither the fixed-committee transition proof nor
this composition establishes those premises for reconfiguration in Rust.

`LocalQC` requires an authenticated view for the certificate’s round
somewhere in `Views`. It does not establish that the view preceded
formation or use of the certificate.

For abstract `ViewDomain` transitions, `ViewSteps.tla` derives `Trace`.
It also derives `LocalOutput` if `Views` includes every trace position.
The model starts at frontier zero, with either unprocessed genesis or a
virtual root with empty effects (`Base = 0`). It appends only parent-linked,
increasing suffixes. The installing observer needs notarizations for all
new blocks and finality for the new tip under its **old** authenticated
snapshots. The model treats application as a separate step. It allows
replacement of partial writes only for the earliest unfinished block and
measures the minimum activation delay of `Delay` rounds from that block,
not from the cursor. Finishing requires the deterministic net effects to
be in place and advances to the actual source round plus one.
Reopening stutters, even mid-block. The resolved index recurrence specifies
the representation; it does not prove disk recovery or module determinism.

These checks use the full signature envelope `v` rather than the signatures
available at any given time. To model retained certificates, `Persist`
keeps a previously authenticated lookup unchanged on the same observer's
trace, and the signatures stay in the envelope. Rust need not reverify a
retained certificate on activation. The checks do not prove certificate
availability, signing discipline, or Rust refinement.

\`SignDomain.tla\` models one durable trace per stable key. Each signing step
uses the old view and tentative tip. At the current clock, a new choice must
extend that tip. Raising the tip requires a real certificate and can only
shorten or empty the trailing gap. A dummy quorum advances the clock by one.

In \`SignSteps.tla\`, we prove that \`LocalSupport\` holds at acceptance and
survives tip changes, without requiring a gap-proof guard on proposals. Every
ordinary signature, including the leader's, has a stored choice. Finality
requires stored authorization, which checks for a dummy decision, including
one made in the same step. Restart preserves all four ghost components:
choices, dummy decisions, authorizations, and possible signatures.

\`SigningRules\` derives \`LocalRules\` from distinct, round-tagged statement
kinds, the local committee's historical fault budget, and \`Origins\` for each
nonfaulty member. A single trace must cover all of that key's nonfaulty
signatures in \`v\`, even if the key leaves and rejoins. Faulty-round facts
require no such witness. The signing proof requires only that its old views
belong to \`Views\`; it does not require \`ViewTrace\`. The rotation fixture
checks synchronized view and signer traces for both committees and rejects
forgotten decisions, conflicting choices, dual authorization, and
unauthenticated progress.

`CheckDomain.tla` synchronizes one observer's view and signing steps.
Under `CheckedTrace`, the observer must check each notarization and tip
finality before using it for installation, each dummy skip and raised tip
before use, and the notarization before using it to authorize new finality.
Each check uses the pre-step authenticated snapshot for the statement's
round and the event's signature facts. Model immediate verification and use
as two steps. The ghost cache records successful checks across reopen and
pruning. It does not represent the contents of a Rust database.

`CheckSteps.tla` proves `CheckedPrefix`: every prefix whose views are
in `Views` satisfies both `ViewTrace` and `SignTrace`. To justify each
use, `Persist` relies on the same observer's previously projected view
prefix and does not require agreement. A quorum in a finite committee
remains a quorum in `v` even if the observer no longer has those signatures.

`CutDomain.tla` composes local traces in `Execution(d,n)`. Each stable
key in `d.keys` has a view, signer and event trace. The indices are key
first, then global tick. Keys can stutter independently. Each
authenticated live committee must meet its historical fault budget, with
every nonfaulty member represented. A check can use any
subset of the previous tick's possible signatures, plus arbitrary facts
for keys faulty at the statement's round. This models potential release,
not delivery.

In `CutSteps.tla`, `PriorSignature` rules out future nonfaulty signatures
at each check. To apply `PrefixAgreement` at any cut k through n, bind
`Views` to all observations through k, `v` to `Available(d,k)` and
`Members` to any selector for those observations (`Cut(d,k)`). The proof
derives `Premises`, valid caches at k, snapshot agreement and comparable
outputs without relying on later agreement. For a pending installation,
use the cut **before** the step. In `Execution`, installing finality
below the tentative tip cannot lower the tip, but `CachedPace` can
raise it in the same tick. The next proof derives exact retention of
the old path and pace in the lower-install branch of `PathExecution`.

`PathDomain.tla` adds `d.paths[i][j]`, the logical tentative chain of
block identities at each tick. In `PathExecution`, a tentative raise
supplies a connected, increasing path of previously checked blocks
extending the activated output. Finality installation supplies a checked
suffix extending that output. `ReplacePath` keeps the old path if its
first successor above the target directly extends the incoming tip.
Otherwise, it replaces the path and allows a clock reset if the tip
falls.

In `RetainSteps.tla`, `BeforeInstall` uses only the pre-install cut and
an aligned path (checked, extending the output, and matching the signer
tip). For any pending installation no higher than that path, the incoming
chain is a prefix of the path. If the installation is strictly lower,
the first successor therefore passes the retention test. The old path
needs notarization, not finality.

`PathProjection.tla` derives alignment and `Execution` up to the cut
before the first prefix mismatch, if there is one. `PathSteps.tla` binds
the proof instance at that cut and rules out the mismatch. `PathsRefine`
then gives `Execution` and alignment at every cut of an arbitrary trace
`D` of length `N`. Apply `PrefixAgreement` with the cut of interest, not
the internal contradiction witness `K`. The proof models indexed chains.
It does not cover Rust database iteration, pinned checks, certificate
availability, or signing-state pruning.

`PathAgreement` applies `PrefixAgreement` directly: with no mismatch,
K defaults to N, so the instance proves agreement through N.

`prove.py` runs two one-state TLC fixtures before invoking TLAPS.

`InstallTrace.tla` supplies one 26-step `PathExecution` with two stable
keys, singleton committees, no faults, and `Nat` bounded to 0–26.
The fixture also checks `Execution`, alignment, and every cut.
The trace skips round 2 with a dummy quorum and retains tentative
block 3 when it installs finalized block 1 below it. After a partial
write, an overwrite, and reopens on both sides of completion, B
replaces A at round 4. Both observers install blocks 3 and 4 together
and check the full finality certificate for block 1 (round 1) under
its historical committee after rotation. A signs again in round 5
with its original durable history.

The negative controls exercise transition guards, including those for
future signatures,
same-step certificate use, rollback, early completion, and
out-of-committee signing. Separate `CheckAt` probes supply the
signatures explicitly to isolate the exclusive horizon and stale
signer check. The fixtures check fixed abstract witnesses; they do
not explore the state space or replay the Rust implementation.

`Rotation.tla` runs
against the shared `RoundDomain` and `DynamicDomain` predicates. Two
traces import sparse outputs at rounds 4 and 8, with disjoint committees
and a partial schedule write. The fixture checks concrete trace witnesses
and bounds `Nat` to 0–13 only in TLC. It tests the abstract minimum delay,
not Rust’s reservation formula. Negative controls cover an import at the
old exclusive horizon, a premature write, old keys certifying new finality,
and a missing dummy quorum. The slow trace exercises individual view steps,
including restarts before and after completion. For the fast trace, the
fixture checks only the coarser `Trace` predicate. The step controls also
reject completion with the wrong effects or a skip past an unfinished
source.

`Progress.tla` proves that accepted proposals have justification and keep
it when the tip changes. Under `Model` and the history premise below,
`Start` and `Preserve` cover `Signing.Next` and stutter. The invariant tracks
a certified tip or root, a local round at or above the chain boundary, and
dummy certificates for the trailing gap up to that round. It does not
require certificates for earlier gaps. Possible signatures back the votes,
including a local vote signed in the same step. `Model` requires a nonempty
round range, typed real rounds, distinct statement kinds, and an anchor
sequence with boundary `Base` and a tip that is not real.

`Support.tla` derives `Ancestry`'s `Evidence` from the invariant and
`Model`. It reuses the exclusive dummy and finality pair at `Base` outside
the modeled range, where there are no real blocks or required skipped
rounds.

In `Finality.tla`, we prove without relying on `HistoryStep` that local
evidence in `Possible`, including private signatures, backs local finality
certificates. Under `Identifiers`, the proof covers `Init`, `Signing.Next`
and stutter. It does not cover the full `Provenance` predicate.

In `Histories.tla`, we map concrete sequences to `Ancestry` histories by
placing the anchor tip at index zero and skipping the anchor's length.
`HistInit` establishes `HistInv` in the initial state under `Model`.
`HistInv` requires parent-linked notarized chains and output prefixes that
end at the anchor or a locally certified round. `OutputAgreement` derives
`BfteCore` agreement under `Model` and `HistInv`. In `Incoming.tla`, we use
the same assumptions before an install. If the incoming tip would lower
the boundary, `LowerInstall` proves that the output plus the supplied suffix
is a prefix of the old chain and that the old tip is strictly higher.

In `Retention.tla`, we prove `HistoryStep` under `Model`, `HistInv`, and
`Pinned` (the pinned anchor has round zero; bootstrap has no anchor
blocks). Because TLAPM treats the built-in `SelectSeq` as opaque,
`BfteCore` spells out the prefix table from TLC 1.8.0's definition.
We prove the recurrence and show that rounds increase along the live
chain. If the incoming tip would lower the boundary, the filter for
higher rounds returns the exact remaining suffix, so the install retains
the entire old chain. Otherwise the filter returns nothing, and the
install ends at the incoming tip. In both cases, the installed sequence
is a path that extends the old output and uses pre-state signatures.

`ActivationPaths.tla` proves that choosing the highest available certified
index preserves a prefix of the chain and extends the old output.
In `Safety.tla`, we check all nine action families and stutter.
`CoreContinuity` establishes output extension directly between consecutive
states, including on reopen. `HistStep` uses `InstallStep` to discharge
`HistoryStep` and preserves `HistInv` under `Model` and `Pinned`.
Together with `HistInit` and `OutputAgreement`, these are the induction
obligations for fixed-committee agreement at every reachable state.

`Recovery.tla` proves the full `AppendOnly` predicate under `Model` and
`Pinned` (`RecoverInit`, `RecoverStep`, `AppendSafety`). At each step,
the previous output remains a prefix of the new output. The processed
frontier is either `Base` or one past the round of a block that remains
in the output. Because live rounds increase strictly, the frontier cannot
exceed the output boundary.

`Storage.tla` proves that the archive contains every chain block. Each
archived block has a local payload and either a pin or a quorum in local
proofs. `StorageInit` and `StorageStep` preserve these facts under `Model`
and `Pinned`. To derive `CertifiedOutput`, `LocalOutput` also requires
`RootLink`: if a pin exists, it is the only anchor block and its parent
is "-". The proof covers availability of symbolic IDs. It does not
establish byte availability or implementation durability.

In `Origins.tla`, `OriginsInit` and `OriginsStep` strengthen the storage
invariant under `Model` and `Pinned`. `ConcreteOrigins` and `ConcreteTypes`
derive the full `BfteCore` predicates `Provenance` and `TypeOK`. Local votes,
proofs, and finality evidence use only released signatures or the local
peer's own signatures. Each authorized round lies below the peer's round
and has an archived block, even after chain replacement. `TypeOK` permits both
the round and processed cursors to be as high as `MaxRound + 1`. The proofs cover states and
steps for `Signing.Next` and stutter; they do not establish Rust refinement.

In `Temporal.tla`, TLAPS combines these results to prove
`FixedCommitteeSafety` under `CommitteeOK`, `Model`, `Pinned`, `RootLink`,
and the assumptions of `BfteCore`:
`Init /\ [][Next]_core => []ConcreteSafety /\ [][Continuity]_core`.
The proof covers all eleven `BfteCore` state predicates listed in `Tiny.cfg`
and output extension between successive states, without assuming a schedule
or fairness. `Choices` derives the cardinality and dummy checks from `Inv`.
For `GapEvidence`, `InsideGap` uses the justification of the first later
block for gaps inside the chain; `ProgressInv` covers the trailing gap.
The temporal step uses LS4 (PTL). `tools.nix` builds LS4 and its translator.

The behavior can be arbitrarily long, even though `MaxRound` is finite.

`Pruning.tla` proves `PruningSafety` under the same assumptions except
`RootLink`. The model keeps signing history as ghost state and uses `Live`
to filter local dummy markers, finality authorizations and individual
finality evidence at `Boundary(output)`. For rounds at or above the
boundary, `Vote`, `Finish` and `SignFinal` get the same lookup results with
or without the projection. Rows below the boundary cannot return to the
projection: extending output and increasing rounds keep the boundary
from moving backward. Certificates keep separate quorum witnesses from
`Possible`, including for expired rounds.

The proof covers the projection. It establishes neither a Rust storage
refinement nor that Rust can serve the projected evidence. The model
allows `Release` to release old signatures and `ReceiveFinal` to add stale
individual votes or extra votes after certification. Rust skips validated
stale remote updates and individual updates for certified rounds. It
rejects stale local submissions and accepts valid old whole certificates
for authenticated rounds.
`Adversarial.View` reports the union of known signers. That union need
not match the signers in the stored QC if a vote outside that QC arrived
first.

## Bounded checks

TLC checks `Committee(Peers,Faulty)` and the shared `ProofDomain.tla`
premises (`Model`, `Pinned`, `RootLink`) before exploring `Tiny` with
either anchor. This witnesses that the assumptions hold together for
both fixtures, not that the schedules exhaust `Signing.Next`.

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

## Alternating forks and Rust conformance

Run `python3 -B formal/fork.py` from the repository root. The runner also
requires Cargo. It checks a four-peer core schedule with threshold three,
starting from processed genesis and covering rounds 1–7 with an authentication
horizon of 32. The adapter verifies leaders
3,1,1,0,3,2,2,3 against the actual committee. A=0, D=1 (faulty), B=2, C=3.

X1 and X3 use votes from A, B, and D. Y2 and Y4 use votes from B, C, and D.
B votes normally then times out in rounds 1–3, imports X1 and then rewinds to Y2. After GST, D goes silent.
The schedule drops D's undelivered packets and retains archived signatures.
B has pending work for round 5. The schedule does not model RPCs, require
a particular driver timeout trigger, or establish fair or unbounded progress.

* `baseline` omits tentative installation. A cannot import Y4 over X1/X3
  with one rewind. Y2 is stale, and A has no certificate for recovery. A
  times out in round 4. In round 5, B proposes and both B and C vote,
  then time out.
  `Closed` checks the stuck projection after GST, without relying on schedule
  exhaustion. Before any round or chain change, retries can deliver at most
  the facts in `Upper`, including every old signature, all eligible
  finality signatures, and all current votes and timeouts. Even this
  overestimate lacks a finality or current dummy quorum and any newer QC
  importable by extension or one rewind. No output awaits processing.
  `Retry` also checks the concrete model import and processing actions.
  The argument covers the fixture's blocks and baseline rules without
  exploring all packet interleavings.
* `fixed` tries the same refusals, then installs the anchored Y2/Y4
  tentative suffix, rejects its duplicate, and reopens A. Only genesis
  is activated there. `certificate` instead supplies D's finality vote
  for round 4 before GST and completes a certificate at A with B and C
  afterwards, allowing the same suffix via finality recovery. In both
  cases all three honest peers finalize the work-bearing W5 block and two
  successors. The trace does not check application effects.

`Fork.tla` emits the inputs for `tests/support/fork.rs` in
`crates/consensus-tests`. The normal runner uses current Rust for all
policies (baseline never calls the new API). Historical validation used
the consensus sources at 0144c7, with the same baseline adapter except
for matching private errors by Debug output and omitting the unavailable
tentative call. `model.json` and `rust.json` record schema 1: `src` is
the actor for local actions and sender otherwise; `dst` is the receiving
database. GST is a model marker. Block IDs bind parents and payloads;
only W5 has nonempty work. A local vote or sign event includes the signing
callback and successful database commit; `release` makes that packet
available to `send`. Acks advance application processing separately.
After each event, compare each honest peer's round, canonical chain,
activated output, processed frontier, released facts, and servable finality
evidence (excluding genesis). The comparison omits private vote tables and
authorizations, so rejection checks verify rollback only in this projection.

`Replay.tla` extends the same transition system. It checks the Rust trace
at every index before allowing the next operation, retaining hidden state.
The matching Rust trace replay must reach its terminal index to violate
`NoComplete`. Changing a signer, parent, release, or processed frontier
must violate `NoMismatch` at the changed step. These checks show agreement only on these traces.
## Bounded horizon and silent leaders

Run `python3 -B formal/pacing.py` to check ten deterministic schedules in
`Pacing.tla`. The schedules reuse `BfteCore` and the fork committee and
leaders. Each starts at processed G0 (frontier 1), with horizon 4 and maximum
round 6. None forces timeouts. At GST, the schedules discard undelivered
packets from D and silence D, while keeping honest archives and signatures.
The runner requires the exact named violations and checks their witness states.

* **Horizon.** In `dummy`, four dummy quorums advance the system to round 5.
  Leaders may propose, but ordinary votes do not reach quorum. In `locked`,
  A, C, and D notarize four blocks; B times out before importing each quorum.
  Only A and C can sign finality. No activated output awaits processing.
  At round 5, `NoHorizon` witnesses both node ack pacing and an independent
  core authentication refusal, even though leader B has work. In `catch-up`,
  B stays partitioned instead. After GST, B imports one round at a time without
  dummies and supplies finality. All three peers then activate and process the
  history and a new W5.
* **Silence.** In `idle`, no timer arms. In `module` and `transaction`,
  only A has eligible work. Both idle peers receive A's dummy vote, but
  one vote is not enough to wake them. `NoSilence` covers these stalls.
* **Recovery.** In `rotate` and `include`, two peers have module work. More
  than f dummy votes wake the third peer. In `params`, followers wake on
  the shared pending schedule. In `leader-dummy`, D's dummy vote arrives
  before GST and triggers the first rotation. In all four cases, the
  mismatch after the dummy round gives each peer a reason to time out in
  round 2. A proposes in round 3. `NoRecovery` witnesses fresh activation
  beyond the rotation itself.
  Only `include` places A's module item in the symbolic payload. The model
  does not check execution or inclusion of other peers' items.

`Triggers` combines `finish_round.rs` with `Reasons` from
`node/src/run_consensus/demand.rs`. Proposal and timeout tasks use
`Reasons` to check local demand.
Each fixture fixes the work. Module results are fresh and nonempty, and the
self-vote watch tracks the latest notarized boundary. Virtual local expiry
follows arming in base timeout units. At this scale, the finality-lag exponent
in `getters.rs` does not grow, so it does not reach its cap. These checks say
nothing about elapsed time at the production horizon of 32.

`Closed` checks the stalled projection under retries and all evidence peers
can still sign. It assumes no new demand and uses the fixture's fixed
histories. It does not check TLC schedule exhaustion. These bounded model
checks do not cover Rust replay, RPC timing, fair cycles, or unbounded
liveness.

## Membership activation

`python3 -B formal/membership.py` checks two replicas applying the same
history at different speeds, including a reopen between two effects in one
block. `Membership.tla` scales both the authentication horizon and the
delay base from 32 to 4. It assumes activated blocks and atomic item
commits; it does not verify how committees authenticate history. The
collision, inversion and missing-snapshot controls isolate pre-fix rules
in TLC, not a replay of old Rust. `cargo test -p bfte-consensus --lib
membership_tests` checks the current implementation at the real delay.
