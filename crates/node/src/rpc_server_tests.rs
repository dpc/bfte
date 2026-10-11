use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Wake, Waker};
use std::time::Duration;

use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::{WaitNotarizedBlockRequest, WaitNotarizedBlockResponse};
use bfte_consensus_core::peer::{PeerIdx, PeerSeckey};
use bfte_consensus_core::signed::{Notarized, Signable as _};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;

use crate::rpc_server::RpcServer;

/// A single-member committee can certify both a proposal and a later timeout.
struct Fixture {
    /// Real consensus state used by the RPC waiting loop.
    consensus: Consensus,
    /// Authenticated initial committee.
    params: ConsensusParams,
    /// Committee member signing the test certificates.
    key: PeerSeckey,
}

impl Fixture {
    async fn new() -> Self {
        let key = PeerSeckey::generate();
        let params = ConsensusParams {
            prev_mid_block: None,
            peers: vec![key.pubkey()].into(),
            consensus_params_format_version: ConsensusParams::FORMAT_VERSION,
            init_core_module_cons_version: ConsensusVersion::new(1, 0),
            timestamp: Timestamp::ZERO,
            schedule_round: BlockRound::ZERO,
            apply_round: BlockRound::ZERO,
        };
        let consensus = Consensus::init(
            &params,
            Database::new_in_memory().await.unwrap().into(),
            None,
        )
        .await
        .unwrap();
        Self {
            consensus,
            params,
            key,
        }
    }

    async fn proposal(&self) -> BlockHeader {
        let (round, params) = self.consensus.get_current_round_and_params().await;
        BlockHeader::builder()
            .consensus_params(&params)
            .round(round)
            .payload(&BlockPayloadRaw::empty())
            .timestamp(Timestamp::ZERO)
            .maybe_prev(self.consensus.get_prev_notarized_block(round).await)
            .build()
    }

    async fn deliver(&self, block: BlockHeader) {
        self.consensus
            .process_notarized_block_response(
                PeerIdx::MIN,
                WaitNotarizedBlockResponse {
                    block: Notarized::new(block, [(PeerIdx::MIN, block.sign_with(self.key))]),
                    payload: BlockPayloadRaw::empty(),
                },
            )
            .await
            .unwrap();
    }
}

/// Record actual notification rather than merely polling a satisfiable getter.
#[derive(Default)]
struct WakeFlag {
    /// Whether a registered wait was woken since the last poll.
    notified: AtomicBool,
}

impl Wake for WakeFlag {
    fn wake(self: Arc<Self>) {
        self.notified.store(true, Ordering::SeqCst);
    }
}

/// A late non-dummy certificate must wake the same pending RPC even when the
/// round/timeout watch does not change. Exercise the handler's waiting logic,
/// excluding only transport decoding and response encoding.
#[tokio::test(flavor = "multi_thread")]
async fn late_notarization_wakes_pending_rpc_without_round_change() {
    let fixture = Fixture::new().await;
    let parent = fixture.proposal().await;
    fixture.deliver(parent).await;
    let delayed = fixture.proposal().await;
    assert_eq!(delayed.round, BlockRound::new(1));
    fixture
        .deliver(BlockHeader::new_dummy(delayed.round, &fixture.params))
        .await;

    let mut rounds = fixture.consensus.current_round_with_timeout_rx();
    let unchanged = *rounds.borrow_and_update();
    assert_eq!(unchanged, (BlockRound::new(2), false));
    let request = WaitNotarizedBlockRequest {
        min_notarized_round: delayed.round,
        cur_round: unchanged.0,
    };
    let mut response = pin!(RpcServer::wait_notarized_block(&fixture.consensus, request));
    let flag = Arc::new(WakeFlag::default());
    let waker = Waker::from(flag.clone());
    // Database reads complete synchronously; Pending establishes that the
    // handler queried None and registered its watch waits.
    assert!(
        response
            .as_mut()
            .poll(&mut Context::from_waker(&waker))
            .is_pending()
    );
    flag.notified.store(false, Ordering::SeqCst);

    fixture.deliver(delayed).await;
    assert_eq!(*rounds.borrow(), unchanged);
    assert!(!rounds.has_changed().unwrap());
    assert!(flag.notified.load(Ordering::SeqCst));
    let response = tokio::time::timeout(Duration::from_secs(1), response)
        .await
        .expect("pending RPC must finish without a retry")
        .unwrap();
    assert_eq!(response.block.inner, delayed);

    let immediate = tokio::time::timeout(
        Duration::from_secs(1),
        RpcServer::wait_notarized_block(&fixture.consensus, request),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(immediate.block.inner, delayed);
}

/// Preserve both ordinary dummy advancement and the initial minimum-round gate.
#[tokio::test(flavor = "multi_thread")]
async fn dummy_advancement_wakes_rpc_and_preserves_initial_round_gate() {
    let fixture = Fixture::new().await;
    let dummy = BlockHeader::new_dummy(BlockRound::ZERO, &fixture.params);
    fixture.deliver(dummy).await;
    let request = WaitNotarizedBlockRequest {
        min_notarized_round: BlockRound::new(2),
        cur_round: BlockRound::ZERO,
    };
    assert!(
        fixture
            .consensus
            .get_notarized_block_resp(request)
            .await
            .is_some()
    );
    let mut response = pin!(RpcServer::wait_notarized_block(&fixture.consensus, request));
    let flag = Arc::new(WakeFlag::default());
    let waker = Waker::from(flag.clone());
    assert!(
        response
            .as_mut()
            .poll(&mut Context::from_waker(&waker))
            .is_pending()
    );
    flag.notified.store(false, Ordering::SeqCst);

    fixture
        .deliver(BlockHeader::new_dummy(BlockRound::new(1), &fixture.params))
        .await;
    assert!(flag.notified.load(Ordering::SeqCst));
    let response = tokio::time::timeout(Duration::from_secs(1), response)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(response.block.inner, dummy);
}

/// With the initial gate already open, a dummy certificate still wakes the
/// predicate loop through normal round/vote updates.
#[tokio::test(flavor = "multi_thread")]
async fn current_round_dummy_wakes_pending_rpc() {
    let fixture = Fixture::new().await;
    let request = WaitNotarizedBlockRequest {
        min_notarized_round: BlockRound::ZERO,
        cur_round: BlockRound::ZERO,
    };
    let mut response = pin!(RpcServer::wait_notarized_block(&fixture.consensus, request));
    let flag = Arc::new(WakeFlag::default());
    let waker = Waker::from(flag.clone());
    assert!(
        response
            .as_mut()
            .poll(&mut Context::from_waker(&waker))
            .is_pending()
    );
    flag.notified.store(false, Ordering::SeqCst);
    let dummy = BlockHeader::new_dummy(BlockRound::ZERO, &fixture.params);
    fixture.deliver(dummy).await;
    assert!(flag.notified.load(Ordering::SeqCst));
    let response = tokio::time::timeout(Duration::from_secs(1), response)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(response.block.inner, dummy);
}
