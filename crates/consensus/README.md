# Core BFTE consensus logic (Simplex BFT implementation)

Notably this implementation is deterministic, and side-effect free. The higher level code is expected to implement p2p
communication querrying other consensus peers for information, that is then passed to be handled by this crate.

See [`tables`] module for an overview of the data model it uses.


BFTE implements a refolmulation of the original Simplex protocol.
It is (should be) functionally the same, but is just slightly
differently specified and implemented.

For more detailed information about it, see:

* <https://simplex.blog/>
* <https://eprint.iacr.org/2023/463.pdf>
* <https://github.com/ava-labs/Simplex>
* <https://github.com/ava-labs/Simplex/issues/152>
* <https://github.com/ava-labs/Simplex/issues/150#issuecomment-2830906793>

The terminology has been changed slightly, to make it easier
to understand. Notably "dummies" are not called "dummy blocks",
as it's just confusing, and they are not part of the blockchain
anyway.

The communication pattern was reversed from "broadcasting" messages
("push"-based communication) to peers requesting
updates from other peers ("pull"-based communication).
This makes the implementation simpler, as each peer only needs to
track what they themselves are missing (which they naturally do),
instead of what they already delivered to other peers.

Unlike in other consensus implementations the author studied
before starting this implementation, incoming events are not stored
in a write-ahead log, and the state of the consensus is maintained
and persisted at all times in a database (key-value store).

## Overview

Peers are trying to agree on a blockchain, consisting of blocks,
each extending and committing to the previous one.

Consensus happens in rounds. Every round can, and typically should,
produce a single block extending the current blockchain.


Every round has a single random-like but deterministic leader peer,
which is the only peer allowed to propose the block. Other peers can
vote to approve it.

A round might produce a "block", or a "dummy". Dummies are
basically empty non-blocks and not included into the blockchain,
but they do advance the round number.

A block that gathered `threshold` amount of votes, is considered
"notarized".

#### Round sequence

Each round peer makes two requests (blocking, retrying) to all other peers:

* request for votes/proposal for the current round
* request for new notarized blocks (higher round than one they already have),
  or a notarized dummy for the current round

At the same time peer starts a round timeout.

A proposal/vote is a block signed by the peer. Round leader can propose a block,
other peers can sign the same block that leader proposed.

If a peer is a leader, it will immediately produce a block proposal at the start of
the round. Correct leader's proposal is valid and extending their current valid
view of the blockchain.

A correct peer will vote only on a first proposal from the leader, and only if
it extends it's current view of the blockchain.

The peer will abandon its current already notarized view of the blockchain,
*only* if it sees a notarized block/blockchain with a round higher than the
one it already has, as it means other peers have already abandoned it too.

*Switching to a notarized block might revert an already notarized block to a dummy,
but by definition there can never be two alternative non-dummy notarized blocks
at the same round. (Assuming number of correct peers.)*

*Since notarized blocks are abandoned only for higher round notarized blocks,
and higher round notarized blocks could only be produced by proposing blocks
that extending notarized views of at least `threshold` peers, it is evident
that the algorithm is always making progress and peers converge on a common
shared view.*

If a peer is unable to collect a notarization for the proposal before timeout
passes, they vote dummy. Once a peer collects a notarized block or a notarized
dummy, they consider the round finished and move to the next one.

At all times (even between rounds) a peer queries other peers for finality
evidence. A finality vote attests to **exactly one round**, not every preceding
round or the sender's latest notarization. Local finality authorization and
dummy-vote publication exclude one another durably, including after restart.
A quorum from that round's committee produces a certificate. The certificate
remains pending until its non-dummy block and connected history/payloads are
available. Only that activated prefix is exposed to the application, and it
cannot subsequently be replaced.

Evidence is pulled in bounded batches. Separate vote and certificate cursors
allow a server to discover an older certificate after publishing a newer vote.
Activated finality permits pruning duplicate vote/timeout collection records
and local decisions; its persisted boundary forbids new signing in those old
rounds. Complete finality certificates, notarization signatures, parent-linked
history and payloads remain available for catch-up. All complete finality
certificates are currently retained, including bridges across committee changes;
this is not constant-space history storage.

Pending history recovery starts from the earliest authenticated finality
certificate's **round**, not the tentative tip. The source returns that round's
QC/header/payload, then serves each missing parent by hash. The receiver verifies
each round's committee, signatures, content and parent link before retaining it.
Only an entire suffix connected to the activated anchor can replace tentative
history, in one transaction that rechecks the anchor, finality proof and pins.
Interrupted or invalid fetches do not change canonical history. Abandoned
certified headers/QCs and payloads remain retrievable by hash, including after
restart; the round index also preserves abandoned certified targets.

