use bfte_consensus_core::Signature;
use bfte_consensus_core::bincode::{RPC_BINCODE_CONFIG, RPC_MESSAGE_BYTES_LIMIT, rpc_encoded_len};
use bfte_consensus_core::msg::{
    FINALITY_BATCH_LIMIT, FinalityVoteUpdate, WaitFinalityVoteResponse,
};
use bfte_consensus_core::peer::PeerIdx;
use bfte_consensus_core::signed::{Notarized, Signed};

use super::handle_finality_vote::bounded_response;

/// Sizing fixtures deliberately use dummy signatures: this checks pagination,
/// not certificate verification or legal quorum issuance.
#[test]
fn large_certificates_paginate_without_skipping_the_first_omitted_record() {
    let certificates: Vec<_> = (0..FINALITY_BATCH_LIMIT)
        .map(|round| {
            Notarized::new(
                FinalityVoteUpdate((round as u64).into()),
                (0..=u8::MAX).map(|idx| (PeerIdx::new(idx), Signature::ZERO)),
            )
        })
        .collect();
    let mut offset = 0;
    let mut pages = 0;
    while offset < certificates.len() {
        let page = bounded_response(
            certificates[offset..]
                .iter()
                .cloned()
                .map(|proof| (None, Some(proof))),
        );
        assert!(!page.certificates.is_empty());
        assert!(rpc_encoded_len(&page) <= RPC_MESSAGE_BYTES_LIMIT);
        let bytes = bincode::encode_to_vec(&page, RPC_BINCODE_CONFIG).unwrap();
        let (decoded, consumed): (WaitFinalityVoteResponse, _) =
            bincode::decode_from_slice(&bytes, RPC_BINCODE_CONFIG).unwrap();
        assert_eq!(consumed, bytes.len());
        for proof in decoded.certificates {
            assert_eq!(proof.inner.0.to_number(), offset as u64);
            offset += 1;
        }
        pages += 1;
    }
    assert_eq!(pages, 2);
}

#[test]
fn mixed_evidence_obeys_the_combined_record_limit() {
    let vote = Signed::new(FinalityVoteUpdate(0.into()), Signature::ZERO);
    let certificate = Notarized::new(vote.inner, [(PeerIdx::MIN, vote.sig)]);
    let page = bounded_response(
        (0..FINALITY_BATCH_LIMIT).map(|_| (Some(vote), Some(certificate.clone()))),
    );
    assert_eq!(
        page.updates.len() + page.certificates.len(),
        FINALITY_BATCH_LIMIT
    );
}
