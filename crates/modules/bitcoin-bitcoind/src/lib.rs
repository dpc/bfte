use async_trait::async_trait;
use bfte_module_bitcoin_common::{BitcoinBlockHash, BitcoinHeight};
use bfte_util_error::WhateverResult;

/// Trait for querying Bitcoin blockchain information
#[async_trait]
pub trait Bitcoind {
    /// Get the current number of blocks, where latest block is at `count - 1`
    /// height or not all (if `0`).
    async fn get_block_count(&self) -> WhateverResult<BitcoinHeight>;

    /// Get the block hash at a specific height
    async fn get_block_hash(&self, height: BitcoinHeight) -> WhateverResult<BitcoinBlockHash>;
}

/// Stub implementation of Bitcoind trait for testing/development
pub struct StubBitcoind;

#[async_trait]
impl Bitcoind for StubBitcoind {
    async fn get_block_count(&self) -> WhateverResult<BitcoinHeight> {
        todo!("Implement get_block_count")
    }

    async fn get_block_hash(&self, _height: BitcoinHeight) -> WhateverResult<BitcoinBlockHash> {
        todo!("Implement get_block_hash")
    }
}
