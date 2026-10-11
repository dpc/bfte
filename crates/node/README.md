# bfte-node

The main BFTE node implementation that orchestrates consensus, networking, and application modules.

## Overview

This crate implements the complete BFTE node that runs the consensus algorithm, manages peer-to-peer communication, and coordinates with application modules. It serves as the central coordinator between all system components.

## Key Components

### Node Core
- **Consensus Integration** - drives the consensus algorithm and processes decisions
- **P2P Networking** - handles communication with other federation peers using IROH
- **Module Management** - loads and coordinates application modules
- **Database Management** - provides persistent storage for all components

### Networking Layer
- **RPC System** - custom RPC implementation over IROH for peer communication
- **Pull-based Protocol** - peers request data rather than broadcasting
- **Connection Management** - maintains connections to federation peers
- **Message Routing** - routes consensus and application messages appropriately

### Module Integration
- **Module Loading** - dynamically loads and initializes modules based on configuration
- **Effect Processing** - handles inter-module communication through effects
- **Database Isolation** - provides each module with isolated database namespaces
- **Lifecycle Management** - manages module startup, shutdown, and updates
## Local proposal size policy

Local producers select an order-preserving subset of whole consensus items.
Transactions remain indivisible, including all their inputs and outputs.
Selection never acknowledges or removes pending work: modules keep their desired
snapshots until application processing or explicit local replacement changes them.
An item that does not fit the remaining block space is deferred; an individually
unfit legacy item is skipped without deleting it.

The driver retains its existing source priority: pending transactions can trigger
a proposal first; otherwise it takes the first module with eligible work (module
ID order for ready snapshots, then watch updates). Within a snapshot, it scans in
order and skips items that do not fit. There is no strict FIFO or bounded-latency
fairness guarantee. A snapshot containing only unfit items waits for changes and
does not prevent another module from proposing. Existing empty-block triggers
for finality and scheduled parameter changes still apply.

The local payload budget reserves the largest supported 255-peer certificate,
including all signatures and the complete history response wrapper, inside the
existing 1,000,000-byte ordinary RPC frame. This deliberately leaves slightly
less space for payloads in small committees but keeps admission stable as
membership grows. Before signing, the producer checks proposal, notarized,
finalized-header, and history wire forms.

New meta values must fit their full value-bearing proposal, even when a compact
approval would currently be available. A rejected replacement does not modify
the previous pending value. Existing oversized pending values remain visible by
key and byte size on the meta module page and can be replaced using the existing
key form. A legacy value may still be approved compactly when the replicated vote
permits it. Other variable-size module submission APIs must apply the same
admission helper. There is currently no transaction submission service; the
existing pending-transaction snapshot is packed without splitting transactions.

This is a **local producer/admission policy**, not a new consensus validity rule.
Peer/core acceptance, RPC framing, and previously certified history are unchanged.
In particular, this does not repair oversized history already retained on disk or
guarantee bounded proposals from producers that have not adopted this policy.
