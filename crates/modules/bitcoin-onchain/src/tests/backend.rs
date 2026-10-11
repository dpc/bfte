use bfte_module_bitcoin_bitcoind::IBitcoinBackend;
use bfte_util_error::{Whatever, WhateverResult};

use super::*;
use crate::BitcoinBlockHash;

/// A replaceable backend whose identity may also change without replacement.
struct Backend {
    /// None makes the identity RPC fail.
    genesis: Mutex<Option<BitcoinBlockHash>>,
    /// Current observation, independent of the claimed identity.
    tip: Mutex<BlockHeightHash>,
    /// Ordered RPC requests; None denotes the current-height request.
    requests: Mutex<Vec<Option<BitcoinHeight>>>,
}

impl Backend {
    fn new(network: bitcoin::Network) -> Arc<Self> {
        Arc::new(Self {
            genesis: Mutex::new(Some(genesis(network))),
            tip: Mutex::new(tip(10, 1)),
            requests: Mutex::new(Vec::new()),
        })
    }
}

#[async_trait::async_trait]
impl IBitcoinBackend for Backend {
    async fn get_block_count(&self) -> WhateverResult<BitcoinHeight> {
        self.requests.lock().unwrap().push(None);
        Ok(self.tip.lock().unwrap().height)
    }

    async fn get_block_hash(&self, height: BitcoinHeight) -> WhateverResult<BitcoinBlockHash> {
        self.requests.lock().unwrap().push(Some(height));
        if height == BitcoinHeight::from(0) {
            self.genesis
                .lock()
                .unwrap()
                .ok_or_else(|| Whatever::without_source("identity RPC unavailable"))
        } else {
            let tip = self.tip.lock().unwrap();
            assert_eq!(height, tip.height);
            Ok(tip.hash)
        }
    }
}

fn genesis(network: bitcoin::Network) -> BitcoinBlockHash {
    bitcoin::blockdata::constants::genesis_block(network)
        .block_hash()
        .into()
}

/// Exercise the same fetch/admission path as the monitor, using its current
/// backend.
async fn observe(module: &BitcoinOnchainModule) {
    let backend = module.bitcoind.read().unwrap().clone();
    let result = BitcoinOnchainModule::get_current_block_info(module.chain_id, &backend).await;
    module.record_backend_result(result).await;
}

impl TestSetup {
    /// Read the durable pending observation and verify its published
    /// counterpart.
    async fn pending(&self) -> Option<BlockHeightHash> {
        let pending = self
            .module
            .db
            .read_with_expect(|dbtx| {
                Ok(dbtx
                    .open_table(&tables::pending_block_proposal::TABLE)?
                    .get(&())?
                    .map(|entry| entry.value()))
            })
            .await;
        assert_eq!(self.proposals(), pending.into_iter().collect::<Vec<_>>());
        pending
    }
}

#[tokio::test]
async fn standard_networks_check_identity_before_tip() {
    for (chain, network) in [
        (BitcoinChainId::Mainnet, bitcoin::Network::Bitcoin),
        (BitcoinChainId::Testnet4, bitcoin::Network::Testnet4),
        (BitcoinChainId::Regtest, bitcoin::Network::Regtest),
    ] {
        let backend = Backend::new(network);
        let client: Arc<dyn IBitcoinBackend + Send + Sync> = backend.clone();
        assert_eq!(
            BitcoinOnchainModule::get_current_block_info(chain, &client)
                .await
                .unwrap(),
            tip(10, 1)
        );
        assert_eq!(
            *backend.requests.lock().unwrap(),
            vec![Some(0.into()), None, Some(10.into())]
        );

        *backend.genesis.lock().unwrap() =
            Some(bitcoin::BlockHash::from_byte_array([42; 32]).into());
        backend.requests.lock().unwrap().clear();
        let error = BitcoinOnchainModule::get_current_block_info(chain, &client)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("Backend genesis mismatch"));
        assert_eq!(*backend.requests.lock().unwrap(), vec![Some(0.into())]);

        *backend.genesis.lock().unwrap() = None;
        backend.requests.lock().unwrap().clear();
        let error = BitcoinOnchainModule::get_current_block_info(chain, &client)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("backend genesis"));
        assert_eq!(*backend.requests.lock().unwrap(), vec![Some(0.into())]);
    }
}

