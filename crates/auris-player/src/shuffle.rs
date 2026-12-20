//! Shuffle cycle order (#838): a Fisher-Yates permutation of the queue
//! indices plus a cursor on the currently playing track. Each track of the
//! cycle is played exactly once before any repeat; at the end of the cycle
//! playback stops (repeat off) or a fresh permutation starts (repeat all),
//! never with the last played track first. Queue mutations adjust the
//! permutation in place so already-heard tracks are not replayed. Pure type:
//! computed on the engine thread, never in the audio callback.

use auris_core::RepeatMode;

/// Light pseudo-random generator (xorshift64), avoids a rand dependency.
pub(crate) struct XorShift(pub u64);

impl XorShift {
    pub(crate) fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

/// Shuffle cycle order: permutation + cursor (see module doc).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ShuffleOrder {
    /// order[k] = queue index played at step k of the cycle.
    order: Vec<usize>,
    /// Step of the currently playing track.
    cursor: usize,
}

impl ShuffleOrder {
    /// Fresh cycle: a Fisher-Yates permutation with the current track first.
    pub(crate) fn new(len: usize, current: Option<usize>, rng: &mut XorShift) -> Self {
        let mut order: Vec<usize> = (0..len).collect();
        fisher_yates(&mut order, rng);
        if let Some(c) = current.filter(|&c| c < len)
            && let Some(pos) = order.iter().position(|&v| v == c)
        {
            order.swap(0, pos);
        }
        ShuffleOrder { order, cursor: 0 }
    }

    /// Rebuilds from the persisted parts: `order` must be a permutation of
    /// `0..len`; the cursor is re-derived from the current track when known.
    pub(crate) fn from_saved(
        order: Vec<usize>,
        cursor: usize,
        current: Option<usize>,
        len: usize,
    ) -> Option<Self> {
        if len == 0 || order.len() != len {
            return None;
        }
        let mut seen = vec![false; len];
        for &v in &order {
            if v >= len || seen[v] {
                return None;
            }
            seen[v] = true;
        }
        let cursor = current
            .and_then(|c| order.iter().position(|&v| v == c))
            .unwrap_or(cursor.min(len - 1));
        Some(ShuffleOrder { order, cursor })
    }

    /// Persisted form: (permutation, cursor).
    pub(crate) fn parts(&self) -> (Vec<usize>, usize) {
        (self.order.clone(), self.cursor)
    }

    /// Next track of the cycle without moving the cursor (preload peek):
    /// `None` at the end of the cycle (no gapless across the boundary).
    pub(crate) fn peek_next(&self) -> Option<usize> {
        self.order.get(self.cursor + 1).copied()
    }

    /// Same peek, skipping AI-flagged tracks (#122).
    pub(crate) fn peek_next_skip_ai(&self, flags: &[bool]) -> Option<usize> {
        (self.cursor + 1..self.order.len())
            .map(|k| self.order[k])
            .find(|&v| !flags.get(v).copied().unwrap_or(false))
    }

    /// Advances the cursor. End of cycle: `None` if repeat is off, a fresh
    /// permutation otherwise — never starting with the last played track.
    pub(crate) fn advance(&mut self, repeat: RepeatMode, rng: &mut XorShift) -> Option<usize> {
        if self.cursor + 1 < self.order.len() {
            self.cursor += 1;
            return Some(self.order[self.cursor]);
        }
        if repeat != RepeatMode::All || self.order.is_empty() {
            return None;
        }
        let last = self.order[self.cursor];
        fisher_yates(&mut self.order, rng);
        if self.order.len() > 1 && self.order[0] == last {
            self.order.swap(0, 1);
        }
        self.cursor = 0;
        Some(self.order[0])
    }

