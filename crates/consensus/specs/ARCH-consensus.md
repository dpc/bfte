# ARCH-consensus: Consensus state and its runtime driver

`Consensus` owns core protocol state and the operations that process votes,
proposals, notarized blocks, and finality updates. The
[node boundary](../../../specs/ARCH-bfte.md) owns peer communication,
request retries, proposal construction, signing, and round task scheduling.
The consensus crate does not open network connections or invoke application
modules.

## State and notifications

The handle wraps a shared `bfte-db` database. Its transition methods read and
write consensus tables inside database transactions. Watch channels expose
round, proposal, vote, and finality updates to runtime callers; local timeout
configuration and timestamp tracking also live on the handle. This is a
stateful API, not a pure event-to-state function.

`consensus-core` provides the shared representations used by both the
transition layer and its callers. The node delivers RPC responses and locally
produced signed messages through consensus processing methods, rather than
letting the transport directly manipulate protocol tables.

## Application seam

Notarization and finality are distinct. Core consensus activates a finality
certificate only after its anchored, parent-linked history and payloads are
available locally. The node exposes only that activated prefix to the
[application](../../node-app/specs/ARCH-application-modules.md).
Application interpretation and module effects remain outside core vote
processing. Payload bytes are opaque to consensus: malformed CItem envelopes
remain valid opaque history and are durably rejected without effects at the
application boundary, rather than introducing a new consensus validity rule.

Consensus parameters are indexed by round. The application can schedule
parameter changes through consensus-control effects, while the core and
round driver consult the parameters for the relevant round. This separation
connects agreed configuration changes to protocol execution without moving
module lifecycle into the consensus crate. Application completion also mirrors
its durable processed frontier into consensus in the same transaction. Core
uses that frontier and the existing minimum activation delay to bound which
round committees it can authenticate; synchronization retains historical
certificate bridges rather than trusting an arbitrary latest committee.

The [crate README](../README.md) explains protocol terminology and design
intent. This record describes ownership and interfaces only; it does not
establish equivalence to Simplex or guarantees about adversarial execution,
finality, or restart behavior.