#[tokio::test]
async fn unpinned_networks_leave_identity_to_operator() {
    for chain in [BitcoinChainId::Signet4, BitcoinChainId::Mutinynet] {
        let backend = Backend::new(bitcoin::Network::Bitcoin);
        *backend.genesis.lock().unwrap() = None;
        let client: Arc<dyn IBitcoinBackend + Send + Sync> = backend.clone();
        assert_eq!(
            BitcoinOnchainModule::get_current_block_info(chain, &client)
                .await
                .unwrap(),
            tip(10, 1)
        );
        assert_eq!(
            *backend.requests.lock().unwrap(),
            vec![None, Some(10.into())]
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn identity_failures_never_admit_new_observations() {
    let setup = TestSetup::new().await;
    let module = &setup.module;
    let backend = Backend::new(bitcoin::Network::Bitcoin);
    *module.bitcoind.write().unwrap() = backend.clone();
    observe(module).await;
    assert_eq!(*module.latest_block_state.lock().unwrap(), None);
    assert!(
        module
            .last_fetch_result
            .read()
            .unwrap()
            .contains("genesis mismatch")
    );
    assert_eq!(setup.pending().await, None);

    *backend.genesis.lock().unwrap() = Some(genesis(bitcoin::Network::Regtest));
    observe(module).await;
    assert_eq!(setup.pending().await, Some(tip(10, 1)));

    // The same client/endpoint must not cache a successful identity check.
    *backend.genesis.lock().unwrap() = Some(genesis(bitcoin::Network::Testnet4));
    *backend.tip.lock().unwrap() = tip(20, 2);
    observe(module).await;
    assert_eq!(setup.pending().await, Some(tip(10, 1)));
    assert_eq!(*module.latest_block_state.lock().unwrap(), Some(tip(10, 1)));

    *backend.genesis.lock().unwrap() = None;
    observe(module).await;
    assert!(
        module
            .last_fetch_result
            .read()
            .unwrap()
            .contains("backend genesis")
    );
    assert_eq!(setup.pending().await, Some(tip(10, 1)));

    // A newly installed client follows the same checks as the initial one.
    let replacement = Backend::new(bitcoin::Network::Bitcoin);
    *replacement.tip.lock().unwrap() = tip(30, 3);
    *module.bitcoind.write().unwrap() = replacement.clone();
    observe(module).await;
    assert_eq!(setup.pending().await, Some(tip(10, 1)));

    let reloaded = BitcoinOnchainModule::new(
        module.version,
        ModuleDatabase::new(ModuleId::new(1), setup.db.clone()),
        module.peer_pubkey,
        Arc::new(RwLock::new(replacement.clone())),
        module.chain_id,
    )
    .await;
    reloaded.blockchain_task.lock().unwrap().take();
    *reloaded.bitcoind.write().unwrap() = replacement;
    observe(&reloaded).await;
    assert!(
        reloaded
            .last_fetch_result
            .read()
            .unwrap()
            .contains("genesis mismatch")
    );
    assert_eq!(*reloaded.latest_block_state.lock().unwrap(), None);
    assert_eq!(setup.pending().await, Some(tip(10, 1)));
}

#[tokio::test(flavor = "multi_thread")]
async fn checked_current_tips_can_skip_repeat_replace_and_decrease() {
    let setup = TestSetup::new().await;
    let backend = Backend::new(bitcoin::Network::Regtest);
    *setup.module.bitcoind.write().unwrap() = backend.clone();
    for current in [tip(10, 1), tip(100, 2), tip(100, 2), tip(100, 3), tip(5, 4)] {
        *backend.tip.lock().unwrap() = current;
        observe(&setup.module).await;
        assert_eq!(setup.pending().await, Some(current));
        assert_eq!(
            *setup.module.latest_block_state.lock().unwrap(),
            Some(current)
        );
    }
}
