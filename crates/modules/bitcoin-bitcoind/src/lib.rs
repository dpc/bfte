use std::sync::Arc;

use async_trait::async_trait;
use bfte_module_bitcoin_common::{BitcoinBlockHash, BitcoinHeight};
use bfte_util_error::{Whatever, WhateverResult};
use bitcoincore_rpc::{Auth, Client, RpcApi};
use snafu::ResultExt as _;

/// Trait for querying Bitcoin blockchain information
#[async_trait]
pub trait IBitcoinBackend {
    /// Observe the tip's zero-based height (genesis = 0) and hash together.
    async fn get_tip(&self) -> WhateverResult<(BitcoinHeight, BitcoinBlockHash)>;

    /// Get the block hash at a specific height
    async fn get_block_hash(&self, height: BitcoinHeight) -> WhateverResult<BitcoinBlockHash>;
}

/// Configuration for connecting to Bitcoin Core RPC
#[derive(Debug, Clone)]
pub struct BitcoindConfig {
    pub url: String,
    pub auth: BitcoindAuth,
}

#[derive(Debug, Clone)]
pub enum BitcoindAuth {
    UserPass { username: String, password: String },
    CookieFile { file: String },
    None,
}

/// Real implementation of Bitcoind trait using bitcoincore-rpc
pub struct BitcoindBackend {
    client: Arc<Client>,
}

impl BitcoindBackend {
    pub fn new(config: BitcoindConfig) -> WhateverResult<Self> {
        let auth = match config.auth {
            BitcoindAuth::UserPass { username, password } => Auth::UserPass(username, password),
            BitcoindAuth::CookieFile { file } => Auth::CookieFile(file.into()),
            BitcoindAuth::None => Auth::None,
        };

        let client =
            Client::new(&config.url, auth).whatever_context("Failed to create bitcoind client")?;

        Ok(Self {
            client: Arc::new(client),
        })
    }
}

#[async_trait]
impl IBitcoinBackend for BitcoindBackend {
    async fn get_tip(&self) -> WhateverResult<(BitcoinHeight, BitcoinBlockHash)> {
        let client = self.client.clone();
        #[derive(serde::Deserialize)]
        struct Tip {
            /// Zero-based height, range checked by Serde.
            blocks: u32,
            /// Active chain tip at that height.
            bestblockhash: bitcoincore_rpc::bitcoin::BlockHash,
        }

        let tip: Tip = tokio::task::spawn_blocking(move || client.call("getblockchaininfo", &[]))
            .await
            .whatever_context("Tokio task join failed")?
            .whatever_context("RPC getblockchaininfo failed")?;

        Ok((tip.blocks.into(), tip.bestblockhash.into()))
    }

    async fn get_block_hash(&self, height: BitcoinHeight) -> WhateverResult<BitcoinBlockHash> {
        let client = self.client.clone();
        let height_u64 = u32::from(height) as u64;
        let hash = tokio::task::spawn_blocking(move || client.get_block_hash(height_u64))
            .await
            .whatever_context("Tokio task join failed")?
            .whatever_context("RPC get_block_hash failed")?;

        Ok(BitcoinBlockHash::from(hash))
    }
}

/// Stub implementation of Bitcoind trait for testing/development
pub struct StubBitcoinBackend;

#[async_trait]
impl IBitcoinBackend for StubBitcoinBackend {
    async fn get_tip(&self) -> WhateverResult<(BitcoinHeight, BitcoinBlockHash)> {
        Err(Whatever::without_source(
            "No real Bitcoin Core connection configured",
        ))
    }

    async fn get_block_hash(&self, _height: BitcoinHeight) -> WhateverResult<BitcoinBlockHash> {
        Err(Whatever::without_source(
            "No real Bitcoin Core connection configured",
        ))
    }
}
