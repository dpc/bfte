use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bfte_consensus_core::bincode::RPC_MESSAGE_BYTES_LIMIT;
use bfte_consensus_core::citem::CItemRaw;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_module::module::config::ModuleConfig;

use super::*;

struct TestModule {
    proposals: watch::Receiver<Vec<CItemRaw>>,
    /// Number of times callers request the proposal receiver.
    receiver_requests: Arc<AtomicUsize>,
}

#[async_trait::async_trait]
impl IModule for TestModule {
    async fn propose_citems_rx(&self) -> Option<watch::Receiver<Vec<CItemRaw>>> {
        self.receiver_requests.fetch_add(1, Ordering::Relaxed);
        Some(self.proposals.clone())
    }
}

async fn install(
    modules: &SharedModules,
    id: u32,
    items: Vec<CItemRaw>,
) -> (watch::Sender<Vec<CItemRaw>>, Arc<AtomicUsize>) {
    let (tx, proposals) = watch::channel(items);
    let receiver_requests = Arc::new(AtomicUsize::new(0));
    modules.write().await.insert(
        ModuleId::new(id),
        DynModuleWithConfig {
            config: ModuleConfig {
                kind: ModuleKind::new(id),
                version: ConsensusVersion::new(0, 0),
            },
            inner: Arc::new(TestModule {
                proposals,
                receiver_requests: Arc::clone(&receiver_requests),
            }),
        },
    );
    (tx, receiver_requests)
}

fn item(bytes: usize) -> CItemRaw {
    CItemRaw(vec![42; bytes].into())
}

#[tokio::test]
async fn unfit_module_does_not_hide_fit_module_or_consume_snapshots() {
    let modules = SharedModules::new();
    let (oversized, _) = install(&modules, 0, vec![item(RPC_MESSAGE_BYTES_LIMIT)]).await;
    let first = item(600_000);
    let skipped = CItemRaw(vec![43; 600_000].into());
    let last = item(42);
    let (fit, _) = install(&modules, 1, vec![first.clone(), skipped, last.clone()]).await;
    let weak = modules.downgrade();
    let selected = tokio::time::timeout(Duration::from_secs(1), weak.wait_consensus_proposal(None))
        .await
        .unwrap();
    let [
        CItem::PeerCItem(first_selected),
        CItem::PeerCItem(last_selected),
    ] = selected.as_slice()
    else {
        panic!("expected exactly two peer items");
    };
    assert_eq!(first_selected.module_id(), ModuleId::new(1));
    assert_eq!(last_selected.module_id(), ModuleId::new(1));
    assert!(first_selected.inner().0.as_ref() == first.0.as_ref());
    assert!(last_selected.inner().0.as_ref() == last.0.as_ref());
    assert_eq!(oversized.borrow().len(), 1);
    assert_eq!(fit.borrow().len(), 3);
}

#[tokio::test]
async fn all_unfit_waits_and_replacement_wakes_without_recreating_subscription() {
    let modules = SharedModules::new();
    let (tx, receiver_requests) = install(&modules, 0, vec![item(RPC_MESSAGE_BYTES_LIMIT)]).await;
    let weak = modules.downgrade();
    let waiting = weak.wait_consensus_proposal(None);
    tokio::pin!(waiting);
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut waiting)
            .await
            .is_err()
    );
    let replacement = item(42);
    assert_eq!(receiver_requests.load(Ordering::Relaxed), 1);
    tx.send_replace(vec![replacement.clone()]);
    let selected = tokio::time::timeout(Duration::from_secs(1), &mut waiting)
        .await
        .unwrap();
    assert_eq!(receiver_requests.load(Ordering::Relaxed), 1);
    let [CItem::PeerCItem(selected)] = selected.as_slice() else {
        panic!("expected exactly one peer item after replacement");
    };
    assert_eq!(selected.module_id(), ModuleId::new(0));
    assert!(selected.inner().0.as_ref() == replacement.0.as_ref());
    assert_eq!(tx.borrow().len(), 1);
}

#[tokio::test]
async fn packs_all_ready_modules_on_wake_and_initial_scan() {
    let modules = SharedModules::new();
    let (a, _) = install(&modules, 1, vec![]).await;
    let (b, _) = install(&modules, 3, vec![]).await;
    let weak = modules.downgrade();
    let waiting = weak.wait_consensus_proposal(None);
    tokio::pin!(waiting);
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut waiting)
            .await
            .is_err()
    );
    a.send_replace(vec![item(42)]);
    b.send_replace(vec![item(43)]);
    let selected = tokio::time::timeout(Duration::from_secs(1), waiting)
        .await
        .unwrap();
    let ids = |items: Vec<CItem>| {
        items
            .into_iter()
            .map(|item| match item {
                CItem::PeerCItem(module) => module.module_id(),
                _ => panic!("unexpected transaction"),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(selected), [1, 3].map(ModuleId::new));

    let rotated = tokio::time::timeout(
        Duration::from_secs(1),
        weak.wait_consensus_proposal(Some(ModuleId::new(2))),
    )
    .await
    .unwrap();
    assert_eq!(ids(rotated), [3, 1].map(ModuleId::new));
}
