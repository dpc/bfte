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
    /// Pause a single in-flight identity check until released.
    pause: Mutex<Option<oneshot::Receiver<()>>>,
    /// Ordered RPC requests; None denotes the tip request.
    requests: Mutex<Vec<Option<BitcoinHeight>>>,
}

impl Backend {
    fn new(network: bitcoin::Network) -> Arc<Self> {
        Arc::new(Self {
            genesis: Mutex::new(Some(genesis(network))),
            tip: Mutex::new(tip(10, 1)),
            pause: Mutex::new(None),
            requests: Mutex::new(Vec::new()),
        })
    }
}

#[async_trait::async_trait]
impl IBitcoinBackend for Backend {
    async fn get_tip(&self) -> WhateverResult<(BitcoinHeight, BitcoinBlockHash)> {
        self.requests.lock().unwrap().push(None);
        let tip = *self.tip.lock().unwrap();
        Ok((tip.height, tip.hash))
    }

    async fn get_block_hash(&self, height: BitcoinHeight) -> WhateverResult<BitcoinBlockHash> {
        self.requests.lock().unwrap().push(Some(height));
        let pause = self.pause.lock().unwrap().take();
        if let Some(pause) = pause {
            pause.await.unwrap();
        }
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

#[tokio::test(flavor = "multi_thread")]
async fn diagnostics_display_block_ids_as_bitcoin_core_does() {
    let setup = TestSetup::new().await;
    let network = bitcoin::Network::Regtest;
    let backend = Backend::new(network);
    let genesis_tip = BlockHeightHash::new(0.into(), genesis(network));
    *backend.tip.lock().unwrap() = genesis_tip;
    *setup.module.bitcoind.write().unwrap() = backend;
    observe(&setup.module).await;
    for peer in [1, 2, 3] {
        setup.vote(peer, genesis_tip).await;
    }

    let values = setup.module.get_ui_values().await;
    let expected = "0: 0f9188f13cb7b2c71f2a335e3a4fc328bf5beb436012afca590b1a11466e2206";
    assert_eq!(values["last_fetch_result"].value, expected);
    assert_eq!(values["consensus"].value, expected);
}

/// Exercise the same fetch/admission path as the monitor, using its current
/// backend.
async fn observe(module: &BitcoinOnchainModule) {
    BitcoinOnchainModule::poll_backend(&module.handle, std::future::ready(())).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn poll_selects_backend_after_sleep() {
    let setup = TestSetup::new().await;
    let module = &setup.module;
    let old = Backend::new(bitcoin::Network::Regtest);
    *module.bitcoind.write().unwrap() = old.clone();
    let (wake, sleep) = oneshot::channel();
    let mut poll = std::pin::pin!(BitcoinOnchainModule::poll_backend(&module.handle, async {
        sleep.await.unwrap()
    }));
    assert_pending(poll.as_mut());

    let current = Backend::new(bitcoin::Network::Regtest);
    *module.bitcoind.write().unwrap() = current.clone();
    wake.send(()).unwrap();
    poll.await;
    assert!(old.requests.lock().unwrap().is_empty());
    assert_eq!(
        *current.requests.lock().unwrap(),
        vec![Some(0.into()), None]
    );
    assert_eq!(setup.pending().await, Some(tip(10, 1)));
}

#[tokio::test(flavor = "multi_thread")]
async fn replacement_discards_late_success_and_failure_but_keeps_admitted_votes() {
    let setup = TestSetup::new().await;
    let module = &setup.module;
    for fail in [false, true] {
        let old = Backend::new(bitcoin::Network::Regtest);
        *module.bitcoind.write().unwrap() = old.clone();
        observe(module).await;
        let diagnostic = module.last_fetch_result.read().unwrap().clone();
        *old.tip.lock().unwrap() = tip(20, 2);
        if fail {
            *old.genesis.lock().unwrap() = None;
        }
        let (resume, pause) = oneshot::channel();
        *old.pause.lock().unwrap() = Some(pause);
        let mut poll = std::pin::pin!(observe(module));
        assert_pending(poll.as_mut());
        assert!(old.pause.lock().unwrap().is_none());

        module.reload_bitcoind().await.unwrap();
        resume.send(()).unwrap();
        poll.await;
        assert_eq!(*module.last_fetch_result.read().unwrap(), diagnostic);
        assert_eq!(module.get_latest_block_state(), Some(tip(10, 1)));
        assert_eq!(setup.pending().await, Some(tip(10, 1)));
    }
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
            vec![Some(0.into()), None]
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
        assert_eq!(*backend.requests.lock().unwrap(), vec![None]);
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

    let agreed = tip(50, 4);
    for peer in [1, 2, 3] {
        setup.vote(peer, agreed).await;
    }
    let reloaded = BitcoinOnchainModule::new(
        module.version,
        ModuleDatabase::new(ModuleId::new(1), setup.db.clone()),
        module.peer_pubkey,
        Arc::new(RwLock::new(replacement.clone())),
        module.chain_id,
    )
    .await;
    reloaded.blockchain_task.lock().unwrap().take();
    *reloaded.bitcoind.write().unwrap() = replacement.clone();
    let proposals = reloaded.propose_citems_rx().await.unwrap();
    let snapshot = || {
        proposals
            .borrow()
            .iter()
            .map(|item| item.0.clone())
            .collect::<Vec<_>>()
    };
    let restored = snapshot();
    assert_eq!(
        restored,
        vec![setup.module.propose_citems_rx.borrow()[0].0.clone()]
    );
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
    assert_eq!(snapshot(), restored);

    *replacement.genesis.lock().unwrap() = Some(genesis(bitcoin::Network::Regtest));
    *replacement.tip.lock().unwrap() = agreed;
    observe(&reloaded).await;
    assert!(proposals.borrow().is_empty());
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
