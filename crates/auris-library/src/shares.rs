//! Public share links: creation, lookup with expiry, revocation.

use auris_core::{Result, ShareKind, ShareLink};

use crate::Library;
use crate::store::known;

impl Library {
    // ---------- share links ----------

    /// Creates a share link. `expires_in_secs`: `None` = permanent.
    pub fn create_share(
        &self,
        kind: ShareKind,
        id: &str,
        title: &str,
        expires_in_secs: Option<i64>,
    ) -> Result<ShareLink> {
        let now = chrono::Utc::now().timestamp();
        let share = ShareLink {
            token: uuid::Uuid::new_v4().simple().to_string(),
            kind,
            id: id.to_string(),
            title: title.to_string(),
            created_at: now,
            expires_at: expires_in_secs.map(|d| now + d),
        };
        self.change(|c| Ok(c.put_share(&share)?))?;
        Ok(share)
    }

    /// All share links, most recent first.
    pub fn shares(&self) -> Vec<ShareLink> {
        let mut out = self.read(|v| v.shares());
        out.sort_by_key(|s| std::cmp::Reverse(s.created_at));
        out
    }

    /// Valid share link (not expired); expired links are purged.
    pub fn share(&self, token: &str) -> Option<ShareLink> {
        let share = self.read(|v| known(v.share(token)))?;
        if share.is_expired(chrono::Utc::now().timestamp()) {
            let _ = self.delete_share(token);
            return None;
        }
        Some(share)
    }

    /// Revokes a share link. Returns true if it existed.
    pub fn delete_share(&self, token: &str) -> Result<bool> {
        self.change(|c| Ok(c.remove_share(token)?))
    }
}
