//! Lists of albums, and what the tracks of an album say about it.

/// Order or content of a list of albums.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumList<'a> {
    ByName,
    ByArtist,
    /// Last album added to the library first.
    Newest,
    /// Last album played first. The playback history keeps 500 plays: an
    /// album played before them is not in the list.
    Recent,
    /// Most played album first, counted in the same 500 plays.
    Frequent,
    /// First and last year, both included; from the latest to the oldest if
    /// the first year is after the last one.
    ByYear(u32, u32),
    /// One of the genres of the album, whatever the case.
    ByGenre(&'a str),
    /// Favorites, in the order they were added.
    Starred,
    /// Another order at each call.
    Random,
}

/// What an album entry does not hold, read from its tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumFacts {
    /// Date of the first track added to the library.
    pub added_at: i64,
    /// Every genre once, in the order of the tracks.
    pub genres: Vec<String>,
    /// Absent if no play of the album is in the history (500 plays).
    pub last_played: Option<i64>,
}
