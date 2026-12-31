//! Everything the user made, in one value: the backup, the daily copy and the
//! conversion of the database share it (#1166).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    Album, AppQueue, Artist, Bookmark, Favorites, HistoryEntry, Pins, Playlist, ShareKind,
    ShareLink, SkipEntry, Track,
};

/// What a scan cannot make again. The ids are random, so a list of ids alone is
/// useless on a new install (#1165): the records they name come with them, each
/// with its address or its key.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UserData {
    pub favorites: Favorites,
    pub pins: Pins,
    pub playlists: Vec<Playlist>,
    /// Oldest first.
    pub history: Vec<HistoryEntry>,
    /// Oldest first.
    pub skips: Vec<SkipEntry>,
    pub ratings: BTreeMap<String, u8>,
    pub bookmarks: Vec<Bookmark>,
    pub app_queue: Option<AppQueue>,
    pub shares: Vec<ShareLink>,
    /// `spotify:track:<id>` -> address of the chosen copy.
    pub match_choices: BTreeMap<String, String>,
    /// The records of `named_ids`. An id without a record left the library.
    pub tracks: Vec<Track>,
    /// By album key.
    pub albums: Vec<(String, Album)>,
    /// By artist key.
    pub artists: Vec<(String, Artist)>,
}

impl UserData {
    /// Ids of the tracks, albums and artists the lists above point to.
    pub fn named_ids(&self) -> BTreeSet<&str> {
        let favorites = [
            &self.favorites.tracks,
            &self.favorites.albums,
            &self.favorites.artists,
        ];
        let lists = favorites
            .into_iter()
            .chain([&self.pins.albums])
            .chain(self.playlists.iter().map(|p| &p.track_ids))
            .chain(self.app_queue.iter().map(|q| &q.track_ids));
        let shared = self
            .shares
            .iter()
            .filter(|s| s.kind != ShareKind::Playlist)
            .map(|s| &s.id);
        lists
            .flatten()
            .chain(self.history.iter().map(|e| &e.track_id))
            .chain(self.skips.iter().map(|e| &e.track_id))
            .chain(self.ratings.keys())
            .chain(self.bookmarks.iter().map(|b| &b.track_id))
            .chain(shared)
            .map(String::as_str)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_user_data_names_its_records_1165() {
        let share = |kind, id: &str| ShareLink {
            token: format!("token-{id}"),
            kind,
            id: id.into(),
            title: String::new(),
            created_at: 0,
            expires_at: None,
        };
        let data = UserData {
            favorites: Favorites {
                tracks: vec!["fav-track".into(), "twice".into()],
                albums: vec!["fav-album".into()],
                artists: vec!["fav-artist".into()],
            },
            pins: Pins {
                albums: vec!["pin-album".into()],
                playlists: vec!["no-playlist".into()],
                radios: vec!["no-radio".into()],
            },
            playlists: vec![Playlist {
                id: "no-playlist".into(),
                name: String::new(),
                track_ids: vec!["listed".into(), "twice".into()],
                created_at: 0,
                changed_at: None,
                rules: None,
            }],
            history: vec![HistoryEntry {
                track_id: "played".into(),
                played_at: 0,
            }],
            skips: vec![SkipEntry {
                track_id: "skipped".into(),
                skipped_at: 0,
            }],
            ratings: BTreeMap::from([("rated".into(), 3)]),
            bookmarks: vec![Bookmark {
                track_id: "marked".into(),
                position_ms: 0,
                comment: String::new(),
                created_at: 0,
                changed_at: 0,
            }],
            app_queue: Some(AppQueue {
                track_ids: vec!["queued".into()],
                current: None,
                position_ms: 0,
                changed_at: 0,
                changed_by: String::new(),
            }),
            shares: vec![
                share(ShareKind::Track, "shared-track"),
                share(ShareKind::Album, "shared-album"),
                share(ShareKind::Playlist, "no-playlist"),
            ],
            match_choices: BTreeMap::from([("spotify:track:x".into(), "no-id".into())]),
            ..Default::default()
        };
        let ids: Vec<&str> = data.named_ids().into_iter().collect();
        assert_eq!(
            ids,
            [
                "fav-album",
                "fav-artist",
                "fav-track",
                "listed",
                "marked",
                "pin-album",
                "played",
                "queued",
                "rated",
                "shared-album",
                "shared-track",
                "skipped",
                "twice",
            ]
        );
    }

    #[test]
    fn a_kind_added_later_is_absent_from_an_older_file() {
        let data: UserData = serde_json::from_str(r#"{"ratings":{"a":5}}"#).unwrap();
        assert_eq!(data.ratings["a"], 5);
        assert!(data.playlists.is_empty() && data.app_queue.is_none());
    }
}
