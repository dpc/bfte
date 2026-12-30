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

When the leader polls, it takes the first eligible module snapshot that is
ready (modules in ID order, then watch updates) before appending queued
transactions.
Transactions need not wait for modules or for the application to acknowledge
finality, but sustained module work can defer them. Within a snapshot, the
leader scans items in order and skips any that do not fit. The leader guarantees
neither strict FIFO order nor bounded latency. A snapshot with no items that fit
waits for changes without blocking proposals from other modules. The existing
empty-block triggers for finality and scheduled parameter changes still apply.

The proposal payload budget reserves the largest supported 255-peer certificate,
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

Whole-item packing is local policy. Before voting, consensus enforces the
payload byte limit on new local and peer proposals without decoding items.
RPC framing and certified-history acceptance are unchanged. Oversized history
already on disk can still exceed the RPC frame.
