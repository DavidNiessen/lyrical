//! Compares words regardless of case, accents and punctuation.

use unicode_normalization::UnicodeNormalization;

/// Lowercase letters and digits only, without accents.
pub fn normalize(word: &str) -> String {
    word.nfd()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| if c == 'ß' { vec!['s', 's'] } else { vec![c] })
        .collect()
}

pub fn words(text: &str) -> impl Iterator<Item = String> {
    text.split_whitespace()
        .map(normalize)
        .filter(|word| !word.is_empty())
}

/// 1 for the same word, 0 for words with nothing in common.
pub fn similarity(a: &str, b: &str) -> f32 {
    if a == b {
        return 1.0;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let longest = a.len().max(b.len());
    if longest == 0 {
        return 1.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cost = (diagonal + usize::from(x != y))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diagonal = std::mem::replace(&mut row[j + 1], cost);
        }
    }
    1.0 - row[b.len()] as f32 / longest as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_spelling_details() {
        assert_eq!(normalize("Straße,"), "strasse");
        assert_eq!(normalize("don’t"), normalize("Don't"));
        assert_eq!(normalize("Café!"), "cafe");
    }

    #[test]
    fn measures_likeness() {
        assert_eq!(similarity("night", "night"), 1.0);
        assert!(similarity("kissed", "kiss") > 0.6);
        assert!(similarity("sun", "echo") < 0.2);
    }
}
