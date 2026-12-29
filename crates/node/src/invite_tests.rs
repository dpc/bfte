use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::{
    FinalityVoteUpdate, WaitFinalityVoteResponse, WaitNotarizedBlockResponse,
};
use bfte_consensus_core::peer::{PeerIdx, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::signed::{Notarized, Signable as _, Signed};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_node_core::address::{IrohAddress, PeerAddress};

use crate::invite::generate_invite;

/// Real consensus transitions feeding the production invite assembler.
struct Fixture {
    /// Initialized single-member consensus.
    consensus: Consensus,
    /// Member authenticating notarization and finality.
    key: PeerSeckey,
}

impl Fixture {
    async fn new() -> Self {
        let key = PeerSeckey::generate();
        let params = ConsensusParams {
            prev_mid_block: None,
            peers: PeerSet::new(vec![key.pubkey()]).unwrap(),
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
        Self { consensus, key }
    }

    async fn notarize(&self, dummy: bool) -> BlockHeader {
        let (round, params) = self.consensus.get_current_round_and_params().await;
        let block = if dummy {
            BlockHeader::new_dummy(round, &params)
        } else {
            BlockHeader::builder()
                .consensus_params(&params)
                .round(round)
                .payload(&BlockPayloadRaw::empty())
                .timestamp(Timestamp::ZERO)
                .maybe_prev(self.consensus.get_prev_notarized_block(round).await)
                .build()
        };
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
        block
    }

    async fn finalize(&self, block: BlockHeader) {
        self.consensus
            .process_finality_vote_update_response(
                self.key.pubkey(),
                WaitFinalityVoteResponse {
                    updates: vec![Signed::new_sign(FinalityVoteUpdate(block.round), self.key)],
                    certificates: vec![],
                },
            )
            .await
            .unwrap();
        assert_eq!(
            self.consensus.get_finality_consensus().await,
            Some(block.round.next_expect())
        );
    }

    async fn assert_pin(&self, block: Option<BlockHeader>) {
        let address = PeerAddress::Iroh(IrohAddress::from_bytes(self.key.pubkey().to_bytes()));
        let invite = generate_invite(&self.consensus, address).await;
        assert_eq!(invite.pin, block.map(|block| (block.round, block.hash())));
        assert_eq!(invite.address, address);
        assert_eq!(
            invite.init_params,
            self.consensus.get_init_params_hash_and_len().await
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn invite_without_activated_finality_has_no_pin() {
    let fixture = Fixture::new().await;
    assert_eq!(fixture.consensus.get_finality_consensus().await, None);
    fixture.assert_pin(None).await;
    fixture.notarize(false).await;
    assert_eq!(fixture.consensus.get_finality_consensus().await, None);
    fixture.assert_pin(None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn invite_pins_finalized_round_zero() {
    let fixture = Fixture::new().await;
    let block = fixture.notarize(false).await;
    assert_eq!(block.round, BlockRound::ZERO);
    fixture.finalize(block).await;
    fixture.assert_pin(Some(block)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn invite_pins_latest_finalized_real_block_across_dummy_gaps() {
    let fixture = Fixture::new().await;
    for _ in 0..5 {
        fixture.notarize(true).await;
    }
    let first = fixture.notarize(false).await;
    assert_eq!(first.round, BlockRound::new(5));
    fixture.finalize(first).await;
    fixture.assert_pin(Some(first)).await;
    for _ in 0..2 {
        fixture.notarize(true).await;
    }
    let latest = fixture.notarize(false).await;
    assert_eq!(latest.round, BlockRound::new(8));
    fixture.assert_pin(Some(first)).await;
    fixture.finalize(latest).await;
    fixture.assert_pin(Some(latest)).await;
    fixture.notarize(false).await;
    fixture.assert_pin(Some(latest)).await;
}
