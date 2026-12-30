use std::sync::Arc;

use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::num_peers::MAX_PEERS;
use bfte_consensus_core::peer::PeerSeckey;
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::timestamp::Timestamp;
use bfte_db::Database;

use super::{Consensus, OpenError};
use crate::tables::{cons_params, cons_params_schedule};

fn params(count: usize) -> ConsensusParams {
    let mut params = ConsensusParams::new_test_dummy();
    params.peers = PeerSet::new((0..count).map(|idx| {
        let mut bytes = [0; 32];
        bytes[..8].copy_from_slice(&(idx as u64).to_le_bytes());
        PeerSeckey::from(bytes).pubkey()
    }))
    .unwrap();
    params
}

#[test]
fn decoded_membership_capacity() {
    let accepted = params(MAX_PEERS);
    assert_eq!(
        ConsensusParams::from_raw(&accepted.to_raw()).unwrap(),
        accepted
    );
    assert_eq!(accepted.num_peers().total(), MAX_PEERS);
    assert_eq!(accepted.iter_peers().count(), MAX_PEERS);
    for (idx, peer) in accepted.iter_peers() {
        assert_eq!(accepted.find_peer_idx(peer), Some(idx));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn initialization_accepts_maximum_membership() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    assert!(matches!(
        Consensus::open(db.clone()).await,
        Err(OpenError::NotInitialized)
    ));
    let accepted = params(MAX_PEERS);
    let consensus = Consensus::init(&accepted, db, None).await.unwrap();
    assert_eq!(
        consensus.get_consensus_params(BlockRound::ZERO).await,
        accepted
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn scheduling_accepts_maximum_membership() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let initial = params(MAX_PEERS - 1);
    let consensus = Consensus::init(&initial, db.clone(), None).await.unwrap();
    db.write_with_expect(|ctx| {
        consensus.consensus_params_change_tx(
            ctx,
            BlockRound::ZERO,
            Timestamp::ZERO,
            params(MAX_PEERS).peers,
        )
    })
    .await;
    let scheduled = consensus.get_consensus_params(BlockRound::MAX).await;
    assert_eq!(scheduled.peers.len(), MAX_PEERS);
    assert_eq!(
        scheduled.apply_round,
        BlockRound::from(initial.consensus_params_schedulign_delay())
    );
    assert_eq!(
        consensus.get_consensus_params(BlockRound::ZERO).await,
        initial
    );
}

async fn schedule(consensus: &Consensus, round: u64, count: usize) {
    consensus
        .db()
        .write_with_expect(|ctx| {
            consensus.consensus_params_change_tx(
                ctx,
                round.into(),
                Timestamp::ZERO,
                params(count).peers,
            )
        })
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn last_membership_in_a_block_wins_after_reopen() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let initial = params(4);
    let consensus = Consensus::init(&initial, db.clone(), None).await.unwrap();
    schedule(&consensus, 0, 5).await;
    schedule(&consensus, 0, 3).await;
    drop(consensus);

    let consensus = Consensus::open(db).await.unwrap();
    let activation = initial.consensus_params_schedulign_delay();
    assert_eq!(
        consensus.get_round_params((activation - 1).into()).await,
        initial
    );
    let active = consensus.get_round_params(activation.into()).await;
    assert_eq!(active.peers, params(3).peers);
    assert_eq!(active.apply_round, activation.into());
    assert!(
        !consensus
            .has_pending_consensus_params_change(activation.into())
            .await
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn shorter_delay_cannot_overwrite_or_overtake_pending_membership() {
    use super::ctx::{ConsensusReadDbOps as _, ConsensusWriteDbOps as _};

    for smaller in [4, 3] {
        let db = Arc::new(Database::new_in_memory().await.unwrap());
        let initial = params(5);
        let consensus = Consensus::init(&initial, db.clone(), None).await.unwrap();
        let delay = initial.consensus_params_schedulign_delay();
        assert_eq!(delay, 37);
        schedule(&consensus, 0, smaller).await;
        schedule(&consensus, delay - 1, 6).await;

        // Supply the activated boundary directly: this fixture tests schedule
        // lookups, not the finality history that permits application progress.
        db.write_with_expect(|ctx| {
            ctx.update_finality_consensus((delay + 1).into())?;
            consensus.application_processed_tx(ctx, delay.into())
        })
        .await;
        let limit = delay + 32;
        let mut authenticated = Vec::new();
        for round in 0..limit {
            authenticated.push(consensus.get_round_params(round.into()).await);
        }
        schedule(&consensus, delay, 7).await;
        let intermediate = consensus.get_round_params(BlockRound::MAX).await;
        assert_eq!(intermediate.peers, params(7).peers);
        drop(consensus);

        let consensus = Consensus::open(db.clone()).await.unwrap();
        assert_eq!(consensus.authenticated_round_limit().await, limit.into());
        assert_eq!(
            consensus.get_round_params(BlockRound::MAX).await,
            intermediate
        );
        for (round, expected) in (0..limit).zip(&authenticated) {
            assert_eq!(&consensus.get_round_params(round.into()).await, expected);
        }
        schedule(&consensus, delay, 8).await;
        drop(consensus);

        db.read_with_expect(|ctx| {
            assert!(ctx.is_round_authenticated((limit - 1).into())?);
            assert!(!ctx.is_round_authenticated(limit.into())?);
            let table = ctx.open_table(&cons_params::TABLE)?;
            assert_eq!(
                table.get(&intermediate.hash())?.unwrap().value(),
                intermediate
            );
            Ok(())
        })
        .await;
        let consensus = Consensus::open(db).await.unwrap();
        let first = delay - 1 + delay;
        assert_eq!(intermediate.apply_round, (first + 1).into());
        for (round, expected) in (0..limit).zip(authenticated) {
            assert_eq!(consensus.get_round_params(round.into()).await, expected);
        }
        for (round, scheduled, count) in [
            (first - 1, 0, smaller),
            (first, delay - 1, 6),
            (first + 1, delay, 8),
        ] {
            let active = consensus.get_round_params(round.into()).await;
            assert_eq!(active.peers, params(count).peers);
            assert_eq!(active.schedule_round, scheduled.into());
            assert_eq!(
                active.apply_round,
                if scheduled == 0 { delay } else { round }.into()
            );
        }
        assert!(
            !consensus
                .has_pending_consensus_params_change((first + 1).into())
                .await
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_committee_is_not_normalized_on_decode_or_reopen() {
    use bfte_consensus_core::bincode::CONSENSUS_BINCODE_CONFIG;
    use bfte_consensus_core::consensus_params::{ConsensusParamsHash, ConsensusParamsRaw};
    use redb_bincode::TableDefinition;

    let initial = params(2);
    let a = initial.peers[0];
    let b = initial.peers[1];
    let mut oversized: Vec<_> = (0..=u8::MAX)
        .map(|n| PeerSeckey::from([n; 32]).pubkey())
        .collect();
    oversized.sort_unstable();
    let scheduled = BlockRound::from(initial.consensus_params_schedulign_delay());
    for (apply_round, peers) in [
        (BlockRound::ZERO, vec![]),
        (BlockRound::ZERO, vec![a, b, b, b]),
        (BlockRound::ZERO, vec![b, a]),
        (BlockRound::ZERO, oversized),
        (scheduled, vec![a, b, b, b]),
    ] {
        let legacy = (
            initial.consensus_params_format_version,
            initial.init_core_module_cons_version,
            initial.timestamp,
            initial.schedule_round,
            apply_round,
            initial.prev_mid_block,
            peers,
        );
        let bytes = bincode::encode_to_vec(&legacy, CONSENSUS_BINCODE_CONFIG).unwrap();
        let raw = ConsensusParamsRaw::from(bytes);
        assert!(ConsensusParams::from_raw(&raw).is_err());

        let db = Arc::new(Database::new_in_memory().await.unwrap());
        if apply_round != BlockRound::ZERO {
            drop(Consensus::init(&initial, db.clone(), None).await.unwrap());
        }
        let hash = raw.hash();
        type LegacyParams = (
            u8,
            bfte_consensus_core::ver::ConsensusVersion,
            Timestamp,
            BlockRound,
            BlockRound,
            Option<(BlockRound, bfte_consensus_core::block::BlockHash)>,
            Vec<bfte_consensus_core::peer::PeerPubkey>,
        );
        let table: TableDefinition<ConsensusParamsHash, LegacyParams> =
            TableDefinition::new("cons_params");
        db.write_with_expect(|ctx| {
            ctx.open_table(&table)?.insert(&hash, &legacy)?;
            ctx.open_table(&cons_params_schedule::TABLE)?
                .insert(&apply_round, &hash)?;
            Ok(())
        })
        .await;
        assert!(
            matches!(Consensus::open(db.clone()).await, Err(OpenError::InvalidStoredParams { hash: bad, .. }) if bad == hash)
        );
        assert!(matches!(
            Consensus::init(&initial, db.clone(), None).await,
            Err(super::InitError::StoredValidation {
                source: OpenError::InvalidStoredParams { hash: bad, .. },
            }) if bad == hash
        ));
        db.read_with_expect(|ctx| {
            assert_eq!(ctx.open_table(&table)?.get(&hash)?.unwrap().value(), legacy);
            Ok(())
        })
        .await;
    }

    let mut trailing = bincode::encode_to_vec(initial, CONSENSUS_BINCODE_CONFIG).unwrap();
    trailing.push(0);
    assert!(ConsensusParams::from_raw(&trailing.into()).is_err());
}
