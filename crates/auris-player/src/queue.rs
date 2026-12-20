//! Pure navigation in the queue: stateless functions, unit-testable.
//! Shuffle goes through `crate::shuffle::ShuffleOrder` (#838), not here.

use auris_core::RepeatMode;

/// Next track: if no track is current (`index == None`), `None`.
/// Sequential: advance and loop at end of queue if `repeat == All`.
pub fn next_index(queue_len: usize, index: Option<usize>, repeat: RepeatMode) -> Option<usize> {
    let i = index?;
    let n = queue_len;
    if n == 0 {
        return None;
    }
    if i + 1 < n {
        Some(i + 1)
    } else if repeat == RepeatMode::All {
        Some(0)
    } else {
        None
    }
}

/// Next track skipping flagged AI tracks (#122, "auto skip" setting):
/// we iterate `next_index` at most `queue_len` times; if all
/// the remaining tracks are AI, we end up playing the candidate (no
/// infinite loop).
pub fn next_index_skip_ai(
    queue_ai: &[bool],
    index: Option<usize>,
    repeat: RepeatMode,
) -> Option<usize> {
    let n = queue_ai.len();
    let mut idx = index?;
    if n == 0 {
        return None;
    }
    let mut last = None;
    for _ in 0..n {
        match next_index(n, Some(idx), repeat) {
            None => return last,
            Some(j) => {
                if !queue_ai.get(j).copied().unwrap_or(false) {
                    return Some(j);
                }
                last = Some(j);
                idx = j;
            }
        }
    }
    last
}

/// Previous track: if playback has passed 3 s, we restart the
/// current track; otherwise previous track (loop if `repeat == All`, else 0).
pub fn prev_index(
    queue_len: usize,
    index: Option<usize>,
    position_secs: f64,
    repeat: RepeatMode,
) -> Option<usize> {
    let i = index?;
    let n = queue_len;
    if position_secs > 3.0 {
        return Some(i); // we restart the current track
    }
    if n == 0 {
        return None;
    }
    if i > 0 {
        Some(i - 1)
    } else if repeat == RepeatMode::All {
        Some(n - 1)
    } else {
        Some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_sans_piste_en_cours_renvoie_none() {
        assert_eq!(next_index(3, None, RepeatMode::Off), None);
    }

    #[test]
    fn next_file_vide_renvoie_none() {
        assert_eq!(next_index(0, Some(0), RepeatMode::All), None);
    }

    #[test]
    fn next_sequentiel_avance() {
        assert_eq!(next_index(3, Some(0), RepeatMode::Off), Some(1));
        assert_eq!(next_index(3, Some(1), RepeatMode::Off), Some(2));
    }

    #[test]
    fn next_fin_de_file_sans_repeat_renvoie_none() {
        assert_eq!(next_index(3, Some(2), RepeatMode::Off), None);
    }

    #[test]
    fn next_fin_de_file_repeat_all_boucle() {
        assert_eq!(next_index(3, Some(2), RepeatMode::All), Some(0));
    }

    #[test]
    fn next_repeat_one_avance_comme_off() {
        // RepeatMode::One does not change next_index (handled at engine level)
        assert_eq!(next_index(3, Some(2), RepeatMode::One), None);
    }

    #[test]
    fn next_une_seule_piste_fin_sauf_repeat_all() {
        assert_eq!(next_index(1, Some(0), RepeatMode::Off), None);
        assert_eq!(next_index(1, Some(0), RepeatMode::All), Some(0));
    }

    #[test]
    fn skip_ai_saute_la_piste_flaguee() {
        // queue [ok, AI, ok]: from 0, we skip 1 -> 2
        assert_eq!(
            next_index_skip_ai(&[false, true, false], Some(0), RepeatMode::Off),
            Some(2)
        );
    }

    #[test]
    fn skip_ai_toutes_flaguees_joue_quand_meme() {
        // bounded loop: all AI -> we return the last candidate
        // (0 -> 1 -> 2, then end of queue without repeat -> None, so last = 2)
        assert_eq!(
            next_index_skip_ai(&[true, true, true], Some(0), RepeatMode::Off),
            Some(2)
        );
    }

    #[test]
    fn skip_ai_fin_de_file_sans_repeat_renvoie_none() {
        assert_eq!(
            next_index_skip_ai(&[false, true], Some(1), RepeatMode::Off),
            None
        );
    }

    #[test]
    fn skip_ai_aucune_piste_en_cours_renvoie_none() {
        assert_eq!(
            next_index_skip_ai(&[false, true], None, RepeatMode::Off),
            None
        );
    }

    #[test]
    fn prev_apres_3s_recommence_la_piste_courante() {
        assert_eq!(prev_index(3, Some(1), 3.5, RepeatMode::Off), Some(1));
    }

    #[test]
    fn prev_a_exactement_3s_recule() {
        // the condition is strictly > 3.0
        assert_eq!(prev_index(3, Some(1), 3.0, RepeatMode::Off), Some(0));
    }

    #[test]
    fn prev_recule_sequentiellement() {
        assert_eq!(prev_index(3, Some(2), 1.0, RepeatMode::Off), Some(1));
    }

    #[test]
    fn prev_debut_de_file_sans_repeat_reste_sur_0() {
        assert_eq!(prev_index(3, Some(0), 1.0, RepeatMode::Off), Some(0));
    }

    #[test]
    fn prev_debut_de_file_repeat_all_boucle_a_la_fin() {
        assert_eq!(prev_index(3, Some(0), 1.0, RepeatMode::All), Some(2));
    }

    #[test]
    fn prev_file_vide_renvoie_none() {
        assert_eq!(prev_index(0, Some(0), 1.0, RepeatMode::Off), None);
    }

    #[test]
    fn prev_sans_piste_en_cours_renvoie_none() {
        assert_eq!(prev_index(3, None, 1.0, RepeatMode::Off), None);
    }
}
