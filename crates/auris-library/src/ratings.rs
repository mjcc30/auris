//! Ratings of songs, albums and artists (#1086), by id: 1 to 5.

use std::collections::BTreeMap;

use auris_core::Result;

use crate::Library;

impl Library {
    /// Every rating, for the serializers and the backup.
    pub fn ratings(&self) -> BTreeMap<String, u8> {
        self.read(|v| v.ratings())
    }

    /// 0 removes the rating; without one, a full disk does not refuse it.
    pub fn set_rating(&self, id: &str, rating: u8) -> Result<()> {
        self.change(|c| Ok(c.set_rating(id, rating.min(5))?))
    }
}
