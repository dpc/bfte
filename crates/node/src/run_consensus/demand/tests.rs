use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::citem::transaction::{
    Transaction, TransactionSignature, TransactionUnsigned,
};
use bfte_consensus_core::citem::{CItem, CItemRaw, InputRaw, ModuleDyn};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::module::{ModuleId, ModuleKind};
use bfte_consensus_core::msg::WaitNotarizedBlockResponse;
use bfte_consensus_core::peer::{PeerIdx, PeerSeckey};
use bfte_consensus_core::proposal::{PROPOSAL_PAYLOAD_BYTES_LIMIT, select_citems};
use bfte_consensus_core::signed::{Notarized, Signable as _};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_module::module::config::ModuleConfig;
use bfte_module::module::{DynModuleWithConfig, IModule};
use bfte_node_shared_modules::SharedModules;
use tokio::sync::watch;
use tokio::time::timeout;

use super::RoundDemand;

struct Fixture {
    /// Production timeout and proposal waits.
    demand: RoundDemand,
    /// Local proposal sources.
    modules: SharedModules,
    /// Simulated application acknowledgments.
    ack: watch::Sender<BlockRound>,
    /// Local transaction snapshots.
    transactions: watch::Sender<Vec<Transaction>>,
}

impl Fixture {
    async fn new() -> Self {
        let consensus = Consensus::init(
            &ConsensusParams::new_test_dummy(),
            Database::new_in_memory().await.unwrap().into(),
            None,
        )
        .await
        .unwrap();
        let modules = SharedModules::default();
        let (ack, ack_rx) = watch::channel(BlockRound::ZERO);
        let (transactions, tx_rx) = watch::channel(vec![]);
        Self {
            demand: RoundDemand {
                consensus: consensus.into(),
                modules: modules.downgrade(),
                start_after: None,
                ack: ack_rx,
                transactions: tx_rx,
                probes: None,
            },
            modules,
            ack,
            transactions,
        }
    }

    async fn advance(&self, dummy: bool) -> BlockRound {
        let consensus = &self.demand.consensus;
        let (round, params) = consensus.get_current_round_and_params().await;
        let payload = BlockPayloadRaw::empty();
        let block = if dummy {
            BlockHeader::new_dummy(round, &params)
        } else {
            BlockHeader::builder()
                .round(round)
                .consensus_params(&params)
                .timestamp(Timestamp::ZERO)
                .payload(&payload)
                .build()
        };
        let key = PeerSeckey::from([1; 32]);
        consensus
            .process_notarized_block_response(
                PeerIdx::MIN,
                WaitNotarizedBlockResponse {
                    block: Notarized::new(
                        block,
                        [(
                            PeerIdx::MIN,
                            block.sign_with(consensus.federation_id(), key),
                        )],
                    ),
                    payload,
                },
            )
            .await
            .unwrap();
        let next = round.next_expect();
        assert_eq!(
            *consensus.current_round_with_timeout_rx().borrow(),
            (next, false)
        );
        next
    }
}

