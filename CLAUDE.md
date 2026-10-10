# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

This project uses the Linked Specs convention; consult the `linked-specs`
skill before working with specs or governed code.

## Common Development Commands

### Build and Test

- `just check -q` - Run cargo check on workspace (prefer it for checking if things compile)
- `just build -q` - Build entire workspace
- `just test` - Run all tests (builds first)
- `just final-check` - Run lint + clippy + test (full validation)

### Code Quality

- `just format` - Format Rust and Nix code (ALWAYS run after major changes)
- `just lint` - Run git pre-commit hooks
- `just clippy` - Run clippy with deny warnings
- `just clippy-fix` - Auto-fix clippy issues

### CLI Commands

The main binary (`bfte`) supports:

- `gen-secret` - Generate peer secret key (outputs mnemonic to stdout)
- `init [--extra-peer ...]` - Initialize new consensus
- `join --invite <INVITE>` - Join existing consensus
- `run` - Run as peer in initialized consensus

Global options:

- `--data-dir` - Database directory (env: `BFTE_DATA_DIR`)
- `--ephemeral` - Use in-memory database (env: `BFTE_EPHEMERAL`)
- `--bind-ui` - UI bind address (env: `BFTE_BIND_UI`, default: `[::1]:6910`)
- `--secret-path` - Path to peer secret (env: `BFTE_SECRET_PATH`)

## Architecture Overview

**BFTE** is a Byzantine Fault Tolerant consensus engine implementing a modular architecture where consensus is the central primitive. Everything (peer management, configuration changes, module additions) goes through consensus.

### Crate Structure

#### Core Consensus

- `crates/consensus/` - Simplex BFT algorithm (deterministic, side-effect-free)
- `crates/consensus-core/` - Shared types: blocks, peers, versions, votes, signatures
- `crates/consensus-tests/` - Integration tests for consensus algorithm

#### Node Infrastructure

- `crates/node/` - Main node orchestrating consensus, P2P, and modules
- `crates/node-app/` - Application layer processing consensus items
- `crates/node-core/` - Shared types for node infrastructure
- `crates/node-shared-modules/` - Module initialization for built-in modules

#### Module System

- `crates/module/` - Module interface (`IModule` trait) and effect system
- `crates/modules/consensus-ctrl/` - Core consensus control (peer/module management)
- `crates/modules/meta/` - Key-value consensus on federation metadata
- `crates/modules/accounting/` - Federation accounting
- `crates/modules/bitcoin-*/` - Bitcoin-related modules

#### Web UI

- `crates/node-ui/` - Core UI API abstractions
- `crates/node-ui-axum/` - Axum web UI with Maud templating, Alpine.js, Alpine AJAX, PicoCSS

#### Database

- `crates/db/` - Wrapper around `redb-bincode` key-value store
- `crates/util-db/` - Table definitions and schema utilities (`def_table!` macro)

#### Utilities

- `crates/derive-secret/` - Deterministic hierarchical secret derivation
- `crates/invite/` - Federation invitation system (BASE32-DNSCURVE + CBOR)
- `crates/util-*/` - Various utility crates

### Key Dependencies

- **tokio** - Async runtime
- **iroh** (v0.90.0) - IPFS-based P2P networking
- **redb-bincode** - Embedded key-value database
- **axum** - Web framework
- **maud** - Type-safe HTML templating
- **ed25519-dalek** - Signature cryptography
- **snafu** - Structured error handling

### Key Source Files

- `crates/node/src/run_consensus.rs` - Consensus round loop logic
- `crates/node/src/node.rs` - Main node orchestration
- `crates/node/src/connection_pool.rs` - P2P connection management
- `crates/node/src/rpc_server.rs` - RPC server implementation
- `crates/consensus/src/consensus.rs` - Core consensus handle

### Development Patterns

#### Module Development

- Modules implement `IModule` trait with standardized lifecycle
- Use `ModuleDatabase` for isolated state management
- Produce `CItemEffect`s for inter-module communication
- Every module MUST have a `self_version` table (see CONVENTIONS.md)
- Follow effect system for all module interactions

#### Consensus Integration

- All significant changes go through consensus items
- Avoid non-consensus APIs and state
- Use pull-based communication patterns
- Maintain deterministic, side-effect-free logic in consensus layer

#### Code Conventions

- Always use standalone Rust modules (avoid inline `mod`s)
- No comments explaining individual lines/expressions
- Follow existing code style and uniformity
- Use workspace-based build with `cargo`

#### Web UI Forms

- **NEVER use String types for form input fields** - always use proper typed data
- Form structs should use domain-specific types (e.g., `PeerPubkey`, `ModuleKind`, etc.)
- Parse and validate input at the form boundary, not in handlers
- Leverage Rust's type system for compile-time safety

## Database and State Management

- Uses `redb` key-value store for all persistence
- Each module gets isolated database namespace via `ModuleDatabase`
- Consensus state maintained in database at all times
- No write-ahead logging - direct database state management
- Tables defined using `def_table!` macro from `bfte-util-db`

## Testing

- `cargo test` runs all workspace tests
- `crates/consensus-tests/` contains consensus algorithm tests
- Integration tests in individual crate `tests/` directories
- Use `just test` which builds before testing

## Networking and P2P

- Uses `iroh` for IPFS-based networking
- Custom RPC system (`iroh-dpc-rpc`) for peer communication
- Pull-based consensus communication (peers request vs broadcast)
- Federation join/invite system in `crates/invite/`
- Connection pooling with exponential backoff
