use bfte_consensus_core::block::{BlockHeader, BlockSeq};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::timestamp::Timestamp;
use bfte_node_ui::ConsensusHistoryEntry;

use super::render_explorer_page;

#[test]
fn explorer_renders_inspectable_history() {
    let params = ConsensusParams::new_test_dummy();
    let peer = PeerPubkey::from_bytes(std::array::from_fn(|index| index as u8));
    let mut valid = BlockHeader::new_dummy(4.into(), &params);
    valid.seq = BlockSeq::from(1);
    valid.payload_len = 42.into();
    valid.timestamp = Timestamp::from(1_704_067_200_123_456);
    let mut invalid = valid;
    invalid.round = 3.into();
    invalid.timestamp = Timestamp::from(u64::MAX);

    let history =
        [Some(valid), Some(invalid), None, None].map(|block_header| ConsensusHistoryEntry {
            round: 0.into(),
            block_header,
            signatory_peers: Vec::new(),
            timestamps: None,
        });
    let [mut block, mut bad_time, mut dummy_votes, mut empty] = history;
    block.round = valid.round;
    block.signatory_peers = vec![peer];
    bad_time.round = invalid.round;
    dummy_votes.round = 2.into();
    dummy_votes.signatory_peers = vec![peer];
    empty.round = 1.into();

    let page = render_explorer_page(&[block, bad_time, dummy_votes, empty]);
    let markup = page.clone().into_string();
    let rows: Vec<_> = markup
        .split_once("<tbody>")
        .unwrap()
        .1
        .split("<tr>")
        .skip(1)
        .collect();
    assert_eq!(rows.len(), 4);
    assert!(rows[0].contains("<summary>4</summary>"));
    assert!(rows[0].contains(&valid.hash().to_string()));
    assert!(rows[0].contains("2024-01-01T00:00:00.123456Z"));
    assert!(rows[0].contains("42B"));
    assert!(rows[0].contains("Block: 1"));
    assert!(rows[0].contains(&peer.to_short().to_string()));

    assert!(rows[1].contains("<summary>3</summary>"));
    assert!(rows[1].contains("Invalid timestamp"));

    assert!(rows[2].contains("<summary>2</summary>"));
    assert!(rows[2].contains("Dummy votes: 1"));
    assert!(rows[2].contains(&peer.to_short().to_string()));
    assert!(!rows[2].contains("Block hash"));

    assert!(rows[3].contains("<td>1</td>"));
    assert!(rows[3].contains('—'));
    assert!(!rows[3].contains("<details>"));
    assert!(
        render_explorer_page(&[])
            .into_string()
            .contains("No consensus history available.")
    );

    if let Some(path) = std::env::var_os("BFTE_EXPLORER_FIXTURE") {
        let fixture = crate::page::render_page_shell(
            crate::page::render_html_head("Consensus Explorer"),
            crate::page::render_page_navbar(crate::page::NavbarSelector::Explorer, []),
            page,
        );
        std::fs::write(path, fixture.into_string()).unwrap();
    }
}