The node serializes ancestry recovery across peer tasks. One transient stage
holds at most 32 responses, derived from the existing authenticated application
horizon, not an additional ahead-of-frontier restriction. Each response uses the
RPC library's existing 1,000,000-byte frame limit and a node-owned 2,000,000-byte
decoder allocation-claim limit. The pinned library's default typed decoder
incorrectly allowed 4 GiB claims; node RPCs now bypass it using the same wire
encoding with the tighter budget. Outgoing typed messages are size-checked
before allocating the encode buffer. A stage holds at most 32 bounded responses,
plus temporary decode/transport overhead. A per-request 30-second deadline releases stalled
peer work; failures discard the stage and let other peers retry. The source of
an installed target retains its whole ancestry. Recovery assumes such a source
is reachable and individual requests complete within this deadline. Finality
evidence has both a 64-record combined limit and byte-aware pagination below
the frame limit, preserving certificate/vote cursor order even for large committees.
Pending unauthenticated votes/proofs are rejected by the existing round horizon.
There is deliberately no total bound on certified archives or bridge proofs.

Application consumption uses one activated-history API returning a block and
payload from the same snapshot, rather than combining an arbitrary notarized
getter with a separately observed finality scalar. Recovery requires a
compatible version-2 history source in the same federation. It cannot
migrate version-1 databases or signatures.

The application mirrors its completed-effects frontier transactionally into
core consensus. Given frontier `a` (all rounds before `a` processed), committee
extrapolation is accepted only for `R < a + 32`, using the existing minimum
membership-activation delay. Catch-up retrieves in-horizon certificates and
history, processes their finalized prefix, then retries with the enlarged
horizon. A later certificate is not a substitute for unauthenticated membership
history. Missing bridge evidence fails closed; no general reconfiguration or
liveness proof is claimed. This also intentionally defers far-ahead evidence
that the old code accepted by unchecked committee extrapolation.

Consensus major version 2 requires database version 2 and transport ALPN
`bfte-p2p-v2`. Start a fresh federation. Version 2 supports neither older
databases nor mixed versions. Changing the database version cannot repair
divergent application state or authenticate old signatures.

Peers sign headers under `blk2` for proposals, ordinary votes, and dummy votes.
They use `fin2` for exact-round finality votes. Both domains bind the federation
ID, which is the hash of the canonical round-zero parameters. The signing
context adds no separate commitment to the current committee. The federation
keeps its ID when membership changes. Peers verify signatures against the
committee authorized for the signed round.

A new database with identical initial parameters has the same federation ID.
Preserve voting state across restarts. Resetting with the same parameters and
keys risks conflicting signatures. For independent runs, use fresh keys or
distinct initial commitments. The initialization timestamp alone does not
guarantee uniqueness.

## Improvements

BFTE implements some improvements to Simplex consensus.

Application votes can change the committee. Each block schedules its final
membership snapshot with a minimum delay based on the active committee size.
To preserve block order, a later change waits until at least one round after
the preceding change if the minimum delay would let it take effect sooner.
Verifiers must still authenticate the relevant application history before
using that schedule.

Round timeouts intentionally apply exponential finality-lag backpressure:
`lag = max(0, current_round - finality_boundary - committee_size)`, and
`timeout = base_timeout * 2^min(lag, 32)`. This gives peers more wall-clock time
to synchronize before reaching rounds affected by delayed membership changes.
It slows timeout-driven dummy advances; successful notarizations still advance
immediately. Preserve this distinction: replacing it with an unconditional
delay would slow healthy consensus, while removing it would let missing-history
peers race toward committee transitions. Timeout arithmetic is pacing, not
proof of a committee or finalized history. The existing application-ack round
wait remains separate; certificate catch-up does not depend on producing a new
round. If dummy rounds or unfinalized blocks exhaust the horizon, the
federation can stall indefinitely if peers cannot assemble or retrieve an
in-range finality certificate that advances the processed frontier. Restoring
connectivity and having pending work are not enough to bridge that gap.

Starting a round does not arm an idle peer's timer. A proposal, a dummy vote
from the leader, or more than f dummy votes can arm it. Local demand that
would trigger a leader proposal also arms the timer: eligible module items
or transactions, a pending parameter change, or a round ahead of the local
notarized boundary after a dummy. When f is positive, one nonleader with
work may fail to wake idle peers.