    /// Previous track of the cycle; at the start, wraps to the last track
    /// if repeat is all, otherwise restarts the current one.
    pub(crate) fn retreat(&mut self, repeat: RepeatMode) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        if self.cursor > 0 {
            self.cursor -= 1;
        } else if repeat == RepeatMode::All {
            self.cursor = self.order.len() - 1;
        }
        Some(self.order[self.cursor])
    }

    /// Puts the cursor on the track actually playing (direct pick,
    /// crossfade promotion). No-op when the track is not in the cycle.
    pub(crate) fn sync_to(&mut self, idx: usize) {
        if let Some(pos) = self.order.iter().position(|&v| v == idx) {
            self.cursor = pos;
        }
    }

    /// Appended track (enqueue): joins the end of the cycle, unheard.
    pub(crate) fn on_append(&mut self, new_idx: usize, current: Option<usize>) {
        self.order.push(new_idx);
        self.fix_cursor(current);
    }

    /// Tracks inserted at queue position `at` ("play next"): the indices
    /// shift, the new tracks join the end of the cycle, unheard.
    pub(crate) fn on_insert(&mut self, at: usize, count: usize, current: Option<usize>) {
        for v in &mut self.order {
            if *v >= at {
                *v += count;
            }
        }
        self.order.extend(at..at + count);
        self.fix_cursor(current);
    }

    /// Removed track: leaves the cycle, later indices shift down.
    pub(crate) fn on_remove(&mut self, at: usize, current: Option<usize>) {
        if let Some(pos) = self.order.iter().position(|&v| v == at) {
            self.order.remove(pos);
        }
        for v in &mut self.order {
            if *v > at {
                *v -= 1;
            }
        }
        self.fix_cursor(current);
    }

    /// Moved track: the queue indices are remapped, cycle positions stay.
    pub(crate) fn on_move(&mut self, from: usize, to: usize, current: Option<usize>) {
        for v in &mut self.order {
            *v = if *v == from {
                to
            } else if from < to && *v > from && *v <= to {
                *v - 1
            } else if from > to && *v >= to && *v < from {
                *v + 1
            } else {
                *v
            };
        }
        self.fix_cursor(current);
    }

    /// Upcoming tracks replaced (Flow #120): the cycle keeps the tracks
    /// still in the kept head and appends the new ones.
    pub(crate) fn on_replace_upcoming(&mut self, current_idx: usize, new_len: usize) {
        self.order.retain(|&v| v <= current_idx);
        self.order.extend(current_idx + 1..new_len);
        self.fix_cursor(Some(current_idx));
    }

    /// Re-derives the cursor from the track actually playing.
    fn fix_cursor(&mut self, current: Option<usize>) {
        self.cursor = current
            .and_then(|c| self.order.iter().position(|&v| v == c))
            .unwrap_or(self.cursor.min(self.order.len().saturating_sub(1)));
    }
}

