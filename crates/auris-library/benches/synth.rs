//! Deterministic synthetic library generator (#630): same `(n, seed)` gives the
//! same tracks (ids included), so bench runs and #631 comparisons are reproducible.

use auris_core::Track;

const ARTISTS: &[&str] = &[
    "Miles Davis",
    "Björk",
    "Daft Punk",
    "Nina Simone",
    "Radiohead",
    "Étienne Daho",
    "Pink Floyd",
    "Aphex Twin",
    "Fela Kuti",
    "Joni Mitchell",
    "Kraftwerk",
    "Sade",
];
const WORDS: &[&str] = &[
    "love", "night", "blue", "river", "fire", "dream", "city", "summer", "ghost", "golden",
    "midnight", "ocean", "echo", "paradise", "été", "lumière", "road", "silver", "storm", "heart",
];
const GENRES: &[&str] = &[
    "Jazz",
    "Rock",
    "Electro",
    "Soul",
    "Classique",
    "Hip-Hop",
    "Folk",
];

/// Tiny xorshift: no `rand` dependency, stable across platforms.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[(self.next() % xs.len() as u64) as usize]
    }
}

/// `n` tracks over ~`n/12` albums and `ARTISTS.len() * 50` distinct artist names.
pub fn synth_tracks(n: usize, seed: u64) -> Vec<Track> {
    let mut rng = Rng(seed | 1);
    (0..n)
        .map(|i| {
            let album_no = i / 12;
            let artist = format!("{} {}", rng.pick(ARTISTS), album_no % 50);
            let mut t = Track::new(format!("src://synth/{i}.flac"), "synth".into());
            t.id = format!("{seed:x}-{i:07}");
            t.title = format!("{} {} {}", rng.pick(WORDS), rng.pick(WORDS), i % 997);
            t.album = format!("{} {}", rng.pick(WORDS), album_no);
            t.album_artist = artist.clone();
            t.artist = artist;
            t.genre = Some(rng.pick(GENRES).to_string());
            t.track_number = Some((i % 12) as u32 + 1);
            t.year = Some(1960 + (album_no % 65) as u32);
            t.duration_secs = Some(120.0 + (rng.next() % 240) as f64);
            t.finalize_keys();
            t
        })
        .collect()
}
