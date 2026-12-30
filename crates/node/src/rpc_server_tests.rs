use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Wake, Waker};
use std::time::Duration;

use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::{
    WaitNotarizedBlockRequest, WaitNotarizedBlockResponse, WaitVoteResponse,
};
use bfte_consensus_core::peer::{PeerIdx, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::signed::{Notarized, Signable as _, Signed};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use tokio::sync::{Mutex, Notify, oneshot};
use tokio::task::{JoinSet, LocalSet};

use crate::rpc_server::RpcServer;
use crate::run_consensus::RoundEvent;

/// A single-member committee can certify both a proposal and a later timeout.
struct Fixture {
    /// Real consensus state used by the RPC waiting loop.
    consensus: Arc<Consensus>,
    /// Authenticated initial committee.
    params: ConsensusParams,
    /// Committee member signing the test certificates.
    key: PeerSeckey,
}

impl Fixture {
    async fn new() -> Self {
        let key = PeerSeckey::generate();
        let params = Self::params(PeerSet::new(vec![key.pubkey()]).unwrap());
        let consensus = Consensus::init(
            &params,
            Database::new_in_memory().await.unwrap().into(),
            None,
        )
        .await
        .unwrap();
        Self {
            consensus: Arc::new(consensus),
            params,
            key,
        }
    }

    fn params(peers: PeerSet) -> ConsensusParams {
        ConsensusParams {
            prev_mid_block: None,
            peers,
            consensus_params_format_version: ConsensusParams::FORMAT_VERSION,
            init_core_module_cons_version: ConsensusVersion::new(1, 0),
            timestamp: Timestamp::ZERO,
            schedule_round: BlockRound::ZERO,
            apply_round: BlockRound::ZERO,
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
                    block: Notarized::new(
                        block,
                        [(
                            PeerIdx::MIN,
                            block.sign_with(self.consensus.federation_id(), self.key),
                        )],
                    ),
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
    let fixture = Fixture::new().await;
    replay_after_pull(fixture, [0, 1, 2], None).await;
}

/// Y4 is newer than X3 but its parent Y2 is not. Resolve the fork by hash
/// while the round stays at five, then retry the queued proposal on Y4.
#[tokio::test(flavor = "multi_thread")]
async fn driver_recovers_tentative_fork_before_replaying_proposal() {
    let fixture = Fixture::new().await;
    for r in 0..5 {
        if r == 1 || r == 3 {
            fixture.deliver(fixture.proposal().await).await;
        } else {
            fixture
                .deliver(BlockHeader::new_dummy(BlockRound::new(r), &fixture.params))
                .await;
        }
    }
    let tip = fixture
        .consensus
        .get_prev_notarized_block(BlockRound::MAX)
        .await
        .unwrap();
    assert_eq!(tip.round, 3.into());
    replay_after_pull(fixture, [2, 4, 5], Some(tip)).await;
}

async fn replay_after_pull(fixture: Fixture, rounds: [u64; 3], fork: Option<BlockHeader>) {
    use bfte_consensus_core::msg::{HistoryBlockRequest, WaitVoteResponse};
    use bfte_consensus_core::signed::Signed;
    use tokio::task::JoinSet;

    use crate::run_consensus::RoundEvent;

    let mut prev = None;
    let chain = rounds.map(|r| {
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
    if fork.is_none() {
        for parent in &chain[..2] {
            fixture
                .deliver(BlockHeader::new_dummy(parent.round, &fixture.params))
                .await;
        }
    }
    let key = fixture.key;
    let id = fixture.consensus.federation_id();
    let peer_idx = PeerIdx::MIN;
    let proposal = move |only_dummy| RoundEvent::Vote {
        peer_idx,
        peer_pubkey: key.pubkey(),
        only_dummy,
        resp: WaitVoteResponse::Proposal {
            block: Signed::new_sign(id, chain[2], key),
            payload: BlockPayloadRaw::empty(),
        },
    };
    let mut tasks = JoinSet::new();
    tasks.spawn(async move { proposal(false) });
    let processed = Arc::new(Notify::new());
    let requested_dummy = AtomicBool::new(false);
    let mut minima = vec![];
    let mut retired = Vec::new();
    let driver = crate::Node::run_consensus_round_loop(
        &fixture.consensus,
        chain[2].round,
        tasks,
        |_| panic!("Unexpected local proposal"),
        |request, submissions| {
            assert_eq!(request.cur_round, chain[2].round);
            let min = request.min_notarized_round;
            minima.push(min);
            let initial = minima.len() == 1;
            let mut pulls = JoinSet::new();
            let (worker, dropped) = oneshot::channel::<()>();
            pulls.spawn(async move {
                let _worker = worker;
                std::future::pending::<()>().await;
            });
            // Gate the second parent on retirement of the initial pulls.
            // Round teardown alone must not suffice to close their queue.
            let previous = if !initial && min <= chain[1].round {
                Some(retired.pop().unwrap())
            } else {
                None
            };
            retired.push((submissions.clone(), dropped));
            if min <= chain[1].round {
                let consensus = fixture.consensus.clone();
                let processed = processed.clone();
                pulls.spawn(async move {
                    if initial {
                        processed.notified().await;
                    }
                    if let Some((queue, dropped)) = previous {
                        queue.closed().await;
                        assert!(dropped.await.is_err());
                    }
                    let certified = |block: BlockHeader| WaitNotarizedBlockResponse {
                        block: Notarized::new(block, [(peer_idx, block.sign_with(id, key))]),
                        payload: BlockPayloadRaw::empty(),
                    };
                    let block = chain[usize::from(min != BlockRound::ZERO)];
                    let lock = Mutex::new(());
                    if fork.is_some() {
                        for bad in [None, Some(certified(chain[0]))] {
                            let result = crate::Node::process_block_pull(
                                &consensus, &lock, &submissions, peer_idx,
                                certified(block), |_| std::future::ready(Ok(bad.clone())),
                            ).await;
                            assert!(result.is_err());
                            assert_eq!(consensus.get_prev_notarized_block(BlockRound::MAX).await, fork);
                        }
                    }
                    let mut expected = [chain[1], chain[0]].into_iter();
                    crate::Node::process_block_pull(&consensus, &lock, &submissions, peer_idx, certified(block), |request| {
                        assert!(fork.is_some());
                        let block = expected.next().unwrap();
                        assert!(matches!(request,HistoryBlockRequest::Hash(hash) if hash == block.hash()));
                        std::future::ready(Ok(Some(certified(block))))
                    }).await.unwrap();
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
    for (queue, dropped) in retired {
        assert!(queue.is_closed(), "stale pull can still submit");
        assert!(
            tokio::time::timeout(Duration::from_secs(1), dropped)
                .await
                .unwrap()
                .is_err()
        );
    }
    if fork.is_some() {
        assert_eq!(minima, [4.into(), 5.into()]);
    } else {
        assert_eq!(minima, [0.into(), 1.into(), 2.into()]);
    }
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
        let mut tasks = JoinSet::new();
        if pending {
            tasks.spawn(std::future::pending());
        } else {
            // Drain one mismatched dummy-only reply before waiting. Accepting
            // this otherwise valid proposal would advance the round locally.
            let block = fixture.proposal().await;
            let key = fixture.key;
            let id = fixture.consensus.federation_id();
            // Stay on one thread so the reply notifies the JoinSet before
            // the test observes completion and polls the driver.
            LocalSet::new()
                .run_until(async {
                    let reply = tasks.spawn_local(async move {
                        RoundEvent::Vote {
                            peer_idx: PeerIdx::MIN,
                            peer_pubkey: key.pubkey(),
                            only_dummy: true,
                            resp: WaitVoteResponse::Proposal {
                                block: Signed::new_sign(id, block, key),
                                payload: BlockPayloadRaw::empty(),
                            },
                        }
                    });
                    while !reply.is_finished() {
                        tokio::task::yield_now().await;
                    }
                })
                .await;
        }
        let mut driver = pin!(crate::Node::run_consensus_round_loop(
            &fixture.consensus,
            BlockRound::ZERO,
            tasks,
            |_| panic!("Unexpected local proposal"),
            |_, _| JoinSet::new(),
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

/// A queued late QC must not displace the parent of an already ready
/// one-shot self-proposal before the driver processes it.
#[tokio::test(flavor = "multi_thread")]
async fn ready_self_proposal_precedes_ready_late_pull() {
    use crate::run_consensus::{PulledBlocks, RoundEvent};

    let fixture = Fixture::new().await;
    fixture
        .consensus
        .set_peer_pubkey(fixture.key.pubkey())
        .await
        .unwrap();
    let late = fixture.proposal().await;
    fixture
        .deliver(BlockHeader::new_dummy(late.round, &fixture.params))
        .await;
    let proposal = fixture.proposal().await;
    let key = fixture.key;
    let id = fixture.consensus.federation_id();
    let peer_idx = PeerIdx::MIN;
    // A local task finishes notifying its JoinSet before we resume. On
    // another worker, is_finished() could see completion before that wake.
    let tasks = LocalSet::new()
        .run_until(async move {
            let mut tasks = JoinSet::new();
            let ready = tasks.spawn_local(async move {
                RoundEvent::ProposalReady {
                    timestamp: Timestamp::ZERO,
                    payload: BlockPayloadRaw::empty(),
                }
            });
            while !ready.is_finished() {
                tokio::task::yield_now().await;
            }
            tasks
        })
        .await;
    let driver = crate::Node::run_consensus_round_loop(
        &fixture.consensus,
        proposal.round,
        tasks,
        |block| Signed::new_sign(id, block, key),
        |request, submissions| {
            assert_eq!(request.min_notarized_round, BlockRound::ZERO);
            let response = WaitNotarizedBlockResponse {
                block: Notarized::new(late, [(peer_idx, late.sign_with(id, key))]),
                payload: BlockPayloadRaw::empty(),
            };
            let (tx, rx) = oneshot::channel();
            assert!(
                submissions
                    .try_send((PulledBlocks::Live(peer_idx, response), tx))
                    .is_ok()
            );
            let mut pulls = JoinSet::new();
            pulls.spawn(async move {
                let _ = rx.await;
            });
            pulls
        },
        |_, _| std::future::pending(),
    );
    tokio::time::timeout(Duration::from_secs(3), driver)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        fixture
            .consensus
            .get_prev_notarized_block(BlockRound::MAX)
            .await,
        Some(proposal)
    );
}

/// If the pull commits first, the only signature must extend its new tip.
#[tokio::test(flavor = "multi_thread")]
async fn late_pull_precedes_pending_self_proposal() {
    use crate::run_consensus::PulledBlocks;

    let fixture = Fixture::new().await;
    let key = fixture.key;
    fixture
        .consensus
        .set_peer_pubkey(key.pubkey())
        .await
        .unwrap();
    let late = fixture.proposal().await;
    fixture
        .deliver(BlockHeader::new_dummy(late.round, &fixture.params))
        .await;
    let round = late.round.next_expect();
    let id = fixture.consensus.federation_id();
    let (ready, wait) = oneshot::channel();
    let mut ready = Some(ready);
    let mut tasks = JoinSet::new();
    tasks.spawn(async move {
        wait.await.unwrap();
        RoundEvent::ProposalReady {
            timestamp: Timestamp::ZERO,
            payload: BlockPayloadRaw::empty(),
        }
    });
    let signed = AtomicBool::new(false);
    let driver = crate::Node::run_consensus_round_loop(
        &fixture.consensus,
        round,
        tasks,
        |block| {
            assert!(!signed.swap(true, Ordering::SeqCst));
            assert!(block.does_directly_extend(Some(late)));
            Signed::new_sign(id, block, key)
        },
        |request, submissions| {
            let mut pulls = JoinSet::new();
            if request.min_notarized_round == round {
                ready.take().unwrap().send(()).unwrap();
            } else {
                assert_eq!(request.min_notarized_round, BlockRound::ZERO);
                let response = WaitNotarizedBlockResponse {
                    block: Notarized::new(late, [(PeerIdx::MIN, late.sign_with(id, key))]),
                    payload: BlockPayloadRaw::empty(),
                };
                let (tx, rx) = oneshot::channel();
                assert!(
                    submissions
                        .try_send((PulledBlocks::Live(PeerIdx::MIN, response), tx))
                        .is_ok()
                );
                pulls.spawn(async move {
                    rx.await.unwrap().unwrap();
                });
            }
            pulls
        },
        |_, _| std::future::pending(),
    );
    tokio::time::timeout(Duration::from_secs(3), driver)
        .await
        .unwrap()
        .unwrap();
    assert!(signed.load(Ordering::SeqCst));
    let tip = fixture
        .consensus
        .get_prev_notarized_block(BlockRound::MAX)
        .await
        .unwrap();
    assert_eq!(tip.round, round);
    assert!(tip.does_directly_extend(Some(late)));
}

/// One vote cannot advance this committee, so the round check alone would
/// still let a delayed payload through after the local vote.
#[tokio::test(flavor = "multi_thread")]
async fn pending_self_proposal_never_signs_after_local_vote() {
    for dummy in [false, true] {
        let keys: [_; 4] = std::array::from_fn(|_| PeerSeckey::generate());
        let params = Fixture::params(PeerSet::new(keys.iter().map(|key| key.pubkey())).unwrap());
        let consensus = Consensus::init(
            &params,
            Database::new_in_memory().await.unwrap().into(),
            None,
        )
        .await
        .unwrap();
        let round = BlockRound::ZERO;
        let leader = params.leader_idx(round);
        let key = keys
            .into_iter()
            .find(|key| params.find_peer_idx(key.pubkey()) == Some(leader))
            .unwrap();
        consensus.set_peer_pubkey(key.pubkey()).await.unwrap();
        let block = if dummy {
            BlockHeader::new_dummy(round, &params)
        } else {
            BlockHeader::builder()
                .round(round)
                .consensus_params(&params)
                .payload(&BlockPayloadRaw::empty())
                .timestamp(Timestamp::ZERO)
                .build()
        };
        consensus
            .process_vote_response(
                leader,
                WaitVoteResponse::Vote {
                    block: Signed::new_sign(consensus.federation_id(), block, key),
                },
            )
            .await
            .unwrap();
        assert_eq!(consensus.get_current_round_and_params().await.0, round);
        consensus
            .sign_proposal(round, Timestamp::ZERO, BlockPayloadRaw::empty(), |_| {
                panic!("already voted")
            })
            .await
            .unwrap();
        assert!(consensus.get_proposal(round).await.is_none());
    }
}

/// A half-closed request still expects evidence. Abandoning just its response
/// must release the waiting handler without waiting for the next vote.
#[tokio::test(flavor = "multi_thread")]
async fn cancelling_finality_poll_releases_node_and_preserves_sibling_poll() {
    use bfte_consensus_core::msg::{
        FinalityVoteUpdate, WaitFinalityVoteRequest, WaitFinalityVoteResponse,
    };
    use iroh::Endpoint;
    use iroh::endpoint::presets::Minimal;
    use iroh_dpc_rpc::RpcExt as _;

    use crate::Node;
    use crate::connection_pool::{ALPN_BFTE_V2, ConnectionPool};
    use crate::rpc::{ClientRpcExt as _, RPC_ID_WAIT_FINALITY_VOTE};
    use crate::rpc_bincode::{ReadMessageBounded as _, WriteMessageBounded as _};

    let fixture = Fixture::new().await;
    let block = fixture.proposal().await;
    fixture.deliver(block).await;
    let consensus = Arc::into_inner(fixture.consensus).unwrap();
    let id = consensus.federation_id();
    Node::init_static(consensus.db()).await;
    let server = Endpoint::bind(Minimal).await.unwrap();
    let addr = server.addr();
    let pool = ConnectionPool::new(consensus.db().clone(), server, id).await;
    let node = Node::with_connection_pool(consensus, None, true, pool, true);
    let client = Endpoint::bind(Minimal).await.unwrap();

    tokio::time::timeout(Duration::from_secs(10), async {
        let mut conn = client.connect(addr, ALPN_BFTE_V2).await.unwrap();
        conn.rpc_hello(id).await.unwrap();
        // Only this test and the active RPCs hold strong node references.
        let wait_for_polls = async |count: usize| {
            while Arc::strong_count(&node) != 1 + count {
                tokio::task::yield_now().await;
            }
        };
        wait_for_polls(0).await;
        let poll = |mut writer: iroh_dpc_rpc::RpcWrite, reader| async move {
            writer
                .write_message_bounded(&WaitFinalityVoteRequest {
                    after: None,
                    certificates_after: None,
                    before: BlockRound::new(1),
                })
                .await?;
            drop(writer);
            Ok(reader)
        };
        let cancelled = conn
            .make_rpc_raw(RPC_ID_WAIT_FINALITY_VOTE, poll)
            .await
            .unwrap();
        let mut live = conn
            .make_rpc_raw(RPC_ID_WAIT_FINALITY_VOTE, poll)
            .await
            .unwrap();

        wait_for_polls(2).await;
        drop(cancelled);
        wait_for_polls(1).await;

        node.consensus()
            .process_finality_vote_update_response(
                fixture.key.pubkey(),
                WaitFinalityVoteResponse {
                    updates: vec![Signed::new_sign(
                        id,
                        FinalityVoteUpdate(block.round),
                        fixture.key,
                    )],
                    certificates: vec![],
                },
            )
            .await
            .unwrap();
        let response: WaitFinalityVoteResponse = live.read_message_bounded().await.unwrap();
        assert_eq!(response.certificates[0].inner.0, block.round);
    })
    .await
    .unwrap();
    client.close().await;
}
