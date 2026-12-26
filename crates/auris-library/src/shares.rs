//! Public share links: creation, lookup with expiry, revocation.

use auris_core::{MutexExt, Result, ShareKind, ShareLink};

use crate::{Library, TREE_SHARES, dec, enc, se};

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
        self.tree(TREE_SHARES)
            .insert(share.token.as_bytes(), enc(&share)?)
            .map_err(se)?;
        Ok(share)
    }

    /// All share links, most recent first.
    pub fn shares(&self) -> Vec<ShareLink> {
        let mut out: Vec<ShareLink> = self
            .tree(TREE_SHARES)
            .iter()
            .filter_map(|r| r.ok())
            .filter_map(|(_, v)| dec::<ShareLink>(&v).ok())
            .collect();
        out.sort_by_key(|s| std::cmp::Reverse(s.created_at));
        out
    }

    /// Valid share link (not expired); expired links are purged.
    pub fn share(&self, token: &str) -> Option<ShareLink> {
        let tree = self.tree(TREE_SHARES);
        let raw = tree.get(token.as_bytes()).ok()??;
        let share: ShareLink = dec(&raw).ok()?;
        if share.is_expired(chrono::Utc::now().timestamp()) {
            let _ = tree.remove(token.as_bytes());
            return None;
        }
        Some(share)
    }

    /// Revokes a share link. Returns true if it existed.
    pub fn delete_share(&self, token: &str) -> Result<bool> {
        // `regroup` must not write a revoked link again
        let _keeping = self.covers.keeping.lock_or_recover();
        Ok(self
            .tree(TREE_SHARES)
            .remove(token.as_bytes())
            .map_err(se)?
            .is_some())
    }

    /// Adds/replaces share links (backup restore).
    pub fn restore_shares(&self, ss: &[ShareLink]) -> Result<()> {
        let _keeping = self.covers.keeping.lock_or_recover();
        for s in ss {
            self.tree(TREE_SHARES)
                .insert(s.token.as_bytes(), enc(s)?)
                .map_err(se)?;
        }
        Ok(())
    }
}
