use std::future::{pending, ready};
use std::time::Duration;

use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::{
    FinalityVoteUpdate, HistoryBlockRequest, WaitFinalityVoteResponse, WaitNotarizedBlockResponse,
};
use bfte_consensus_core::peer::PeerSeckey;
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::signed::{Notarized, Signable as _, Signed};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_db::Database;
use tokio::sync::{Mutex, oneshot};
use tokio::time::timeout;

use crate::Node;

/// Script only transport: use production request selection, watches, history
/// recovery and durable cursors. No sleeps establish event order.
#[tokio::test(flavor = "multi_thread")]
async fn delayed_proof_and_app_progress_interrupt_outstanding_polls() {
    let mut keys = [1, 2, 3, 4].map(|n| PeerSeckey::from([n; 32]));
    keys.sort_by_key(|key| key.pubkey());
    let params = ConsensusParams {
        peers: PeerSet::new(keys.map(|k| k.pubkey())).unwrap(),
        ..ConsensusParams::new_test_dummy()
    };
    let client = Consensus::init(
        &params,
        Database::new_in_memory().await.unwrap().into(),
        None,
    )
    .await
    .unwrap();
    let recovery = Mutex::new(());
    let id = client.federation_id();
    let peer = keys[0].pubkey();
    let zero = BlockRound::ZERO;
    let one = zero.next_expect();
    let limit = BlockRound::new(ConsensusParams::CONSENSUS_PARAMS_CORE_APPLY_DELAY_BASE);
    let vote = |round| WaitFinalityVoteResponse {
        updates: vec![Signed::new_sign(id, FinalityVoteUpdate(round), keys[0])],
        certificates: vec![],
    };

    // Duplicate and stale pages cannot move the cursor backwards. The
    // exclusive horizon must reject a valid signature without moving either.
    for (round, after) in [
        (one, None),
        (one, Some(one)),
        (zero, Some(one)),
        (limit, Some(one)),
    ] {
        let result = Node::query_finality(
            &client,
            &recovery,
            peer,
            |request| {
                assert_eq!(request.after, after);
                assert_eq!(request.certificates_after, None);
                assert_eq!(request.before, limit);
                ready(Ok(vote(round)))
            },
            |_| async { panic!("unexpected history request") },
        )
        .await;
        assert_eq!(result.is_err(), round == limit);
    }

    let proof = FinalityVoteUpdate(zero);
    let signers = || {
        params
            .num_peers()
            .peer_idx_iter()
            .map(|idx| (idx, keys[idx.as_usize()]))
    };
    let certificate = Notarized::new(
        proof,
        signers().map(|(idx, key)| (idx, proof.sign_with(id, key))),
    );
    let poll = |certificates_after| {
        let (started, waiting) = oneshot::channel();
        let query = Node::query_finality(
            &client,
            &recovery,
            peer,
            move |request| async move {
                assert_eq!(request.after, Some(one));
                assert_eq!(request.certificates_after, certificates_after);
                assert_eq!(request.before, limit);
                started.send(()).unwrap();
                pending().await
            },
            |_| async { panic!("unexpected history request") },
        );
        (waiting, query)
    };
    let page = WaitFinalityVoteResponse {
        updates: vec![],
        certificates: vec![certificate],
    };
    let (waiting, query) = poll(None);
    let deliver = async {
        waiting.await.unwrap();
        client
            .process_finality_vote_update_response(keys[1].pubkey(), page.clone())
            .await
            .unwrap();
    };
    timeout(Duration::from_secs(3), async {
        tokio::join!(query, deliver).0.unwrap()
    })
    .await
    .unwrap();
    assert_eq!(client.pending_finality_history_target().await, Some(zero));
    assert!(client.get_finalized_block(zero).await.is_none());

    let block = BlockHeader::builder()
        .round(zero)
        .consensus_params(&params)
        .timestamp(Timestamp::ZERO)
        .payload(&BlockPayloadRaw::empty())
        .build();
    let history = WaitNotarizedBlockResponse {
        block: Notarized::new(
            block,
            signers().map(|(idx, key)| (idx, block.sign_with(id, key))),
        ),
        payload: BlockPayloadRaw::empty(),
    };
    for available in [false, true] {
        let result = Node::query_finality(
            &client,
            &recovery,
            peer,
            |_| async { panic!("expected history recovery") },
            |request| {
                assert!(matches!(request, HistoryBlockRequest::Round(r) if r == zero));
                ready(Ok(available.then(|| history.clone())))
            },
        )
        .await;
        assert_eq!(result.is_ok(), available);
        assert_eq!(client.get_finalized_block(zero).await.is_some(), available);
    }

    // The other peer's proof interrupted the poll but must not advance
    // this peer's certificate cursor. Its duplicate now does so.
    Node::query_finality(
        &client,
        &recovery,
        peer,
        |request| {
            assert_eq!(request.after, Some(one));
            assert_eq!(request.certificates_after, None);
            ready(Ok(page))
        },
        |_| async { panic!("history already installed") },
    )
    .await
    .unwrap();

    let (waiting, query) = poll(Some(zero));
    let apply = async {
        waiting.await.unwrap();
        client
            .db()
            .write_with_expect(|ctx| client.application_processed_tx(ctx, one))
            .await;
    };
    timeout(Duration::from_secs(3), async {
        tokio::join!(query, apply).0.unwrap()
    })
    .await
    .unwrap();
    Node::query_finality(
        &client,
        &recovery,
        peer,
        |request| {
            assert_eq!(request.before, limit.next_expect());
            assert_eq!(request.after, Some(one));
            assert_eq!(request.certificates_after, Some(zero));
            ready(Ok(vote(limit)))
        },
        |_| async { panic!("unexpected history request") },
    )
    .await
    .unwrap();
    assert_eq!(client.get_finality_vote(peer).await, Some(limit));
}
