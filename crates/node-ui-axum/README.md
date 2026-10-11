# bfte-node-ui-axum

Web-based administration interface for BFTE nodes using Axum, Maud, and web-client-side frameworks.

## Overview

This crate provides a simple web UI for BFTE node administration and monitoring. It offers live status monitoring, federation management, module administration, and consensus history exploration through a web interface.

For the operator-managed HTTPS boundary and remote access policy, see
[Remote UI access and TLS](../../README.md#remote-ui-access-and-tls).

## Key Features

### Live Monitoring
- **Consensus Status** - current round, finality vote, finality consensus, and node application acknowledgement update when the node publishes changes
- **Peer Information** - display of federation peers and connection status  
- **Database Status** - monitoring of storage backend (persistent vs ephemeral)
- **Performance Metrics** - consensus timing and throughput information

### Federation Management
- **Initialization** - create new federations with initial peer configuration
- **Invitation System** - generate and manage invite codes for new peers
- **Login System** - secure access with configurable password authentication

### Module Administration
- **Module Overview** - display active modules and their configurations
- **Consensus Control** - manage peer set and vote on membership changes
- **Meta Module** - key-value consensus for federation metadata
- **Module Lifecycle** - add new modules and manage versions

### Consensus Explorer
- **History Browser** - view last 1000 consensus rounds with detailed information
- **Block Analysis** - inspect block headers, payload sizes, and signatures
- **Dummy Round Tracking** - identify consensus rounds without blocks
- **Peer Signatures** - detailed view of which peers signed each round

## Technology Stack

### Frontend Technologies
- **Maud** - type-safe HTML templating for Rust
- **Alpine AJAX** - enhanced HTML form interactions
- **Alpine.js** - lightweight JavaScript framework for interactivity
- **PicoCSS** - minimal CSS framework for clean styling

### Backend Architecture
- **Axum** - async web framework with excellent performance
- **Tower** - middleware ecosystem for HTTP services
- **Server-Sent Events** - an Alpine component receives server-rendered status fragments
- **Session Management** - secure login state persistence

## Architecture

### UI password whitespace

UI credentials ignore leading and trailing Unicode whitespace as defined by
Rust's `str::trim()`. Enrollment, password changes, forced passwords, and login
all hash the trimmed UTF-8 bytes; internal whitespace remains significant.
Temporary generated tokens also use this rule, so padded token input remains
accepted. Whitespace-only input hashes like empty input; this rule does not add
password-strength validation.

Older stored hashes created from untrimmed edge-whitespace passwords are not
automatically repaired or migrated. Forced passwords override the credential
in memory only; this does not change their persistence behavior.

### Route Organization
Login destinations must begin with a single `/` and contain no raw backslashes
or control characters, and must fit a Location header. Invalid explicit GET
query and POST form destinations fail extraction before authentication or
password enrollment; only an absent destination defaults to `/ui`.
Accepted text is preserved without trimming, normalization, or further escape
decoding, including query order, duplicates, and empty queries. URL-shaped
query values and percent-encoded slashes/backslashes remain valid.

Authentication middleware retains GET path-and-query and non-GET Referer-path
extraction. If that produces an unsafe destination (such as `//host`), it
returns a bad request rather than generating an unsafe login link or silently
discarding the destination.

- **Status Routes** - consensus overview and live monitoring
- **Module Routes** - per-module administration interfaces
- **Auth Routes** - login, password management, and security
- **Explorer Routes** - consensus history and analysis tools

### Overview updates

`GET /ui/status` uses the same authentication, secret-unlock, and initialization
checks as Overview and streams non-cacheable fragments containing only the four
status values. The browser replaces that fragment, leaving navigation and other
page state intact. Peer and database information remain page-load snapshots.

The server waits on watch notifications, coalescing changes for slow consumers
without an unbounded queue. Each visible Overview holds at most one stream;
hiding the page, navigation, and component removal cancel it. A sixty-second
stream lease ensures reconnects recheck authentication and node state. The server
sends keep-alives every fifteen seconds; forty-five seconds without data aborts
the connection. Disconnects retain the last values with a visible warning and
reconnect after five seconds. Authentication or node-state redirects stop
reconnection and offer a normal Overview reload. Initial values are server-rendered,
so the page remains useful without JavaScript.
