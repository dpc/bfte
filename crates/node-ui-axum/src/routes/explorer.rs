use axum::extract::State;
use axum::response::IntoResponse;
use bfte_node_ui::ConsensusHistoryEntry;
use maud::{Markup, html};
use snafu::ResultExt as _;
use time::format_description::well_known::Rfc3339;

use crate::ArcUiState;
use crate::error::{OtherSnafu, RequestResult};
use crate::misc::Maud;
use crate::page::NavbarSelector;

#[cfg(test)]
mod tests;

pub async fn get(state: State<ArcUiState>) -> RequestResult<impl IntoResponse> {
    let history = state
        .node_expect()
        .node_api
        .get_consensus_history(1000)
        .await
        .context(OtherSnafu)?;

    let content = render_explorer_page(&history);
    Ok(Maud(
        state
            .render_html_page(
                Some(NavbarSelector::Explorer),
                "Consensus Explorer",
                content,
            )
            .await,
    ))
}

fn render_explorer_page(history: &[ConsensusHistoryEntry]) -> Markup {
    html! {
        div {
            h2 { "Consensus Explorer" }
            p { "Showing last " (history.len()) " consensus rounds" }

            section {
                h3 id="explorer-history-heading" { "Consensus History" }
                @if history.is_empty() {
                    p { "No consensus history available." }
                } @else {
                    p { "Expand a round to inspect available block and signer details." }
                    p { "Dummy votes are local observations, not a round outcome; older votes may be pruned." }
                    div class="overflow-auto" tabindex="0" role="region" aria-labelledby="explorer-history-heading" {
                        table class="m-explorerHistory" {
                            thead {
                                tr {
                                    th scope="col" { "Round" }
                                    th scope="col" { "Time" }
                                    th scope="col" { "Notarization" }
                                    th scope="col" { "Finalization" }
                                    th scope="col" { "Payload Size" }
                                    th scope="col" { "Signatures" }
                                }
                            }
                            tbody {
                                @for entry in history {
                                    (render_history_row(entry))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn render_history_row(entry: &ConsensusHistoryEntry) -> Markup {
    let header = entry.block_header.as_ref();
    let datetime = header.and_then(|header| header.timestamp.to_datetime());
    let peers = &entry.signatory_peers;
    let round = entry.round.to_number();

    html! {
        tr {
            td {
                @if header.is_some() || !peers.is_empty() {
                    details {
                        summary { (round) }
                        dl {
                            @if let Some(header) = header {
                                dt { "Block hash" }
                                dd { (header.hash()) }
                                dt { "Timestamp" }
                                dd {
                                    @if let Some(timestamp) = datetime.and_then(|dt| dt.format(&Rfc3339).ok()) {
                                        (timestamp)
                                    } @else {
                                        "Invalid timestamp"
                                    }
                                }
                            }
                            @if !peers.is_empty() {
                                dt { (if header.is_some() { "Block signers" } else { "Dummy voters" }) }
                                dd {
                                    @for (index, peer) in peers.iter().enumerate() {
                                        @if index != 0 { ", " }
                                        (peer.to_short())
                                    }
                                }
                            }
                        }
                    }
                } @else {
                    (round)
                }
            }
            td {
                @if let Some(datetime) = datetime {
                    (format!("{}:{:02}:{:02}", datetime.hour(), datetime.minute(), datetime.second()))
                } @else if header.is_some() {
                    "Invalid"
                }
            }
            td class="text-right" {
                @if let Some(micros) = entry.timestamps.as_ref().and_then(|ts| ts.notarization_time_micros()) {
                    (format!("{micros}μs"))
                }
            }
            td class="text-right" {
                @if let Some(micros) = entry.timestamps.as_ref().and_then(|ts| ts.finalization_time_micros()) {
                    (format!("{micros}μs"))
                }
            }
            td class="text-right" {
                @if let Some(header) = header.filter(|header| !header.is_dummy()) {
                    (format!("{}B", header.payload_len.to_number()))
                }
            }
            td class="text-right" {
                @if header.is_some() {
                    "Block: " (peers.len())
                } @else if !peers.is_empty() {
                    "Dummy votes: " (peers.len())
                } @else {
                    "—"
                }
            }
        }
    }
}
