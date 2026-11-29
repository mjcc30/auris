//! Navigation pure dans la file d'attente : fonctions sans état, testables
//! unitairement (le tirage aléatoire du shuffle est injecté via `rand`).

use auris_core::RepeatMode;

/// Prochaine piste : si aucune piste n'est en cours (`index == None`), `None`.
/// Shuffle tire une piste au hasard (jamais la piste courante), sinon on
/// avance séquentiellement et on boucle en fin de file si `repeat == All`.
pub fn next_index(
    queue_len: usize,
    index: Option<usize>,
    shuffle: bool,
    repeat: RepeatMode,
    rand: u64,
) -> Option<usize> {
    let i = index?;
    let n = queue_len;
    if n == 0 {
        return None;
    }
    if shuffle && n > 1 {
        let mut j = (rand as usize) % n;
        if j == i {
            j = (j + 1) % n;
        }
        return Some(j);
    }
    if i + 1 < n {
        Some(i + 1)
    } else if repeat == RepeatMode::All {
        Some(0)
    } else {
        None
    }
}

/// Prochaine piste en sautant les pistes IA flaguées (#122, réglage
/// « skip auto ») : on itère `next_index` au plus `queue_len` fois ; si toutes
/// les pistes restantes sont IA, on finit par jouer la candidate (pas de
/// boucle infinie).
pub fn next_index_skip_ai(
    queue_ai: &[bool],
    index: Option<usize>,
    shuffle: bool,
    repeat: RepeatMode,
    rand: u64,
) -> Option<usize> {
    let n = queue_ai.len();
    let mut idx = index?;
    if n == 0 {
        return None;
    }
    let mut rand = rand;
    let mut last = None;
    for _ in 0..n {
        let cand = next_index(n, Some(idx), shuffle, repeat, rand);
        rand = rand.wrapping_mul(6364136223846793005).wrapping_add(1);
        match cand {
            None => return last.or(None),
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

/// Piste précédente : si la lecture a dépassé 3 s, on recommence la piste
/// courante ; sinon piste précédente (boucle si `repeat == All`, sinon 0).
pub fn prev_index(
    queue_len: usize,
    index: Option<usize>,
    position_secs: f64,
    shuffle: bool,
    repeat: RepeatMode,
    rand: u64,
) -> Option<usize> {
    let i = index?;
    let n = queue_len;
    if position_secs > 3.0 {
        return Some(i); // on recommence la piste courante
    }
    if n == 0 {
        return None;
    }
    if shuffle && n > 1 {
        let mut j = (rand as usize) % n;
        if j == i {
            j = (j + 1) % n;
        }
        return Some(j);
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
        assert_eq!(next_index(3, None, false, RepeatMode::Off, 0), None);
    }

    #[test]
    fn next_file_vide_renvoie_none() {
        assert_eq!(next_index(0, Some(0), false, RepeatMode::All, 0), None);
    }

    #[test]
    fn next_sequentiel_avance() {
        assert_eq!(next_index(3, Some(0), false, RepeatMode::Off, 0), Some(1));
        assert_eq!(next_index(3, Some(1), false, RepeatMode::Off, 0), Some(2));
    }

    #[test]
    fn next_fin_de_file_sans_repeat_renvoie_none() {
        assert_eq!(next_index(3, Some(2), false, RepeatMode::Off, 0), None);
    }

    #[test]
    fn next_fin_de_file_repeat_all_boucle() {
        assert_eq!(next_index(3, Some(2), false, RepeatMode::All, 0), Some(0));
    }

    #[test]
    fn next_repeat_one_avance_comme_off() {
        // RepeatMode::One ne change pas next_index (géré au niveau moteur)
        assert_eq!(next_index(3, Some(2), false, RepeatMode::One, 0), None);
    }

    #[test]
    fn next_shuffle_ne_reprend_pas_la_courante() {
        // rand % 3 == 1 == i -> on décale à 2
        assert_eq!(next_index(3, Some(1), true, RepeatMode::Off, 1), Some(2));
        // rand % 3 == 0
        assert_eq!(next_index(3, Some(1), true, RepeatMode::Off, 0), Some(0));
        // rand % 3 == 2
        assert_eq!(next_index(3, Some(1), true, RepeatMode::Off, 2), Some(2));
    }

    #[test]
    fn skip_ai_saute_la_piste_flaguee() {
        // file [ok, IA, ok] : depuis 0, on saute 1 -> 2
        assert_eq!(
            next_index_skip_ai(&[false, true, false], Some(0), false, RepeatMode::Off, 0),
            Some(2)
        );
    }

    #[test]
    fn skip_ai_toutes_flaguees_joue_quand_meme() {
        // boucle bornée : toutes IA -> on retourne la dernière candidate
        // (0 -> 1 -> 2, puis fin de file sans repeat -> None, donc last = 2)
        assert_eq!(
            next_index_skip_ai(&[true, true, true], Some(0), false, RepeatMode::Off, 0),
            Some(2)
        );
    }

    #[test]
    fn skip_ai_fin_de_file_sans_repeat_renvoie_none() {
        assert_eq!(
            next_index_skip_ai(&[false, true], Some(1), false, RepeatMode::Off, 0),
            None
        );
    }

    #[test]
    fn skip_ai_aucune_piste_en_cours_renvoie_none() {
        assert_eq!(
            next_index_skip_ai(&[false, true], None, false, RepeatMode::Off, 0),
            None
        );
    }

    #[test]
    fn next_file_d_une_piste_ne_shuffle_pas() {
        // shuffle ignoré si n <= 1 : fin de file, repeat Off -> None
        assert_eq!(next_index(1, Some(0), true, RepeatMode::Off, 42), None);
        assert_eq!(next_index(1, Some(0), true, RepeatMode::All, 42), Some(0));
    }

    #[test]
    fn prev_apres_3s_recommence_la_piste_courante() {
        assert_eq!(
            prev_index(3, Some(1), 3.5, false, RepeatMode::Off, 0),
            Some(1)
        );
    }

    #[test]
    fn prev_a_exactement_3s_recule() {
        // la condition est strictement > 3.0
        assert_eq!(
            prev_index(3, Some(1), 3.0, false, RepeatMode::Off, 0),
            Some(0)
        );
    }

    #[test]
    fn prev_recule_sequentiellement() {
        assert_eq!(
            prev_index(3, Some(2), 1.0, false, RepeatMode::Off, 0),
            Some(1)
        );
    }

    #[test]
    fn prev_debut_de_file_sans_repeat_reste_sur_0() {
        assert_eq!(
            prev_index(3, Some(0), 1.0, false, RepeatMode::Off, 0),
            Some(0)
        );
    }

    #[test]
    fn prev_debut_de_file_repeat_all_boucle_a_la_fin() {
        assert_eq!(
            prev_index(3, Some(0), 1.0, false, RepeatMode::All, 0),
            Some(2)
        );
    }

    #[test]
    fn prev_shuffle_ne_reprend_pas_la_courante() {
        assert_eq!(
            prev_index(3, Some(1), 1.0, true, RepeatMode::Off, 1),
            Some(2)
        );
        assert_eq!(
            prev_index(3, Some(1), 1.0, true, RepeatMode::Off, 0),
            Some(0)
        );
    }

    #[test]
    fn prev_file_vide_renvoie_none() {
        assert_eq!(prev_index(0, Some(0), 1.0, false, RepeatMode::Off, 0), None);
    }

    #[test]
    fn prev_sans_piste_en_cours_renvoie_none() {
        assert_eq!(prev_index(3, None, 1.0, false, RepeatMode::Off, 0), None);
    }
}
