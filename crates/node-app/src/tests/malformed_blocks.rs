use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::bincode::{CONSENSUS_BINCODE_CONFIG, STANDARD_LIMIT_16M};
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::citem::{CItem, ModuleDyn};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::{
    WaitFinalityVoteRequest, WaitFinalityVoteResponse, WaitNotarizedBlockRequest, WaitVoteResponse,
};
use bfte_consensus_core::peer::{PeerIdx, PeerPubkey, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::signed::Signed;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_module_consensus_ctrl::ConsensusCtrlModuleInit;
use bfte_module_consensus_ctrl::citem::ConsensusCtrlCitem;
use bfte_node_shared_modules::SharedModules;
use tokio::sync::watch;

use crate::tables::BlockCItemIdx;
use crate::{BlockRejection, CONSENSUS_CTRL_MODULE_ID, NodeApp};

/// Reopen both layers from their original disk state, without rewriting
/// history.
pub(super) async fn open_app(
    path: &Path,
    params: &ConsensusParams,
    key: PeerSeckey,
    fresh: bool,
) -> NodeApp {
    let db = Arc::new(Database::open(path).await.unwrap());
    let consensus = Arc::new(if fresh {
        Consensus::init(params, db.clone(), None).await.unwrap()
    } else {
        Consensus::open(db.clone()).await.unwrap()
    });
    consensus.set_peer_pubkey(key.pubkey()).await.unwrap();
    let mut app = NodeApp::new(
        db,
        Arc::new(super::TestApi { consensus }),
        key.pubkey(),
        BTreeMap::from([(
            bfte_module_consensus_ctrl::KIND,
            Arc::new(ConsensusCtrlModuleInit) as _,
        )]),
        SharedModules::new(),
        watch::channel(vec![]).0,
    )
    .await;
    let configs = app.init_consensus_ctrl(params.clone()).await.unwrap();
    app.setup_modules_to(&configs).await.unwrap();
    app
}

async fn votes(app: &NodeApp) -> BTreeMap<PeerPubkey, PeerPubkey> {
    let modules = app.modules.read().await;
    NodeApp::consensus_ctrl_module_expect_static(&modules)
        .get_add_peer_votes()
        .await
}

fn valid_payload() -> BlockPayloadRaw {
    BlockPayloadRaw::encode_citems(&[CItem::PeerCItem(ModuleDyn::new(
        CONSENSUS_CTRL_MODULE_ID,
        ConsensusCtrlCitem::VoteAddPeer(PeerSeckey::from([99; 32]).pubkey()).encode_to_raw(),
    ))])
}

/// Run the production block-consumption path, including full-envelope decoding.
async fn consume(app: &mut NodeApp) -> BlockHeader {
    let cursor = app.load_cur_round_and_idx().await;
    let (header, peer, payload) = app.node_api.ack_and_wait_next_block(cursor.0).await;
    let mut peers = None;
    let mut configs = None;
    app.reload_modules_and_configs(&mut configs, &mut peers)
        .await
        .unwrap();
    let next = app
        .process_block(cursor, &header, peer, &payload, &mut peers, &mut configs)
        .await
        .unwrap();
    assert_eq!(next, (header.round.next_expect(), BlockCItemIdx::new(0)));
    assert_eq!(app.load_cur_round_and_idx().await, next);
    assert_eq!(app.consensus.application_processed_frontier().await, next.0);
    header
}

/// A leader supplies arbitrary bytes; honest votes require the locally accepted
/// proposal, and finality signatures require durable local authorization.
async fn finalize(
    apps: &[NodeApp],
    keys: &[PeerSeckey],
    params: &ConsensusParams,
    round: u64,
    parent: Option<BlockHeader>,
    payload: &BlockPayloadRaw,
    byzantine: usize,
) -> BlockHeader {
    let round = BlockRound::from(round);
    let leader = params.leader_idx(round).as_usize();
    let block = BlockHeader::builder()
        .round(round)
        .timestamp(params.timestamp)
        .consensus_params(params)
        .maybe_prev(parent)
        .payload(payload)
        .build();
    assert!(!block.is_dummy());
    let proposal = WaitVoteResponse::Proposal {
        block: Signed::new_sign(apps[0].consensus.federation_id(), block, keys[leader]),
        payload: payload.clone(),
    };
    for app in apps {
        app.consensus
            .process_vote_response(PeerIdx::new(leader as u8), proposal.clone())
            .await
            .unwrap();
    }
    let mut votes = Vec::new();
    for (from, app) in apps.iter().enumerate().filter(|(idx, _)| *idx != byzantine) {
        assert_eq!(app.consensus.get_proposal(round).await, Some(block));
        let vote = WaitVoteResponse::Vote {
            block: Signed::new_sign(apps[0].consensus.federation_id(), block, keys[from]),
        };
        app.consensus
            .process_vote_response(PeerIdx::new(from as u8), vote.clone())
            .await
            .unwrap();
        votes.push((from, vote));
    }
    for (from, vote) in votes {
        for (to, receiver) in apps.iter().enumerate() {
            if to != from && receiver.consensus.get_current_round().await == round {
                receiver
                    .consensus
                    .process_vote_response(PeerIdx::new(from as u8), vote.clone())
                    .await
                    .unwrap();
            }
        }
    }
    let mut finality = Vec::new();
    for (from, app) in apps.iter().enumerate().filter(|(idx, _)| *idx != byzantine) {
        let updates = Mutex::new(Vec::new());
        app.consensus
            .sign_finality_votes(|vote| {
                let signed = Signed::new_sign(apps[0].consensus.federation_id(), vote, keys[from]);
                updates.lock().unwrap().push(signed);
                signed
            })
            .await
            .unwrap();
        let updates = updates.into_inner().unwrap();
        assert!(!updates.is_empty());
        finality.push((from, updates));
    }
    for (from, updates) in finality {
        for (_, receiver) in apps.iter().enumerate().filter(|(to, _)| *to != from) {
            receiver
                .consensus
                .process_finality_vote_update_response(
                    keys[from].pubkey(),
                    WaitFinalityVoteResponse {
                        updates: updates.clone(),
                        certificates: vec![],
                    },
                )
                .await
                .unwrap();
        }
    }
    for app in apps {
        let finalized = app.consensus.get_next_finalized_block(round).await.unwrap();
        assert_eq!(finalized.block.inner, block);
        assert_eq!(finalized.payload, *payload);
    }
    block
}

/// Actual dummy rounds advance consensus but are never application envelopes.
async fn dummy(apps: &[NodeApp], keys: &[PeerSeckey], params: &ConsensusParams) {
    let block = BlockHeader::new_dummy(BlockRound::from(1), params);
    assert!(block.is_dummy());
    for (from, key) in keys.iter().enumerate().take(3) {
        for app in apps {
            app.consensus
                .process_vote_response(
                    PeerIdx::new(from as u8),
                    WaitVoteResponse::Vote {
                        block: Signed::new_sign(apps[0].consensus.federation_id(), block, *key),
                    },
                )
                .await
                .unwrap();
        }
    }
    for app in apps {
        assert_eq!(app.consensus.get_current_round().await, BlockRound::from(2));
        assert!(
            app.consensus
                .get_next_finalized_block(BlockRound::from(1))
                .await
                .is_none()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_finalized_history_rejects_without_effects_and_survives_restart() {
    tokio::time::timeout(Duration::from_secs(120), async {
        let good: Arc<[u8]> = valid_payload().into();
        let mut trailing = good.to_vec();
        trailing.push(0);
        let mut truncated_after_item = good.to_vec();
        truncated_after_item[0] = 2;
        let excessive =
            bincode::encode_to_vec((STANDARD_LIMIT_16M + 1) as u64, CONSENSUS_BINCODE_CONFIG)
                .unwrap();
        let nested_excessive = bincode::encode_to_vec(
            (
                1u64,
                0u32,
                CONSENSUS_CTRL_MODULE_ID,
                (STANDARD_LIMIT_16M + 1) as u64,
            ),
            CONSENSUS_BINCODE_CONFIG,
        )
        .unwrap();
        for (name, bytes, rejected) in [
            ("raw-empty", vec![], true),
            ("truncated", vec![1], true),
            ("variant", vec![1, 2], true),
            ("trailing-after-valid-item", trailing, true),
            ("truncated-after-valid-item", truncated_after_item, true),
            ("excessive-claim", excessive, true),
            ("excessive-inner-claim", nested_excessive, true),
            ("encoded-empty", vec![0], false),
        ] {
            check_history(name, BlockPayloadRaw::from(bytes), rejected).await;
        }
    })
    .await
    .unwrap();
}

async fn round_zero_certificates(app: &NodeApp) -> Vec<u8> {
    let (evidence, _) = app
        .consensus
        .finality_evidence(WaitFinalityVoteRequest {
            after: None,
            certificates_after: None,
            before: BlockRound::ZERO.next_expect(),
        })
        .await;
    assert!(!evidence.certificates.is_empty());
    bincode::encode_to_vec(&evidence.certificates, CONSENSUS_BINCODE_CONFIG).unwrap()
}

async fn check_history(name: &str, payload: BlockPayloadRaw, rejected: bool) {
    let directory = std::env::temp_dir().join(format!(
        "bfte-malformed-{name}-{}",
        PeerSeckey::generate().pubkey()
    ));
    let mut keys: Vec<_> = (1..=4).map(|n| PeerSeckey::from([n; 32])).collect();
    keys.sort_by_key(|key| key.pubkey());
    let mut params = super::params();
    params.peers = PeerSet::new(keys.iter().map(|key| key.pubkey())).unwrap();
    params.init_core_module_cons_version = ConsensusVersion::new(0, 1);
    let byzantine = params.leader_idx(BlockRound::ZERO).as_usize();
    let mut apps = Vec::new();
    for (idx, key) in keys.iter().enumerate() {
        apps.push(open_app(&directory.join(format!("{idx}.redb")), &params, *key, true).await);
    }
    let poison = finalize(&apps, &keys, &params, 0, None, &payload, byzantine).await;
    let source = (byzantine + 1) % 4;
    let history = apps[source]
        .consensus
        .get_notarized_block_resp(WaitNotarizedBlockRequest {
            min_notarized_round: BlockRound::ZERO,
            cur_round: BlockRound::ZERO,
        })
        .await
        .unwrap();
    let evidence = apps[source]
        .consensus
        .finality_evidence(WaitFinalityVoteRequest {
            after: None,
            certificates_after: None,
            before: apps[source].consensus.authenticated_round_limit().await,
        })
        .await
        .0;
    assert!(!evidence.certificates.is_empty());
    let original_certificates =
        bincode::encode_to_vec(&evidence.certificates, CONSENSUS_BINCODE_CONFIG).unwrap();
    let catchup_path = directory.join("catchup.redb");
    let catchup = Consensus::init(
        &params,
        Arc::new(Database::open(&catchup_path).await.unwrap()),
        None,
    )
    .await
    .unwrap();
    catchup
        .process_notarized_block_response(PeerIdx::new(source as u8), history.clone())
        .await
        .unwrap();
    catchup
        .process_finality_vote_update_response(
            keys[source].pubkey(),
            WaitFinalityVoteResponse {
                updates: vec![],
                certificates: evidence.certificates,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        catchup.application_processed_frontier().await,
        BlockRound::ZERO
    );
    drop(catchup);

    let mut catchup = open_app(&catchup_path, &params, keys[source], false).await;
    assert_eq!(consume(&mut catchup).await, poison);
    assert!(votes(&catchup).await.is_empty());
    let expected = rejected.then_some(BlockRejection::MalformedCItems);
    assert_eq!(catchup.block_rejection(BlockRound::ZERO).await, expected);
    drop(catchup);
    let catchup = open_app(&catchup_path, &params, keys[source], false).await;
    assert_eq!(
        catchup.load_cur_round_and_idx().await,
        (BlockRound::from(1), BlockCItemIdx::new(0))
    );
    assert_eq!(
        catchup.consensus.application_processed_frontier().await,
        BlockRound::from(1)
    );
    assert_eq!(catchup.block_rejection(BlockRound::ZERO).await, expected);
    let retained = catchup
        .consensus
        .get_next_finalized_block(BlockRound::ZERO)
        .await
        .unwrap();
    assert_eq!(
        bincode::encode_to_vec(&retained, CONSENSUS_BINCODE_CONFIG).unwrap(),
        bincode::encode_to_vec(&history, CONSENSUS_BINCODE_CONFIG).unwrap(),
    );
    assert_eq!(
        round_zero_certificates(&catchup).await,
        original_certificates
    );
    assert!(votes(&catchup).await.is_empty());
    drop(catchup);

    for app in &mut apps {
        let original = app
            .consensus
            .get_next_finalized_block(BlockRound::ZERO)
            .await
            .unwrap();
        let original_certificates = round_zero_certificates(app).await;
        assert_eq!(consume(app).await, poison);
        assert_eq!(app.block_rejection(BlockRound::ZERO).await, expected);
        assert_eq!(round_zero_certificates(app).await, original_certificates);
        assert!(votes(app).await.is_empty());
        let retained = app
            .consensus
            .get_next_finalized_block(BlockRound::ZERO)
            .await
            .unwrap();
        assert_eq!(
            bincode::encode_to_vec(&retained, CONSENSUS_BINCODE_CONFIG).unwrap(),
            bincode::encode_to_vec(&original, CONSENSUS_BINCODE_CONFIG).unwrap(),
        );
    }
    dummy(&apps, &keys, &params).await;
    let valid = finalize(
        &apps,
        &keys,
        &params,
        2,
        Some(poison),
        &valid_payload(),
        byzantine,
    )
    .await;
    let mut catchup = open_app(&catchup_path, &params, keys[source], false).await;
    let valid_history = apps[source]
        .consensus
        .get_notarized_block_resp(WaitNotarizedBlockRequest {
            min_notarized_round: valid.round,
            cur_round: valid.round,
        })
        .await
        .unwrap();
    catchup
        .consensus
        .process_notarized_block_response(PeerIdx::new(source as u8), valid_history)
        .await
        .unwrap();
    let evidence = apps[source]
        .consensus
        .finality_evidence(WaitFinalityVoteRequest {
            after: None,
            certificates_after: Some(poison.round),
            before: apps[source].consensus.authenticated_round_limit().await,
        })
        .await
        .0;
    catchup
        .consensus
        .process_finality_vote_update_response(
            keys[source].pubkey(),
            WaitFinalityVoteResponse {
                updates: vec![],
                certificates: evidence.certificates,
            },
        )
        .await
        .unwrap();
    assert_eq!(consume(&mut catchup).await, valid);
    let expected_votes = votes(&catchup).await;
    assert_eq!(expected_votes.len(), 1);
    drop(catchup);
    let catchup = open_app(&catchup_path, &params, keys[source], false).await;
    assert_eq!(
        catchup.load_cur_round_and_idx().await,
        (BlockRound::from(3), BlockCItemIdx::new(0))
    );
    assert_eq!(catchup.block_rejection(BlockRound::ZERO).await, expected);
    assert_eq!(votes(&catchup).await, expected_votes);
    assert_eq!(
        round_zero_certificates(&catchup).await,
        original_certificates
    );
    drop(catchup);
    for app in &mut apps {
        assert_eq!(consume(app).await, valid);
        assert_eq!(app.block_rejection(BlockRound::from(1)).await, None);
        assert_eq!(app.block_rejection(valid.round).await, None);
        assert_eq!(
            votes(app).await,
            BTreeMap::from([(
                keys[params.leader_idx(valid.round).as_usize()].pubkey(),
                PeerSeckey::from([99; 32]).pubkey(),
            )])
        );
    }
    drop(apps);
    std::fs::remove_dir_all(directory).unwrap();
}
