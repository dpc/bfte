use std::sync::atomic::Ordering;

use bfte_db::Database;
use rand::Rng as _;
use rand::distributions::Alphanumeric;
use tracing::{info, warn};

use crate::{LOG_TARGET, Node, tables};

impl Node {
    pub async fn load_ui_pass_hash(db: &Database) -> Option<blake3::Hash> {
        let bytes = db
            .read_with_expect(|ctx| {
                let tbl = ctx.open_table(&tables::ui_pass_hash::TABLE)?;
                Ok(tbl.get(&())?.map(|g| g.value()))
            })
            .await;

        bytes.map(blake3::Hash::from_bytes)
    }

    pub(crate) async fn change_ui_pass_db_static(db: &Database, pass: &str) -> blake3::Hash {
        let pass_hash = blake3::hash(pass.as_bytes());
        db.write_with_expect(|ctx| {
            let mut tbl = ctx.open_table(&tables::ui_pass_hash::TABLE)?;
            tbl.insert(&(), pass_hash.as_bytes())?;
            Ok(())
        })
        .await;
        pass_hash
    }

    pub(crate) async fn change_ui_pass(&self, pass: &str) {
        let pass_hash = Self::change_ui_pass_db_static(self.db(), pass).await;

        *self.ui_pass_hash().lock().expect("Locking failed") = pass_hash;
        self.ui_pass_is_temporary().store(false, Ordering::SeqCst);

        info!(
            target: LOG_TARGET,
            "UI password changed"
        );
    }

    /// Get UI password hash, generating a temporary password if none exists
    /// Returns (hash, is_temporary)
    pub async fn get_or_generate_ui_pass_hash(
        db: &Database,
        force_ui_password: Option<&str>,
    ) -> (blake3::Hash, bool) {
        if let Some(force_ui_pass) = force_ui_password {
            (blake3::hash(force_ui_pass.as_bytes()), false)
        } else {
            Self::load_ui_pass_hash(db)
                .await
                .map(|h| (h, false))
                .unwrap_or_else(|| {
                    let pass = gen_random_pass();
                    warn!(target: LOG_TARGET, %pass, "Temporary UI password");
                    (blake3::hash(pass.as_bytes()), true)
                })
        }
    }
}

fn gen_random_pass() -> String {
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(10)
        .map(char::from)
        .collect()
}
