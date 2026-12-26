//! Lines up what was heard with lines that are known to exist.
//!
//! Remixes repeat, cut and reorder lines, so the known text is treated as a set
//! of lines that may be sung in any order, any number of times, or not at all.

use super::text::{normalize, similarity};

/// A word the transcriber heard, with the phrase it belongs to.
#[derive(Clone, Debug)]
pub struct HeardWord {
    pub text: String,
    pub phrase: usize,
}

/// A piece of the result.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// Words `from..to` of a known line. `phrases` has one entry per word.
    Known {
        line: usize,
        from: usize,
        to: usize,
        phrases: Vec<usize>,
        /// Indexes of the heard words this explains.
        heard: std::ops::Range<usize>,
        /// Share of the words that were heard this way.
        agreement: f32,
    },
    /// Words nobody knows better than the transcriber, as indexes.
    Heard { words: std::ops::Range<usize> },
}

#[derive(Clone, Debug)]
pub struct Fit {
    pub pieces: Vec<Piece>,
    /// Share of the heard words that the known text explains.
    pub coverage: f32,
    pub matched: usize,
}

const FREE: f32 = 0.5;
const ENTER: f32 = 0.5;
const BROKEN: f32 = 0.35;
const MISSED: f32 = 0.7;
const EXTRA: f32 = 0.8;

#[derive(Clone, Copy, PartialEq)]
enum Step {
    None,
    /// Heard word outside any known line.
    Free,
    /// Known word matched with a heard word.
    Match,
    /// Known word that was not heard.
    Missed,
    /// Heard word that the known line does not have.
    Extra,
}

