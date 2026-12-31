//! Everything the user made, in one value: the backup, the daily copy and the
//! conversion of the database share it (#1166).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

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
        let kinds = self.entries().into_iter();
        kinds.flat_map(|(_, ids)| ids).collect()
    }

    /// The same ids by kind of user data, as often as each one is there.
    pub fn entries(&self) -> [(&'static str, Vec<&str>); 9] {
        fn ids<'a>(ids: impl IntoIterator<Item = &'a String>) -> Vec<&'a str> {
            ids.into_iter().map(String::as_str).collect()
        }
        let Favorites {
            tracks,
            albums,
            artists,
        } = &self.favorites;
        let shared = self.shares.iter().filter(|s| s.kind != ShareKind::Playlist);
        [
            (
                "favorites",
                ids([tracks, albums, artists].into_iter().flatten()),
            ),
            ("pins", ids(&self.pins.albums)),
            (
                "playlists",
                ids(self.playlists.iter().flat_map(|p| &p.track_ids)),
            ),
            ("history", ids(self.history.iter().map(|e| &e.track_id))),
            ("skips", ids(self.skips.iter().map(|e| &e.track_id))),
            ("ratings", ids(self.ratings.keys())),
            ("bookmarks", ids(self.bookmarks.iter().map(|b| &b.track_id))),
            (
                "app_queue",
                ids(self.app_queue.iter().flat_map(|q| &q.track_ids)),
            ),
            ("shares", ids(shared.map(|s| &s.id))),
        ]
    }

    /// Replaces the ids that `new_ids` has, everywhere `entries` reads one. Two
    /// ids can become the same one: a favorite is then kept once, the rating of
    /// the id that did not change wins, and the last changed bookmark.
    pub fn rename_ids(&mut self, new_ids: &HashMap<String, String>) {
        let rename = |id: &mut String| {
            if let Some(new) = new_ids.get(id) {
                id.clone_from(new);
            }
        };
        for ids in [
            &mut self.favorites.tracks,
            &mut self.favorites.albums,
            &mut self.favorites.artists,
            &mut self.pins.albums,
        ] {
            ids.iter_mut().for_each(rename);
            let mut seen = HashSet::new();
            ids.retain(|id| seen.insert(id.clone()));
        }
        let playlists = self.playlists.iter_mut().flat_map(|p| &mut p.track_ids);
        playlists.for_each(rename);
        self.history
            .iter_mut()
            .for_each(|e| rename(&mut e.track_id));
        self.skips.iter_mut().for_each(|e| rename(&mut e.track_id));
        let (renamed, mut ratings): (BTreeMap<_, _>, BTreeMap<_, _>) =
            std::mem::take(&mut self.ratings)
                .into_iter()
                .partition(|(id, _)| new_ids.contains_key(id));
        for (mut id, rating) in renamed {
            rename(&mut id);
            ratings.entry(id).or_insert(rating);
        }
        self.ratings = ratings;
        self.bookmarks
            .iter_mut()
            .for_each(|b| rename(&mut b.track_id));
        self.bookmarks
            .sort_by_key(|b| std::cmp::Reverse(b.changed_at));
        let mut seen = HashSet::new();
        self.bookmarks.retain(|b| seen.insert(b.track_id.clone()));
        if let Some(queue) = &mut self.app_queue {
            let ids = queue.track_ids.iter_mut().chain(&mut queue.current);
            ids.for_each(rename);
        }
        for share in &mut self.shares {
            if share.kind != ShareKind::Playlist {
                rename(&mut share.id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_of_each() -> UserData {
        let share = |kind, id: &str| ShareLink {
            token: format!("token-{id}"),
            kind,
            id: id.into(),
            title: String::new(),
            created_at: 0,
            expires_at: None,
        };
        UserData {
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
        }
    }

    #[test]
    fn every_kind_of_user_data_names_its_records_1165() {
        let data = one_of_each();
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
    fn every_named_id_can_be_renamed_1165() {
        let mut data = one_of_each();
        data.app_queue.as_mut().unwrap().current = Some("queued".into());
        let ids: HashMap<String, String> = data
            .named_ids()
            .into_iter()
            .map(|id| (id.into(), format!("new {id}")))
            .collect();
        let before = data.clone();
        data.rename_ids(&ids);
        for ((kind, old), (_, new)) in before.entries().iter().zip(data.entries()) {
            let wanted: Vec<_> = old.iter().map(|id| format!("new {id}")).collect();
            assert_eq!(new, wanted, "{kind}");
        }
        assert_eq!(data.app_queue.unwrap().current.unwrap(), "new queued");
        assert_eq!(data.pins.playlists, ["no-playlist"]);
        assert_eq!(data.shares[2].id, "no-playlist");
        assert_eq!(data.match_choices, before.match_choices);
    }

    #[test]
    fn two_ids_that_become_one_1165() {
        let bookmark = |id: &str, changed_at| Bookmark {
            track_id: id.into(),
            position_ms: 0,
            comment: String::new(),
            created_at: 0,
            changed_at,
        };
        let mut data = UserData {
            ratings: BTreeMap::from([("a".into(), 1), ("b".into(), 5)]),
            bookmarks: vec![bookmark("a", 1), bookmark("b", 2)],
            ..Default::default()
        };
        data.favorites.tracks = vec!["a".into(), "c".into(), "b".into()];
        data.rename_ids(&HashMap::from([("a".into(), "b".into())]));
        assert_eq!(data.favorites.tracks, ["b", "c"]);
        assert_eq!(data.ratings, BTreeMap::from([("b".into(), 5)]));
        assert_eq!(data.bookmarks, [bookmark("b", 2)]);
    }

    #[test]
    fn a_kind_added_later_is_absent_from_an_older_file() {
        let data: UserData = serde_json::from_str(r#"{"ratings":{"a":5}}"#).unwrap();
        assert_eq!(data.ratings["a"], 5);
        assert!(data.playlists.is_empty() && data.app_queue.is_none());
    }
}
