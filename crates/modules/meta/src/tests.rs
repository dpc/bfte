use std::sync::Arc;

use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::citem::CItemRaw;
use bfte_consensus_core::module::ModuleId;
use bfte_consensus_core::peer::{PeerPubkey, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_module::effect::{CItemEffect, EffectKindExt as _};
use bfte_module::module::IModule;
use bfte_module::module::db::ModuleDatabase;

use crate::citem::MetaCitem;
use crate::effects::KeyValueConsensusEffect;
use crate::value_digest::ValueDigest;
use crate::{MetaModule, tables};

const KEY: u8 = 7;

#[tokio::test(flavor = "multi_thread")]
async fn oversized_submissions_preserve_pending_and_legacy_values_remain_replaceable() {
    let peer = peers()[0];
    let module = module(peer).await;
    module
        .propose_key_value(KEY, b"old".as_slice().into())
        .await
        .unwrap();
    let oversized: Arc<[u8]> =
        vec![1; bfte_consensus_core::bincode::RPC_MESSAGE_BYTES_LIMIT].into();
    assert!(
        module
            .propose_key_value(KEY, oversized.clone())
            .await
            .is_err()
    );
    assert_eq!(&*module.get_pending_proposals().await[&KEY], b"old");
    module
        .db
        .write_with_expect(|tx| {
            tx.open_table(&tables::pending_proposals::TABLE)?
                .insert(&KEY, &oversized)?;
            Ok(())
        })
        .await;
    let restarted = MetaModule::new(module.version, module.db, peer).await;
    assert_eq!(restarted.get_pending_proposals().await[&KEY], oversized);
    let mut rx = restarted.propose_citems_rx().await.unwrap();
    assert!(!rx.borrow().is_empty());
    restarted
        .propose_key_value(KEY, b"replacement".as_slice().into())
        .await
        .unwrap();
    assert_eq!(
        &*restarted.get_pending_proposals().await[&KEY],
        b"replacement"
    );
    assert_proposal(&rx.borrow_and_update(), b"replacement");
    assert_proposal(
        &restarted.propose_citems_rx().await.unwrap().borrow(),
        b"replacement",
    );
    assert!(!rx.has_changed().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn removal_rechecks_updates_using_only_surviving_votes() {
    let [a, b, c, d, e] = [1, 2, 3, 4, 5].map(|seed| PeerSeckey::from([seed; 32]).pubkey());
    let before = PeerSet::new([a, b, c, d, e]).unwrap();
    for (removed, voters, completes) in [
        (e, vec![a, b, c], true),
        (c, vec![a, b, c], false),
        (e, vec![a, b], false),
    ] {
        let module = module(a).await;
        for peer in [a, b, c, d] {
            let effects = apply_with_peers(&module, peer, &before, &proposal(b"X")).await;
            if peer == d {
                assert_effect(&effects, b"X");
            } else {
                assert!(effects.is_empty());
            }
        }
        assert!(module.get_votes_for_key(KEY).await.is_empty());
        for key in [KEY, KEY + 1] {
            module
                .propose_key_value(key, b"Y".as_slice().into())
                .await
                .unwrap();
            for &peer in &voters {
                assert!(
                    apply_with_peers(
                        &module,
                        peer,
                        &before,
                        &MetaCitem::ProposeValue {
                            key,
                            value: b"Y".as_slice().into()
                        },
                    )
                    .await
                    .is_empty()
                );
            }
        }
        assert!(
            apply_with_peers(&module, a, &before, &proposal(b"Y"))
                .await
                .is_empty()
        );
        assert!(
            module
                .propose_citems_rx()
                .await
                .unwrap()
                .borrow()
                .is_empty()
        );
        assert_eq!(&*module.get_consensus_values().await[&KEY], b"X");
        assert_eq!(module.get_consensus_values().await.len(), 1);
        assert_eq!(module.get_votes_for_key(KEY).await.len(), voters.len());
        let after = PeerSet::new([a, b, c, d, e].into_iter().filter(|p| *p != removed)).unwrap();
        remove_peer(&module, removed, &after).await;
        let values = module.get_consensus_values().await;
        assert_eq!(&*values[&KEY], if completes { b"Y" } else { b"X" });
        assert_eq!(values.len(), if completes { 2 } else { 1 });
        for key in [KEY, KEY + 1] {
            if completes {
                assert_eq!(&*values[&key], b"Y");
                assert!(module.get_votes_for_key(key).await.is_empty());
            } else {
                let votes = module.get_votes_for_key(key).await;
                assert_eq!(
                    votes.len(),
                    voters.iter().filter(|p| after.contains(p)).count()
                );
                for peer in voters.iter().filter(|p| after.contains(p)) {
                    assert_eq!(&*votes[peer], b"Y");
                }
            }
            module
                .db
                .write_with_expect(|tx| {
                    assert_eq!(
                        tx.open_table(&tables::pending_proposals::TABLE)?
                            .get(&key)?
                            .is_some(),
                        !completes
                    );
                    Ok(())
                })
                .await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn removal_rechecks_multiple_unset_keys_in_one_transaction() {
    let [a, b, c, d, removed] = [1, 2, 3, 4, 5].map(|seed| PeerSeckey::from([seed; 32]).pubkey());
    let module = module(d).await;
    let before = PeerSet::new([a, b, c, d, removed]).unwrap();
    for key in [7, 8, 9] {
        module
            .propose_key_value(key, b"X".as_slice().into())
            .await
            .unwrap();
        for peer in [a, b, if key == 9 { removed } else { c }] {
            module
                .db
                .write_with_expect_falliable(|tx| {
                    let effects = module.process_citem(
                        tx,
                        BlockRound::ZERO,
                        peer,
                        &before,
                        &MetaCitem::ProposeValue {
                            key,
                            value: b"X".as_slice().into(),
                        }
                        .encode_to_raw(),
                    )?;
                    assert!(effects.is_empty());
                    Ok(())
                })
                .await
                .unwrap();
        }
    }
    module
        .db
        .write_with_expect(|tx| {
            tx.open_table(&tables::key_value_votes::TABLE)?
                .insert(&(7, removed), &Arc::from(b"Y".as_slice()))?;
            Ok(())
        })
        .await;
    assert!(module.get_consensus_values().await.is_empty());
    let rx = module.propose_citems_rx().await.unwrap();
    assert_eq!(rx.borrow().len(), 3);
    remove_peer(&module, removed, &PeerSet::new([a, b, c, d]).unwrap()).await;
    assert!(matches!(
        sole_item(&rx.borrow()),
        MetaCitem::ApproveVote { key: 9, .. }
    ));
    let values = module.get_consensus_values().await;
    assert_eq!(values.len(), 2);
    for key in [7, 8] {
        assert_eq!(&*values[&key], b"X");
    }
    let votes = module.get_votes_for_key(7).await;
    assert!(votes.is_empty());
    assert!(module.get_votes_for_key(8).await.is_empty());
    assert_eq!(module.get_votes_for_key(9).await.len(), 2);
    module
        .db
        .write_with_expect(|tx| {
            let pending = tx.open_table(&tables::pending_proposals::TABLE)?;
            assert!(pending.get(&7)?.is_none());
            assert!(pending.get(&8)?.is_none());
            assert!(pending.get(&9)?.is_some());
            Ok(())
        })
        .await;
}

fn peers() -> [PeerPubkey; 4] {
    [1, 2, 3, 4].map(|seed| PeerSeckey::from([seed; 32]).pubkey())
}

async fn module(peer: PeerPubkey) -> MetaModule {
    let db = ModuleDatabase::new(
        ModuleId::new(1),
        Arc::new(Database::new_in_memory().await.unwrap()),
    );
    let version = ConsensusVersion::new(0, 0);
    db.write_with_expect(|tx| MetaModule::init_db_tx(tx, version))
        .await;
    MetaModule::new(version, db, peer).await
}

fn proposal(value: &[u8]) -> MetaCitem {
    MetaCitem::ProposeValue {
        key: KEY,
        value: value.into(),
    }
}

fn approval(peer: PeerPubkey, value: &[u8]) -> MetaCitem {
    MetaCitem::ApproveVote {
        key: KEY,
        peer_pubkey: peer,
        value_digest: ValueDigest::of(value),
    }
}

async fn apply(module: &MetaModule, peer: PeerPubkey, item: &MetaCitem) -> Vec<CItemEffect> {
    apply_with_peers(module, peer, &PeerSet::new(peers()).unwrap(), item).await
}

async fn apply_with_peers(
    module: &MetaModule,
    peer: PeerPubkey,
    peers: &PeerSet,
    item: &MetaCitem,
) -> Vec<CItemEffect> {
    module
        .db
        .write_with_expect_falliable(|tx| {
            module.process_citem(tx, BlockRound::ZERO, peer, peers, &item.encode_to_raw())
        })
        .await
        .unwrap()
}

/// Commit the transaction even on rejection, proving validation itself did not
/// mutate any metadata tables (rather than relying on transaction rollback).
async fn reject_unchanged(module: &MetaModule, peer: PeerPubkey, item: &MetaCitem) {
    module
        .db
        .write_with_expect(|tx| {
            let votes = tx
                .open_table(&tables::key_value_votes::TABLE)?
                .range(..)?
                .map(|entry| entry.map(|(k, v)| (k.value(), v.value())))
                .collect::<Result<Vec<_>, _>>()?;
            let values = tx
                .open_table(&tables::consensus_values::TABLE)?
                .range(..)?
                .map(|entry| entry.map(|(k, v)| (k.value(), v.value())))
                .collect::<Result<Vec<_>, _>>()?;
            let pending = tx
                .open_table(&tables::pending_proposals::TABLE)?
                .range(..)?
                .map(|entry| entry.map(|(k, v)| (k.value(), v.value())))
                .collect::<Result<Vec<_>, _>>()?;
            assert!(
                module
                    .process_citem(
                        tx,
                        BlockRound::ZERO,
                        peer,
                        &PeerSet::new(peers()).unwrap(),
                        &item.encode_to_raw()
                    )
                    .is_err()
            );
            assert_eq!(
                votes,
                tx.open_table(&tables::key_value_votes::TABLE)?
                    .range(..)?
                    .map(|entry| entry.map(|(k, v)| (k.value(), v.value())))
                    .collect::<Result<Vec<_>, _>>()?
            );
            assert_eq!(
                values,
                tx.open_table(&tables::consensus_values::TABLE)?
                    .range(..)?
                    .map(|entry| entry.map(|(k, v)| (k.value(), v.value())))
                    .collect::<Result<Vec<_>, _>>()?
            );
            assert_eq!(
                pending,
                tx.open_table(&tables::pending_proposals::TABLE)?
                    .range(..)?
                    .map(|entry| entry.map(|(k, v)| (k.value(), v.value())))
                    .collect::<Result<Vec<_>, _>>()?
            );
            Ok(())
        })
        .await;
}

async fn acquire(module: &MetaModule) -> MetaCitem {
    let rx = module.propose_citems_rx().await.unwrap();
    sole_item(&rx.borrow())
}

fn assert_proposal(items: &[CItemRaw], expected: &[u8]) {
    let MetaCitem::ProposeValue { key, value } = sole_item(items) else {
        panic!("expected a full proposal");
    };
    assert_eq!(key, KEY);
    assert_eq!(&*value, expected);
}

fn sole_item(items: &[CItemRaw]) -> MetaCitem {
    assert_eq!(items.len(), 1);
    bfte_consensus_core::proposal::check_module_citem(&items[0]).unwrap();
    MetaCitem::decode_from_raw(&items[0]).unwrap()
}

fn assert_effect(effects: &[CItemEffect], value: &[u8]) {
    assert_eq!(effects.len(), 1);
    let effect = KeyValueConsensusEffect::decode(&effects[0]).unwrap();
    assert_eq!(effect.key, KEY);
    assert_eq!(&*effect.value, value);
}

#[test]
fn approval_roundtrip() {
    let item = approval(peers()[0], b"X");
    let raw = item.encode_to_raw();
    let MetaCitem::ApproveVote {
        key,
        peer_pubkey,
        value_digest,
    } = MetaCitem::decode_from_raw(&raw).unwrap()
    else {
        panic!("expected approval")
    };
    assert_eq!(key, KEY);
    assert_eq!(peer_pubkey, peers()[0]);
    assert_eq!(value_digest, ValueDigest::of(b"X"));
    assert_eq!(
        bincode::encode_to_vec(
            value_digest,
            bfte_consensus_core::bincode::CONSENSUS_BINCODE_CONFIG
        )
        .unwrap()
        .len(),
        32
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn matching_approvals_reach_three_of_four_and_cleared_reference_rejects() {
    let [a, b, c, d] = peers();
    let module = module(b).await;
    assert!(apply(&module, a, &proposal(b"X")).await.is_empty());
    module
        .propose_key_value(KEY, b"X".as_slice().into())
        .await
        .unwrap();
    let item = acquire(&module).await;
    assert!(matches!(item, MetaCitem::ApproveVote { .. }));
    assert!(apply(&module, b, &item).await.is_empty());
    assert_eq!(&*module.get_votes_for_key(KEY).await[&b], b"X");
    assert_effect(&apply(&module, c, &item).await, b"X");
    assert_eq!(&*module.get_consensus_values().await[&KEY], b"X");
    assert!(module.get_votes_for_key(KEY).await.is_empty());
    reject_unchanged(&module, d, &item).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_approvals_preserve_pending_and_reacquire_the_intended_value() {
    let [a, b, c, _] = peers();
    for local in [b, c] {
        let module = module(local).await;
        apply(&module, a, &proposal(b"X")).await;
        module
            .propose_key_value(KEY, b"X".as_slice().into())
            .await
            .unwrap();
        let rx = module.propose_citems_rx().await.unwrap();
        let stale = sole_item(&rx.borrow());
        assert!(matches!(stale, MetaCitem::ApproveVote { .. }));
        apply(&module, a, &proposal(b"Y")).await;
        assert_proposal(&rx.borrow(), b"X");
        reject_unchanged(&module, b, &stale).await;
        reject_unchanged(&module, c, &stale).await;
        let votes = module.get_votes_for_key(KEY).await;
        assert_eq!(votes.len(), 1);
        assert_eq!(&*votes[&a], b"Y");
        assert!(module.get_consensus_values().await.is_empty());
        let fresh = acquire(&module).await;
        assert!(matches!(&fresh, MetaCitem::ProposeValue { value, .. } if &**value == b"X"));
        assert!(apply(&module, b, &fresh).await.is_empty());
        assert!(apply(&module, c, &approval(b, b"X")).await.is_empty());
        assert_effect(&apply(&module, a, &approval(b, b"X")).await, b"X");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_changed_and_restored_references_are_value_based() {
    let [a, b, _, _] = peers();
    for (x, y) in [(b"X".as_slice(), b"Y".as_slice()), (b"", b"Y"), (b"X", b"")] {
        let module = module(b).await;
        let item = approval(a, x);
        reject_unchanged(&module, b, &item).await;
        apply(&module, a, &proposal(x)).await;
        apply(&module, a, &proposal(y)).await;
        reject_unchanged(&module, b, &item).await;
        apply(&module, a, &proposal(x)).await;
        assert!(apply(&module, b, &item).await.is_empty());
        assert_eq!(&*module.get_votes_for_key(KEY).await[&b], x);
    }
}

async fn remove_peer(module: &MetaModule, peer: PeerPubkey, after: &PeerSet) {
    use bfte_module::effect::ModuleCItemEffect;
    use bfte_module_consensus_ctrl::effects::RemovePeerEffect;

    module
        .db
        .write_with_expect_falliable(|tx| {
            module.process_effects(
                tx,
                after,
                &[ModuleCItemEffect::new(
                    bfte_module_consensus_ctrl::KIND,
                    RemovePeerEffect { peer }.encode(),
                )],
            )
        })
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn in_flight_approval_settles_without_consuming_a_replacement() {
    let [a, b, c, _] = peers();
    let module = module(c).await;
    for peer in [a, b] {
        apply(&module, peer, &proposal(b"X")).await;
    }
    module
        .propose_key_value(KEY, b"X".as_slice().into())
        .await
        .unwrap();
    let approval = acquire(&module).await;
    assert!(matches!(approval, MetaCitem::ApproveVote { .. }));
    module
        .propose_key_value(KEY, b"Y".as_slice().into())
        .await
        .unwrap();
    assert_effect(&apply(&module, c, &approval).await, b"X");
    assert_eq!(&*module.get_consensus_values().await[&KEY], b"X");
    assert_eq!(&*module.get_pending_proposals().await[&KEY], b"Y");
    assert_proposal(&module.propose_citems_rx().await.unwrap().borrow(), b"Y");
}

#[tokio::test(flavor = "multi_thread")]
async fn removal_settlement_preserves_only_uncast_competing_requests() {
    let [a, b, c, d] = peers();
    let e = PeerSeckey::from([5; 32]).pubkey();
    let before = PeerSet::new([a, b, c, d, e]).unwrap();
    for cast in [false, true] {
        let module = module(d).await;
        module
            .propose_key_value(KEY, b"Y".as_slice().into())
            .await
            .unwrap();
        if cast {
            apply_with_peers(&module, d, &before, &proposal(b"Y")).await;
        }
        for peer in [a, b, c] {
            apply_with_peers(&module, peer, &before, &proposal(b"X")).await;
        }
        let rx = module.propose_citems_rx().await.unwrap();
        remove_peer(&module, e, &PeerSet::new(peers()).unwrap()).await;
        assert_eq!(&*module.get_consensus_values().await[&KEY], b"X");
        if cast {
            assert!(module.get_pending_proposals().await.is_empty());
            assert!(rx.borrow().is_empty());
        } else {
            assert_eq!(&*module.get_pending_proposals().await[&KEY], b"Y");
            assert_proposal(&rx.borrow(), b"Y");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rejoining_peer_must_vote_again_even_without_intervening_settlement() {
    let [a, b, c, d] = peers();
    let e = PeerSeckey::from([5; 32]).pubkey();
    let all = PeerSet::new([a, b, c, d, e]).unwrap();
    for initial in [0, 2, 3] {
        let module = module(d).await;
        apply_with_peers(&module, e, &all, &proposal(b"Y")).await;
        module
            .propose_key_value(KEY, b"Y".as_slice().into())
            .await
            .unwrap();
        let rx = module.propose_citems_rx().await.unwrap();
        assert!(matches!(
            sole_item(&rx.borrow()),
            MetaCitem::ApproveVote { .. }
        ));
        for peer in &peers()[..initial] {
            apply_with_peers(&module, *peer, &all, &proposal(b"X")).await;
        }
        remove_peer(&module, e, &PeerSet::new(peers()).unwrap()).await;
        assert_proposal(&rx.borrow(), b"Y");
        if initial == 2 {
            assert_effect(&apply(&module, c, &proposal(b"X")).await, b"X");
        }
        for peer in [a, b, c] {
            assert!(
                apply_with_peers(&module, peer, &all, &proposal(b"Y"))
                    .await
                    .is_empty()
            );
        }
        assert_eq!(module.get_votes_for_key(KEY).await.len(), 3);
        assert_effect(
            &apply_with_peers(&module, e, &all, &proposal(b"Y")).await,
            b"Y",
        );
        assert!(rx.borrow().is_empty());
        assert!(module.get_pending_proposals().await.is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn self_removal_does_not_reactivate_cast_requests() {
    let [a, b, c, d] = peers();
    for replace in [false, true] {
        let module = module(d).await;
        module
            .propose_key_value(KEY, b"X".as_slice().into())
            .await
            .unwrap();
        apply(&module, d, &proposal(b"X")).await;
        if replace {
            module
                .propose_key_value(KEY, b"Y".as_slice().into())
                .await
                .unwrap();
        }
        let rx = module.propose_citems_rx().await.unwrap();
        remove_peer(&module, d, &PeerSet::new([a, b, c]).unwrap()).await;
        assert!(module.get_votes_for_key(KEY).await.is_empty());
        if replace {
            assert_proposal(&rx.borrow(), b"Y");
        } else {
            assert!(module.get_pending_proposals().await.is_empty());
            assert!(rx.borrow().is_empty());
        }
    }
}