/// In-place Fisher-Yates shuffle.
fn fisher_yates(order: &mut [usize], rng: &mut XorShift) {
    for i in (1..order.len()).rev() {
        let j = (rng.next() as usize) % (i + 1);
        order.swap(i, j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng(seed: u64) -> XorShift {
        XorShift(seed | 1)
    }

    #[test]
    fn cycle_joue_chaque_piste_exactement_une_fois_puis_arrete_838() {
        let mut r = rng(0x1234567);
        let mut o = ShuffleOrder::new(10, Some(0), &mut r);
        let mut played = vec![0]; // the current track starts the cycle
        for _ in 0..9 {
            played.push(o.advance(RepeatMode::Off, &mut r).unwrap());
        }
        let mut sorted = played.clone();
        sorted.sort();
        assert_eq!(sorted, (0..10).collect::<Vec<_>>());
        // end of the cycle, repeat off: playback stops
        assert_eq!(o.advance(RepeatMode::Off, &mut r), None);
    }

    #[test]
    fn repeat_all_recommence_sans_rejouer_la_derniere_en_premier_838() {
        let mut r = rng(0xABCDEF);
        let mut o = ShuffleOrder::new(6, Some(3), &mut r);
        let mut played = vec![3];
        for _ in 0..5 {
            played.push(o.advance(RepeatMode::All, &mut r).unwrap());
        }
        let last = *played.last().unwrap();
        // new cycle: never starts with the track that just finished
        let first = o.advance(RepeatMode::All, &mut r).unwrap();
        assert_ne!(first, last);
        // the new cycle also covers every track exactly once
        let mut cycle2 = vec![first];
        for _ in 0..5 {
            cycle2.push(o.advance(RepeatMode::All, &mut r).unwrap());
        }
        let mut sorted = cycle2.clone();
        sorted.sort();
        assert_eq!(sorted, (0..6).collect::<Vec<_>>());
    }

    #[test]
    fn ajout_en_cours_de_lecture_sans_rejouer_le_passe_838() {
        let mut r = rng(0x5EED);
        let mut o = ShuffleOrder::new(4, Some(0), &mut r);
        let a = o.advance(RepeatMode::Off, &mut r).unwrap();
        let b = o.advance(RepeatMode::Off, &mut r).unwrap();
        // enqueue: the new track joins the cycle, unheard
        o.on_append(4, Some(b));
        let mut rest = vec![];
        while let Some(j) = o.advance(RepeatMode::Off, &mut r) {
            rest.push(j);
        }
        assert!(!rest.contains(&a) && !rest.contains(&b));
        assert_eq!(rest.iter().filter(|&&j| j == 4).count(), 1);
        let mut all = vec![0, a, b];
        all.extend(rest);
        all.sort();
        assert_eq!(all, (0..5).collect::<Vec<_>>());
    }

    #[test]
    fn insertion_play_next_ajuste_sans_rejouer_le_passe_838() {
        let mut r = rng(0x5EED2);
        let mut o = ShuffleOrder::new(4, Some(1), &mut r);
        let a = o.advance(RepeatMode::Off, &mut r).unwrap();
        // "play next" inserts 2 tracks at queue position 2
        o.on_insert(2, 2, Some(a));
        let mut rest = vec![];
        while let Some(j) = o.advance(RepeatMode::Off, &mut r) {
            rest.push(j);
        }
        assert!(!rest.contains(&1) && !rest.contains(&a));
        let mut all = vec![1, a];
        all.extend(rest);
        all.sort();
        assert_eq!(all, (0..6).collect::<Vec<_>>());
    }

    #[test]
    fn suppression_en_cours_de_lecture_ajuste_le_cycle_838() {
        let mut r = rng(0x5EED3);
        let mut o = ShuffleOrder::new(5, Some(0), &mut r);
        let a = o.advance(RepeatMode::Off, &mut r).unwrap();
        let b = o.advance(RepeatMode::Off, &mut r).unwrap();
        let unheard = (0..5).find(|&j| j != 0 && j != a && j != b).unwrap();
        // the engine passes the post-removal queue index of the current track
        let remap = |j: usize| if j > unheard { j - 1 } else { j };
        o.on_remove(unheard, Some(remap(b)));
        let (order, cursor) = o.parts();
        // still a permutation of the remaining queue indices
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(sorted, (0..4).collect::<Vec<_>>());
        // the cursor still points at the current track
        assert_eq!(order[cursor], remap(b));
        // finishing the cycle never replays a heard track
        let mut rest = vec![];
        while let Some(j) = o.advance(RepeatMode::Off, &mut r) {
            rest.push(j);
        }
        for h in [0, a, b].iter().map(|&j| remap(j)) {
            assert!(!rest.contains(&h), "replayed heard track {h}");
        }
    }

    #[test]
    fn deplacement_remappe_les_indices_du_cycle_838() {
        let mut r = rng(0x5EED4);
        let mut o = ShuffleOrder::new(5, Some(0), &mut r);
        let a = o.advance(RepeatMode::Off, &mut r).unwrap();
        let pos_a = o.parts().0.iter().position(|&v| v == a).unwrap();
        // the engine passes the post-move queue index of the current track
        let current = if a == 1 {
            3
        } else if a > 1 && a <= 3 {
            a - 1
        } else {
            a
        };
        o.on_move(1, 3, Some(current));
        let (order, cursor) = o.parts();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(sorted, (0..5).collect::<Vec<_>>());
        // the current track keeps its step in the cycle
        assert_eq!(cursor, pos_a);
        assert_eq!(order[cursor], current);
    }

    #[test]
    fn replace_upcoming_garde_le_passe_encore_dans_la_file_838() {
        let mut r = rng(0x5EED5);
        let mut o = ShuffleOrder::new(6, Some(2), &mut r);
        let a = o.advance(RepeatMode::Off, &mut r).unwrap();
        let b = o.advance(RepeatMode::Off, &mut r).unwrap();
        // Flow keeps queue[..=b] and appends 3 new tracks
        let new_len = b + 1 + 3;
        o.on_replace_upcoming(b, new_len);
        let (order, cursor) = o.parts();
        assert_eq!(order[cursor], b);
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(sorted, (0..new_len).collect::<Vec<_>>());
        // heard tracks still in the kept head are not replayed
        let mut rest = vec![];
        while let Some(j) = o.advance(RepeatMode::Off, &mut r) {
            rest.push(j);
        }
        for h in [2, a, b] {
            if h <= b {
                assert!(!rest.contains(&h), "replayed heard track {h}");
            }
        }
    }

    #[test]
    fn from_saved_valide_et_rederive_le_curseur_838() {
        // valid permutation: the cursor follows the current track
        let o = ShuffleOrder::from_saved(vec![2, 0, 1], 0, Some(1), 3).unwrap();
        assert_eq!(o.parts(), (vec![2, 0, 1], 2));
        // not a permutation
        assert!(ShuffleOrder::from_saved(vec![0, 0, 1], 0, Some(1), 3).is_none());
        // out of range
        assert!(ShuffleOrder::from_saved(vec![0, 1, 3], 0, Some(1), 3).is_none());
        // wrong length
        assert!(ShuffleOrder::from_saved(vec![0, 1], 0, Some(1), 3).is_none());
        // no current track: the saved cursor is kept (clamped)
        let o = ShuffleOrder::from_saved(vec![1, 0], 5, None, 2).unwrap();
        assert_eq!(o.parts().1, 1);
    }

    #[test]
    fn peek_ne_bouge_pas_le_curseur_838() {
        let mut r = rng(0x5EED6);
        let mut o = ShuffleOrder::new(4, Some(0), &mut r);
        let peeked = o.peek_next();
        assert_eq!(o.parts().1, 0);
        assert_eq!(o.advance(RepeatMode::Off, &mut r), peeked);
    }

    #[test]
    fn peek_saute_les_pistes_ai_838() {
        let mut r = rng(0x5EED9);
        let o = ShuffleOrder::new(5, Some(0), &mut r);
        let (order, cursor) = o.parts();
        let flags: Vec<bool> = (0..5).map(|j| j == order[cursor + 1]).collect();
        assert_eq!(o.peek_next_skip_ai(&flags), order.get(cursor + 2).copied());
    }

    #[test]
    fn sync_to_suit_un_clic_utilisateur_838() {
        let mut r = rng(0x5EED7);
        let mut o = ShuffleOrder::new(5, Some(0), &mut r);
        o.advance(RepeatMode::Off, &mut r);
        o.sync_to(3);
        let (order, cursor) = o.parts();
        assert_eq!(order[cursor], 3);
        // unknown track: no-op
        let before = o.parts();
        o.sync_to(99);
        assert_eq!(o.parts(), before);
    }

    #[test]
    fn prev_recule_dans_le_cycle_838() {
        let mut r = rng(0x5EED8);
        let mut o = ShuffleOrder::new(4, Some(0), &mut r);
        let a = o.advance(RepeatMode::Off, &mut r).unwrap();
        let _b = o.advance(RepeatMode::Off, &mut r).unwrap();
        assert_eq!(o.retreat(RepeatMode::Off), Some(a));
        assert_eq!(o.retreat(RepeatMode::Off), Some(0));
        // at the start of the cycle, repeat off: restart the current track
        assert_eq!(o.retreat(RepeatMode::Off), Some(0));
        // repeat all wraps to the last track of the cycle
        let last = o.parts().0[3];
        assert_eq!(o.retreat(RepeatMode::All), Some(last));
    }
}
