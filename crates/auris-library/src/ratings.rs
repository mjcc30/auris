//! Ratings of songs, albums and artists (#1086), by id: 1 to 5.

use std::collections::BTreeMap;

use auris_core::{MutexExt, Result};

use crate::{Library, TREE_RATINGS, se};

impl Library {
    /// Every rating, for the serializers and the backup.
    pub fn ratings(&self) -> BTreeMap<String, u8> {
        let tree = self.tree(TREE_RATINGS);
        tree.iter()
            .flatten()
            .filter_map(|(id, v)| Some((String::from_utf8(id.to_vec()).ok()?, *v.first()?)))
            .collect()
    }

    /// 0 removes the rating.
    pub fn set_rating(&self, id: &str, rating: u8) -> Result<()> {
        // each rating is a record of its own: only `regroup` could undo this one
        let _keeping = self.covers.keeping.lock_or_recover();
        let tree = self.tree(TREE_RATINGS);
        match rating {
            // nothing to remove: no write, a full disk must not refuse it
            0 if !tree.contains_key(id).map_err(se)? => return Ok(()),
            0 => tree.remove(id),
            rating => tree.insert(id, &[rating.min(5)]),
        }
        .map_err(se)?;
        Ok(())
    }

    /// Replaces the ratings (backup restore).
    pub fn restore_ratings(&self, ratings: &BTreeMap<String, u8>) -> Result<()> {
        for id in self
            .ratings()
            .keys()
            .filter(|id| !ratings.contains_key(*id))
        {
            self.set_rating(id, 0)?;
        }
        for (id, rating) in ratings {
            self.set_rating(id, *rating)?;
        }
        Ok(())
    }
}
