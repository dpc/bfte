pub mod init;
pub mod module;

mod tables;

use bfte_consensus_core::module::ModuleKind;
use bfte_consensus_core::ver::{ConsensusVersionMajor, ConsensusVersionMinor};
use bfte_module::kinds;

pub use self::init::*;
pub use self::module::*;

pub const KIND: ModuleKind = kinds::MODULE_KIND_ACCOUNTING;
const CURRENT_VERSION_MAJOR: ConsensusVersionMajor = ConsensusVersionMajor::new(0);
const CURRENT_VERSION_MINOR: ConsensusVersionMinor = ConsensusVersionMinor::new(0);

pub(crate) const LOG_TARGET: &str = "bfte::module::accounting";
