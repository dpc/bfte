use std::time::Duration;

use bfte_consensus_core::block::BlockRound;
use tokio::sync::watch;
use tokio::time::{Instant, sleep};

use super::wait_for_app_ack;

#[tokio::test(start_paused = true)]
async fn sustained_round_activity_does_not_extend_the_post_submit_deadline() {
    let (_ack_tx, ack_rx) = watch::channel(BlockRound::from(0));
    let (round_tx, round_rx) = watch::channel((BlockRound::from(0), false));
    let updates = tokio::spawn(async move {
        for round in 1..=10 {
            sleep(Duration::from_millis(300)).await;
            round_tx.send_replace((BlockRound::from(round), false));
        }
    });

    let start = Instant::now();
    wait_for_app_ack(ack_rx, round_rx).await;
    assert_eq!(start.elapsed(), Duration::from_secs(2));
    assert!(!updates.is_finished());
}

#[tokio::test(start_paused = true)]
async fn the_quiet_period_restarts_when_the_app_acknowledges_a_round() {
    let (ack_tx, ack_rx) = watch::channel(BlockRound::from(0));
    let (_round_tx, round_rx) = watch::channel((BlockRound::from(0), false));
    let updates = tokio::spawn(async move {
        sleep(Duration::from_millis(300)).await;
        ack_tx.send_replace(BlockRound::from(1));
        sleep(Duration::from_secs(5)).await;
    });

    let start = Instant::now();
    wait_for_app_ack(ack_rx, round_rx).await;
    assert_eq!(start.elapsed(), Duration::from_millis(700));
    assert!(!updates.is_finished());
}
