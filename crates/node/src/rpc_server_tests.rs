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

/// A single pull source must suffice even when two dummy rounds hid the
/// leader's ancestors and its proposal arrives before either certificate.
#[tokio::test(flavor = "multi_thread")]
async fn driver_replays_proposal_after_pulling_multiple_parents() {
    use bfte_consensus_core::msg::WaitVoteResponse;
    use bfte_consensus_core::signed::Signed;
    use tokio::task::JoinSet;

    use crate::run_consensus::RoundEvent;

    let fixture = Fixture::new().await;
    let mut prev = None;
    let chain = [0, 1, 2].map(|r| {
        let block = BlockHeader::builder()
            .consensus_params(&fixture.params)
            .round(BlockRound::new(r))
            .payload(&BlockPayloadRaw::empty())
            .timestamp(Timestamp::ZERO)
            .maybe_prev(prev)
            .build();
        prev = Some(block);
        block
    });
    for parent in &chain[..2] {
        fixture
            .deliver(BlockHeader::new_dummy(parent.round, &fixture.params))
            .await;
    }
    let key = fixture.key;
    let peer_idx = PeerIdx::MIN;
    let proposal = move |only_dummy| RoundEvent::Vote {
        peer_idx,
        peer_pubkey: key.pubkey(),
        only_dummy,
        resp: WaitVoteResponse::Proposal {
            block: Signed::new_sign(chain[2], key),
            payload: BlockPayloadRaw::empty(),
        },
    };
    let mut tasks = JoinSet::new();
    tasks.spawn(async move { proposal(false) });
    let processed = Arc::new(tokio::sync::Notify::new());
    let requested_dummy = AtomicBool::new(false);
    let mut tips = vec![];
    let driver = crate::Node::run_consensus_round_loop(
        &fixture.consensus,
        chain[2].round,
        tasks,
        |tip| {
            tips.push(tip);
            let mut pulls = JoinSet::new();
            if tip != Some(chain[1]) {
                let processed = processed.clone();
                pulls.spawn(async move {
                    if tip.is_none() {
                        processed.notified().await;
                    }
                    let block = chain[usize::from(tip.is_some())];
                    RoundEvent::Notarized {
                        peer_idx,
                        resp: WaitNotarizedBlockResponse {
                            block: Notarized::new(block, [(peer_idx, block.sign_with(key))]),
                            payload: BlockPayloadRaw::empty(),
                        },
                    }
                });
            }
            pulls
        },
        |_, _| {
            assert!(!requested_dummy.swap(true, Ordering::SeqCst));
            processed.notify_one();
            async move { proposal(true) }
        },
    );
    tokio::time::timeout(Duration::from_secs(3), driver)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(tips, [None, Some(chain[0]), Some(chain[1])]);
    assert_eq!(
        fixture
            .consensus
            .get_prev_notarized_block(BlockRound::MAX)
            .await,
        Some(chain[2])
    );
}

/// Round advancement outside the loop must wake it even with no tasks left.
#[tokio::test(flavor = "multi_thread")]
async fn driver_observes_external_advance_with_empty_or_pending_tasks() {
    for pending in [false, true] {
        let fixture = Fixture::new().await;
        let mut tasks = tokio::task::JoinSet::new();
        if pending {
            tasks.spawn(std::future::pending());
        } else {
            // Drain one mismatched dummy-only reply before waiting. Accepting
            // this otherwise valid proposal would advance the round locally.
            let block = fixture.proposal().await;
            let key = fixture.key;
            let reply = tasks.spawn(async move {
                crate::run_consensus::RoundEvent::Vote {
                    peer_idx: PeerIdx::MIN,
                    peer_pubkey: key.pubkey(),
                    only_dummy: true,
                    resp: bfte_consensus_core::msg::WaitVoteResponse::Proposal {
                        block: bfte_consensus_core::signed::Signed::new_sign(block, key),
                        payload: BlockPayloadRaw::empty(),
                    },
                }
            });
            while !reply.is_finished() {
                tokio::task::yield_now().await;
            }
        }
        let mut driver = pin!(crate::Node::run_consensus_round_loop(
            &fixture.consensus,
            BlockRound::ZERO,
            tasks,
            |_| tokio::task::JoinSet::new(),
            |_, _| -> std::future::Pending<_> { panic!("Unexpected dummy retry") },
        ));
        let flag = Arc::new(WakeFlag::default());
        let waker = Waker::from(flag.clone());
        assert!(
            driver
                .as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );
        flag.notified.store(false, Ordering::SeqCst);
        fixture.deliver(fixture.proposal().await).await;
        assert!(flag.notified.load(Ordering::SeqCst));
        tokio::time::timeout(Duration::from_secs(1), driver)
            .await
            .unwrap()
            .unwrap();
    }
}
