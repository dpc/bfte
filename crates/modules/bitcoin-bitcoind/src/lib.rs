use std::sync::Arc;

use async_trait::async_trait;
use bfte_module_bitcoin_common::{BitcoinBlockHash, BitcoinHeight};
use bfte_util_error::{Whatever, WhateverResult};
use bitcoincore_rpc::{Auth, Client, RpcApi};
use snafu::ResultExt as _;

/// Trait for querying Bitcoin blockchain information
#[async_trait]
pub trait Bitcoind {
    /// Get the current number of blocks, where latest block is at `count - 1`
    /// height or not all (if `0`).
    async fn get_block_count(&self) -> WhateverResult<BitcoinHeight>;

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
pub struct RealBitcoind {
    client: Arc<Client>,
}

impl RealBitcoind {
    pub fn new(config: BitcoindConfig) -> WhateverResult<Self> {
        let auth = match config.auth {
            BitcoindAuth::UserPass { username, password } => Auth::UserPass(username, password),
            BitcoindAuth::CookieFile { file } => Auth::CookieFile(file.into()),
            BitcoindAuth::None => Auth::None,
        };

        let client = Client::new(&config.url, auth)
            .whatever_context("Failed to create bitcoind client")?;

        Ok(Self {
            client: Arc::new(client),
        })
    }
}

#[async_trait]
impl Bitcoind for RealBitcoind {
    async fn get_block_count(&self) -> WhateverResult<BitcoinHeight> {
        let client = self.client.clone();
        let count = tokio::task::spawn_blocking(move || {
            client.get_block_count()
        })
        .await
        .whatever_context("Tokio task join failed")?
        .whatever_context("RPC get_block_count failed")?;

        Ok(BitcoinHeight::from(count as u32))
    }

    async fn get_block_hash(&self, height: BitcoinHeight) -> WhateverResult<BitcoinBlockHash> {
        let client = self.client.clone();
        let height_u64 = u32::from(height) as u64;
        let hash = tokio::task::spawn_blocking(move || {
            client.get_block_hash(height_u64)
        })
        .await
        .whatever_context("Tokio task join failed")?
        .whatever_context("RPC get_block_hash failed")?;

        Ok(BitcoinBlockHash::from(hash))
    }
}

/// Stub implementation of Bitcoind trait for testing/development
pub struct StubBitcoind;

#[async_trait]
impl Bitcoind for StubBitcoind {
    async fn get_block_count(&self) -> WhateverResult<BitcoinHeight> {
        Err(Whatever::without_source(
            "StubBitcoind: No real Bitcoin Core connection configured"
        ))
    }

    async fn get_block_hash(&self, _height: BitcoinHeight) -> WhateverResult<BitcoinBlockHash> {
        Err(Whatever::without_source(
            "StubBitcoind: No real Bitcoin Core connection configured"
        ))
    }
}
