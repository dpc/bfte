use std::path::PathBuf;

use bfte_consensus_core::peer::PeerPubkey;
use bfte_invite::Invite;
use bfte_util_bind_addr::BindAddr;
use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
pub(crate) struct Opts {
    /// Persist data in an on-disk database, inside this directory
    #[arg(long, env = "BFTE_DATA_DIR", global = true)]
    pub data_dir: Option<PathBuf>,

    /// Use ephemeral in-memory database (overrides data_dir)
    #[arg(long, env = "BFTE_EPHEMERAL", global = true)]
    pub ephemeral: bool,

    /// Force UI password (will be persisted as the new UI password)
    #[arg(long, env = "BFTE_FORCE_UI_PASSWORD", global = true)]
    pub force_ui_password: Option<String>,

    /// Bind the plain-HTTP UI backend (TCP address or Unix socket path).
    ///
    /// Remote browser access requires operator-managed HTTPS termination
    /// (e.g. nginx); BFTE does not manage TLS.
    #[arg(
        long,
        env = "BFTE_BIND_UI",
        default_value = "[::1]:6910",
        global = true
    )]
    pub bind_ui: BindAddr,

    /// Path to a file containing peer secret key
    #[arg(long, env = "BFTE_SECRET_PATH", global = true)]
    pub secret_path: Option<PathBuf>,

    #[arg(long, env = "BFTE_SECRET_UI_UNLOCK", global = true)]
    pub secret_ui_unlock: bool,

    /// Enable public mode - allows direct IP connections (exposes your IP
    /// address). By default, bfte uses relay-only mode for privacy.
    #[arg(long, env = "BFTE_PUBLIC", global = true)]
    pub public: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Commands {
    /// Generate peer secret key (identity)
    GenSecret,
    /// Initialize new consensus
    Init {
        /// Immediately run the consensus after initializing it
        #[arg(long)]
        run: bool,

        #[arg(long = "extra-peer")]
        /// Addition peers to initialize the consensus in participation with
        ///
        /// Other peers here will need to `join` the consensus, but will
        /// voting peers from the beginning.
        extra_peers: Vec<PeerPubkey>,
    },
    /// Join existing consensus
    Join {
        /// Immediately run the consensus
        #[arg(long)]
        run: bool,

        #[arg(long)]
        invite: Invite,
    },
    /// Run as a peer in an already initialized consensus
    Run,
}
