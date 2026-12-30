# bfte-db

Database abstraction layer providing transactional key-value storage for BFTE.

## Overview

This crate provides a high-level interface over the `redb-bincode` database, offering type-safe, transactional key-value storage with automatic serialization. It serves as the foundation for all persistent state in BFTE.

## Architecture

### Database Transaction Context

The crate provides transaction contexts that wrap database operations:
- **ReadTransaction** - for read-only database access
- **WriteTransactionCtx** - for transactional updates
  - `on_commit` hooks run synchronously after a successful commit, in commit
    order under a database-wide lock. Keep them brief, nonblocking, and
    nonpanicking. Never write to the same database or wait for such a write
    from a hook, even indirectly. Signal follow-up work without waiting, or
    write after the enclosing write call returns.
- **Error Handling** - comprehensive error types and recovery

### Table Management
Use `def_table!` to define a table by name, key type, and value type.

```rust
use bfte_util_db::def_table;

def_table! {
    /// Table documentation
    table_name: u64 => String
}
```
