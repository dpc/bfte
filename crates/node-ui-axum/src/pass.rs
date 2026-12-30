use std::sync::atomic::Ordering;

use bfte_db::Database;
use bincode::{Decode, Encode};
use rand::Rng as _;
use rand::distributions::Alphanumeric;
use tracing::info;

use crate::error::{RequestResult, WrongPasswordSnafu};
use crate::{LOG_TARGET, UiState, tables};

#[cfg(test)]
mod tests;

#[derive(Encode, Decode, Clone, Copy, PartialEq, PartialOrd)]
pub struct PassHash([u8; 32]);

#[derive(Encode, Decode, Clone, Copy, PartialEq, Eq)]
pub struct PassSalt([u8; 32]);

impl UiState {
    /// Hash a UI credential after ignoring leading and trailing Unicode
    /// whitespace.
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

    /// Enroll a permanent password once, using the current temporary
    /// credential.
    pub(crate) async fn enroll_ui_pass(&self, temporary: &str, pass: &str) -> RequestResult<()> {
        let _enrollment = self.ui_pass_enrollment.lock().await;
        if !self.is_ui_password_temporary() || Self::pass_hash(temporary) != self.ui_pass_hash() {
            return WrongPasswordSnafu.fail()?;
        }

        let hash = Self::pass_hash(pass);
        self.db
            .write_with_expect(|ctx| {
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

        *self.ui_pass_hash.write().expect("Locking failed") = hash;
        self.ui_pass_is_temporary.store(false, Ordering::SeqCst);

        info!(
            target: LOG_TARGET,
            "UI password changed"
        );
        Ok(())
    }

    /// Get UI password hash, generating a temporary password if none exists
    /// Returns (hash, is_temporary)
    pub async fn get_or_generate_ui_pass_hash(
        db: &Database,
        force_ui_password: Option<&str>,
    ) -> (PassHash, bool) {
        if let Some(force_ui_pass) = force_ui_password {
            (Self::pass_hash(force_ui_pass), false)
        } else {
            Self::load_ui_pass_hash(db)
                .await
                .map(|h| (h, false))
                .unwrap_or_else(|| {
                    let pass = gen_random_pass();
                    info!(target: LOG_TARGET, %pass, "Temporary UI password");
                    (Self::pass_hash(&pass), true)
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