fn transaction(size: usize) -> Transaction {
    Transaction {
        inner: TransactionUnsigned {
            nonce: Default::default(),
            inputs: vec![ModuleDyn::new(
                ModuleId::new(1),
                InputRaw(vec![0; size].into()),
            )],
            outputs: vec![],
        },
        signature: TransactionSignature::ZERO,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_eligible_transactions_arm_idle_timeout() {
    let f = Fixture::new().await;
    let mut arm = pin!(f.demand.wait_for_timeout_trigger(BlockRound::ZERO));
    assert!(timeout(Duration::from_millis(50), &mut arm).await.is_err());
    f.transactions
        .send_replace(vec![transaction(PROPOSAL_PAYLOAD_BYTES_LIMIT)]);
    assert!(timeout(Duration::from_millis(50), &mut arm).await.is_err());
    f.transactions.send_modify(|txs| txs.push(transaction(1)));
    timeout(Duration::from_secs(1), arm).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn post_dummy_mismatch_arms_without_peer_activity() {
    let f = Fixture::new().await;
    let round = f.advance(true).await;
    timeout(
        Duration::from_secs(1),
        f.demand.wait_for_timeout_trigger(round),
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn app_ack_wakes_both_waiters_after_initial_schedule_probe() {
    let mut f = Fixture::new().await;
    let round = f.advance(false).await;
    let (probes, mut probes_rx) = watch::channel(0);
    f.demand.probes = Some(probes);
    let consensus = &f.demand.consensus;
    let mut arm = pin!(f.demand.wait_for_timeout_trigger(round));
    let mut propose = pin!(f.demand.wait_for_round_demand(round));
    tokio::select! {
        _ = &mut arm => panic!("idle timeout armed"),
        _ = &mut propose => panic!("idle proposal triggered"),
        result = timeout(Duration::from_secs(1), probes_rx.wait_for(|&n| n >= 2)) => {
            result.expect("both waiters should probe the schedule").unwrap();
        }
    }
    consensus
        .db()
        .write_with_expect(|ctx| {
            consensus.consensus_params_change_tx(
                ctx,
                BlockRound::ZERO,
                Timestamp::ZERO,
                ConsensusParams::new_test_dummy().peers,
            )
        })
        .await;
    tokio::select! {
        _ = &mut arm => panic!("timeout armed before ack"),
        _ = &mut propose => panic!("proposal triggered before ack"),
        _ = tokio::time::sleep(Duration::from_millis(30)) => {}
    }
    f.ack.send_replace(round);
    let (_, items) = timeout(Duration::from_secs(1), async { tokio::join!(arm, propose) })
        .await
        .unwrap();
    assert!(items.is_empty());
}

/// The round driver must admit exactly the committees the core can
/// authenticate. Crossing the limit requires a new application ack.
#[tokio::test(flavor = "multi_thread")]
async fn round_pacing_stops_at_exclusive_committee_limit() {
    use std::future::Future as _;
    use std::task::{Context, Waker};

    let f = Fixture::new().await;
    let limit = f.demand.consensus.authenticated_round_limit().await;
    let wait = |round| crate::Node::wait_for_application(f.ack.subscribe(), round);
    let previous = BlockRound::new(limit.to_number() - 1);
    timeout(Duration::from_secs(1), wait(previous))
        .await
        .unwrap();
    let mut blocked = pin!(wait(limit));
    let mut next = pin!(wait(limit.next_expect()));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(blocked.as_mut().poll(&mut cx).is_pending());
    f.ack.send_replace(BlockRound::ZERO.next_expect());
    timeout(Duration::from_secs(1), blocked).await.unwrap();
    assert!(next.as_mut().poll(&mut cx).is_pending());
}

struct ReadyModule(usize);

#[async_trait::async_trait]
impl IModule for ReadyModule {
    async fn propose_citems_rx(&self) -> Option<watch::Receiver<Vec<CItemRaw>>> {
        Some(watch::channel(vec![CItemRaw(vec![42; self.0].into())]).1)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_transactions_use_space_after_ready_module_items() {
    let f = Fixture::new().await;
    let round = BlockRound::ZERO;
    f.transactions.send_replace(vec![transaction(1)]);
    let proposal = || async {
        let items = timeout(
            Duration::from_secs(1),
            f.demand.wait_for_proposal_items(round),
        )
        .await
        .unwrap();
        select_citems(items)
    };
    assert!(matches!(
        proposal().await.as_slice(),
        [CItem::Transaction(_)]
    ));

    install_ready(&f, 1, 600_000).await;
    assert!(matches!(
        proposal().await.as_slice(),
        [CItem::PeerCItem(_), CItem::Transaction(_)]
    ));

    f.transactions.send_replace(vec![transaction(600_000)]);
    assert!(matches!(proposal().await.as_slice(), [CItem::PeerCItem(_)]));
    assert_eq!(f.transactions.borrow().len(), 1);
}

async fn install_ready(f: &Fixture, id: u32, size: usize) {
    f.modules.write().await.insert(
        ModuleId::new(id),
        DynModuleWithConfig {
            config: ModuleConfig {
                kind: ModuleKind::new(id),
                version: ConsensusVersion::new(0, 0),
            },
            inner: Arc::new(ReadyModule(size)),
        },
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn skipped_large_module_gets_next_leader_pick_despite_timeout_probes() {
    let mut f = Fixture::new().await;
    install_ready(&f, 0, 600_000).await;
    install_ready(&f, 1, 600_000).await;
    install_ready(&f, 2, 42).await;
    let cursor = std::sync::Mutex::new(None);
    let round = BlockRound::ZERO;
    for expected in [[0, 2], [1, 2], [2, 0], [0, 2]] {
        f.demand.start_after = *cursor.lock().unwrap();
        timeout(
            Duration::from_secs(1),
            f.demand.wait_for_timeout_trigger(round),
        )
        .await
        .unwrap();
        let items = timeout(
            Duration::from_secs(1),
            f.demand.wait_for_proposal_items(round),
        )
        .await
        .unwrap();
        let ids = items
            .iter()
            .map(|item| match item {
                CItem::PeerCItem(module) => module.module_id(),
                _ => panic!("unexpected transaction"),
            })
            .collect::<Vec<_>>();
        assert_eq!(ids, expected.map(ModuleId::new));
        RoundDemand::record_proposal(&cursor, &items);
    }
}
