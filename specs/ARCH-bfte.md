# ARCH-bfte: Node, consensus, and application boundaries

BFTE is a research project for a permissioned, modular consensus engine.
Its main separation is between core consensus state, the node that drives
network communication, and the application that interprets agreed items.
This map describes those boundaries, not a certification of protocol safety,
liveness, or crash recovery.

## Runtime and data flow

The `bfte` executable opens a database and exposes initialization, joining,
and node administration through CLI commands and the web UI. An initialized
`Node` owns the consensus handle, peer connections, RPC serving, and tasks
that request peer updates and drive consensus rounds.

[ARCH-consensus](../crates/consensus/specs/ARCH-consensus.md) describes the
stateful consensus boundary. `consensus-core` supplies shared block, vote,
peer, parameter, and consensus-item types. Core consensus does not own
network connections or application module dispatch.

The node passes blocks exposed by its finality interface to `NodeApp`.
[ARCH-application-modules](../crates/node-app/specs/ARCH-application-modules.md)
describes application dispatch, effects, and module ownership. The application
acknowledges its position back to the node; the round driver uses that position
to limit how far it runs ahead of application processing.

Consensus-control is itself an application module. Peer-set and module
configuration changes enter through consensus items; application processing
feeds scheduled consensus-parameter changes back into the core. Local
credentials, transport addresses, administration sessions, and pending work
are separate from these agreed configuration changes.

## Transport and administration

The node uses an Iroh connection pool and RPC router. Consensus communication
is pull-based: peers request proposals/votes, notarized blocks, and finality
updates. Peer-address discovery also has signed address-update gossip; the
pull-based consensus boundary does not describe every network exchange.

Invites supply bootstrap contact information, a commitment to initial
consensus parameters, and an optional block pin. Joining fetches the
corresponding data from a bootstrap peer before initializing local consensus.
This bootstrap path is separate from subsequently agreeing membership changes.

`node-ui` defines administration interfaces; `node-ui-axum` adapts them to HTTP
and renders module-provided UI content. UI requests reach node/application
interfaces rather than making the UI a second consensus implementation.

## Storage and documentation

Core consensus, node-local state, and application state share the database
provided by `bfte-db`. Module instances access prefixed table namespaces,
not separate database engines. Persistence boundaries must be reviewed in
the relevant transaction code; sharing a database alone does not establish
an end-to-end recovery guarantee.

The [project README](../README.md) retains project status and usage;
[README.design.md](../README.design.md) retains design direction.
[CONVENTIONS.md](../CONVENTIONS.md) retains engineering conventions.
These records map current component relationships without converting those
documents' aspirations or examples into behavioral contracts.
