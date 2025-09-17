use std::sync::atomic::Ordering;

use bfte_db::Database;
use bincode::{Decode, Encode};
use rand::Rng as _;
use rand::distributions::Alphanumeric;
use tracing::{info, warn};

use crate::{LOG_TARGET, UiState, tables};

#[derive(Encode, Decode, Clone, Copy, PartialEq, PartialOrd)]
pub struct PassHash([u8; 32]);

#[derive(Encode, Decode, Clone, Copy, PartialEq, Eq)]
pub struct PassSalt([u8; 32]);

impl UiState {
    pub(crate) fn pass_hash(s: &str) -> PassHash {
        PassHash(*blake3::hash(s.trim().as_bytes()).as_bytes())
    }
    pub async fn load_ui_pass_hash(db: &Database) -> Option<PassHash> {
        db.read_with_expect(|ctx| {
            let tbl = ctx.open_table(&tables::ui_pass_hash::TABLE)?;
            Ok(tbl.get(&())?.map(|g| g.value()))
        })
        .await
        .map(|r| r.hash)
    }

    pub(crate) async fn change_ui_pass_db_static(db: &Database, pass: &str) -> PassHash {
        let hash = PassHash(*blake3::hash(pass.as_bytes()).as_bytes());
        db.write_with_expect(|ctx| {
            let mut tbl = ctx.open_table(&tables::ui_pass_hash::TABLE)?;
            tbl.insert(
                &(),
                &tables::UiPassRecord {
                    hash,
                    salt: PassSalt(Default::default()),
                },
            )?;
            Ok(())
        })
        .await;
        hash
    }

    pub(crate) async fn change_ui_pass(&self, pass: &str) {
        let pass_hash = Self::change_ui_pass_db_static(&self.db, pass).await;

        *self.ui_pass_hash.write().expect("Locking failed") = pass_hash;
        self.ui_pass_is_temporary.store(false, Ordering::SeqCst);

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
    ) -> (PassHash, bool) {
        if let Some(force_ui_pass) = force_ui_password {
            (
                PassHash(*blake3::hash(force_ui_pass.as_bytes()).as_bytes()),
                false,
            )
        } else {
            Self::load_ui_pass_hash(db)
                .await
                .map(|h| (h, false))
                .unwrap_or_else(|| {
                    let pass = gen_random_pass();
                    info!(target: LOG_TARGET, %pass, "Temporary UI password");
                    (PassHash(*blake3::hash(pass.as_bytes()).as_bytes()), true)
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