pub fn fit(heard: &[HeardWord], lines: &[Vec<String>]) -> Fit {
    // State 0 is outside any line. State k is "just past known word k - 1".
    let mut words: Vec<(usize, usize, String)> = Vec::new();
    for (l, line) in lines.iter().enumerate() {
        for (w, word) in line.iter().enumerate() {
            words.push((l, w, normalize(word)));
        }
    }
    let ends =
        |state: usize| state > 0 && words[state - 1].1 + 1 == lines[words[state - 1].0].len();
    let count = words.len() + 1;
    let heard_words: Vec<String> = heard.iter().map(|w| normalize(&w.text)).collect();

    let mut costs = vec![f32::INFINITY; count];
    costs[0] = 0.0;
    // For each heard word and state: how it was reached and from which state.
    let mut trail: Vec<Vec<(Step, u32)>> = Vec::with_capacity(heard.len() + 1);
    trail.push(vec![(Step::None, 0); count]);
    skip_missed(&mut costs, &mut trail[0], &words);

    for word in &heard_words {
        // Cheapest way to be between lines right now.
        let (hub, hub_from) = (0..count)
            .map(|s| {
                let leave = if s == 0 || ends(s) { 0.0 } else { BROKEN };
                (costs[s] + leave, s)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .expect("state 0 always exists");
        let mut next = vec![f32::INFINITY; count];
        let mut steps = vec![(Step::None, 0u32); count];
        next[0] = hub + FREE;
        steps[0] = (Step::Free, hub_from as u32);
        for state in 1..count {
            let (_, position, known) = &words[state - 1];
            let likeness = similarity(word, known);
            let mismatch = if likeness >= 0.999 {
                0.0
            } else {
                1.4 * (1.0 - likeness)
            };
            let mut options = [
                (costs[state] + EXTRA, Step::Extra, state),
                (
                    hub + ENTER + if *position > 0 { BROKEN } else { 0.0 } + mismatch,
                    Step::Match,
                    hub_from,
                ),
                (f32::INFINITY, Step::Match, state - 1),
            ];
            let follows = state > 1 && (*position > 0 || ends(state - 1));
            if follows {
                // The next word of the line, or the first of the next line.
                options[2].0 = costs[state - 1] + mismatch;
            }
            let best = options
                .into_iter()
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .expect("three options");
            next[state] = best.0;
            steps[state] = (best.1, best.2 as u32);
        }
        skip_missed(&mut next, &mut steps, &words);
        costs = next;
        trail.push(steps);
    }

    let mut state = (0..count)
        .min_by(|&a, &b| {
            let total = |s: usize| costs[s] + if s == 0 || ends(s) { 0.0 } else { BROKEN };
            total(a).total_cmp(&total(b))
        })
        .unwrap_or(0);
    // Walk back, then read the steps in singing order.
    let mut path = Vec::new();
    let mut at = heard.len();
    while at > 0 || trail[at][state].0 != Step::None {
        let (step, from) = trail[at][state];
        path.push((step, state, at));
        if step != Step::Missed {
            at -= 1;
        }
        state = from as usize;
        if step == Step::None {
            break;
        }
    }
    path.reverse();
    collect(&path, &words, heard, &heard_words)
}

/// Lets a line skip known words at a price.
fn skip_missed(costs: &mut [f32], steps: &mut [(Step, u32)], words: &[(usize, usize, String)]) {
    for state in 2..costs.len() {
        if words[state - 1].1 == 0 {
            continue;
        }
        let skipped = costs[state - 1] + MISSED;
        if skipped < costs[state] {
            costs[state] = skipped;
            steps[state] = (Step::Missed, state as u32 - 1);
        }
    }
}

fn collect(
    path: &[(Step, usize, usize)],
    words: &[(usize, usize, String)],
    heard: &[HeardWord],
    heard_words: &[String],
) -> Fit {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut hits: Vec<f32> = Vec::new();
    let mut matched = 0;
    let mut previous_state = 0;
    for &(step, state, at) in path {
        match step {
            Step::Free => {
                let index = at - 1;
                match pieces.last_mut() {
                    Some(Piece::Heard { words }) if words.end == index => words.end = index + 1,
                    _ => {
                        pieces.push(Piece::Heard {
                            words: index..index + 1,
                        });
                        hits.push(0.0);
                    }
                }
            }
            Step::Match | Step::Missed => {
                let (line, word, known) = &words[state - 1];
                let phrase = heard[at.max(1) - 1].phrase;
                let continues = previous_state + 1 == state
                    && matches!(pieces.last(), Some(Piece::Known { line: l, to, .. }) if l == line && to == word);
                if !continues {
                    pieces.push(Piece::Known {
                        line: *line,
                        from: *word,
                        to: *word,
                        phrases: Vec::new(),
                        heard: at..at,
                        agreement: 0.0,
                    });
                    hits.push(0.0);
                }
                if step == Step::Match && similarity(&heard_words[at - 1], known) > 0.7 {
                    matched += 1;
                    *hits.last_mut().expect("pushed with the piece") += 1.0;
                }
                if let Some(Piece::Known {
                    to, phrases, heard, ..
                }) = pieces.last_mut()
                {
                    *to = word + 1;
                    phrases.push(phrase);
                    if step == Step::Match {
                        *heard = heard.start.min(at - 1)..at;
                    }
                }
            }
            Step::Extra => {
                if let Some(Piece::Known { heard, .. }) = pieces.last_mut() {
                    *heard = heard.start.min(at - 1)..at;
                }
            }
            Step::None => {}
        }
        previous_state = state;
    }
    for (piece, hits) in pieces.iter_mut().zip(hits) {
        if let Piece::Known {
            from,
            to,
            agreement,
            ..
        } = piece
        {
            *agreement = hits / (*to - *from) as f32;
        }
    }
    Fit {
        pieces,
        coverage: matched as f32 / heard.len().max(1) as f32,
        matched,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(phrases: &[&str]) -> Vec<HeardWord> {
        phrases
            .iter()
            .enumerate()
            .flat_map(|(phrase, text)| {
                text.split_whitespace().map(move |word| HeardWord {
                    text: word.into(),
                    phrase,
                })
            })
            .collect()
    }

    fn lines(text: &[&str]) -> Vec<Vec<String>> {
        text.iter()
            .map(|l| l.split_whitespace().map(str::to_owned).collect())
            .collect()
    }

    fn known(fit: &Fit) -> Vec<usize> {
        fit.pieces
            .iter()
            .filter_map(|p| match p {
                Piece::Known { line, .. } => Some(*line),
                Piece::Heard { .. } => None,
            })
            .collect()
    }

    const SONG: [&str; 4] = [
        "Paper lanterns over the harbor",
        "Every window turning to gold",
        "Carry me home on a river of light",
        "Hold the line until the morning",
    ];

    #[test]
    fn follows_repeats_and_changed_order() {
        let fit = fit(
            &heard(&[
                "carry me home on a river of light",
                "carry me home on a river of light",
                "paper lanterns over the harbor",
            ]),
            &lines(&SONG),
        );
        assert_eq!(known(&fit), [2, 2, 0]);
        assert!(fit.coverage > 0.99);
    }

    #[test]
    fn repairs_misheard_words() {
        let fit = fit(&heard(&["every widow turning too gold"]), &lines(&SONG));
        assert_eq!(known(&fit), [1]);
    }

    #[test]
    fn keeps_what_the_song_does_not_contain() {
        let fit = fit(
            &heard(&["make some noise tonight", "hold the line until the morning"]),
            &lines(&SONG),
        );
        assert_eq!(fit.pieces[0], Piece::Heard { words: 0..4 });
        assert_eq!(known(&fit), [3]);
    }

    #[test]
    fn rejects_another_song() {
        let fit = fit(
            &heard(&["we were dancing under neon all summer long and never slept"]),
            &lines(&SONG),
        );
        assert!(fit.coverage < 0.3, "{fit:?}");
    }

    #[test]
    fn accepts_a_chopped_line() {
        let fit = fit(&heard(&["river of light", "river of light"]), &lines(&SONG));
        assert_eq!(known(&fit), [2, 2]);
        assert!(matches!(fit.pieces[0], Piece::Known { from: 5, to: 8, .. }));
    }

    #[test]
    fn copes_with_nothing() {
        assert!(fit(&[], &lines(&SONG)).pieces.is_empty());
        assert_eq!(fit(&heard(&["hello"]), &[]).coverage, 0.0);
    }
}
