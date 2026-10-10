pub mod citem;
pub mod init;
pub mod module;
mod monitoring_task;
mod tables;
#[cfg(test)]
mod tests;

// Re-export from bitcoin-common for convenience
use bfte_consensus_core::ver::{ConsensusVersionMajor, ConsensusVersionMinor};
pub use bfte_module_bitcoin_common::{BitcoinBlockHash, BitcoinHeight, Secp256k1PublicKey};
// Re-export from common crate for convenience
pub use bfte_module_bitcoin_onchain_common::BitcoinChainId;

pub use self::init::*;
pub use self::module::*;
const CURRENT_VERSION_MAJOR: ConsensusVersionMajor = ConsensusVersionMajor::new(0);
const CURRENT_VERSION_MINOR: ConsensusVersionMinor = ConsensusVersionMinor::new(0);

pub(crate) const LOG_TARGET: &str = "bfte::module::bitcoin-onchain";
