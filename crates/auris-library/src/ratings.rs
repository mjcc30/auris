//! Ratings of songs, albums and artists (#1086), by id: 1 to 5.

use std::collections::BTreeMap;

use auris_core::Result;

use crate::{Library, TREE_RATINGS, se};

fn record(rating: u8) -> Option<Vec<u8>> {
    (rating > 0).then(|| vec![rating.min(5)])
}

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
        let _keeping = self.keeping();
        let tree = self.tree(TREE_RATINGS);
        // nothing to remove: no write, a full disk must not refuse it
        if rating == 0 && !tree.contains_key(id).map_err(se)? {
            return Ok(());
        }
        tree.save([(id, record(rating))])
    }

    /// Replaces the ratings (backup restore).
    pub fn restore_ratings(&self, ratings: &BTreeMap<String, u8>) -> Result<()> {
        let _keeping = self.keeping();
        let mut records = self.ratings();
        records.values_mut().for_each(|rating| *rating = 0);
        records.extend(ratings.clone());
        let records = records.into_iter().map(|(id, r)| (id, record(r)));
        self.tree(TREE_RATINGS).save(records)
    }
}
