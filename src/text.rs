// SPDX-License-Identifier: AGPL-3.0-only
//! English word handling shared by the library search and the AI grounding.
use unicode_casefold::UnicodeCaseFold;

/// Common words that say nothing about the topic ("what do I do if ...").
pub const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "can", "could", "do", "does", "for", "from",
    "get", "has", "have", "how", "i", "if", "in", "is", "it", "its", "me", "my", "of", "on", "or",
    "our", "should", "so", "that", "the", "there", "this", "to", "we", "what", "when", "where",
    "which", "who", "why", "will", "with", "would", "you", "your",
];
/// Lower-case words; apostrophes (straight or curly) are dropped so "doesn't"
/// is one word however it is typed.
pub fn words(s: &str) -> Vec<String> {
    s.case_fold()
        .filter(|c| !matches!(c, '\'' | '\u{2019}' | '\u{2018}'))
        .collect::<String>()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}
/// Search terms of a query: common words are left out unless nothing else is
/// left, and endings are dropped so "wounds" finds "wound".
pub fn query_terms(query: &str) -> Vec<String> {
    let all = words(query);
    let topical: Vec<String> = all
        .iter()
        .filter(|w| !STOP_WORDS.contains(&w.as_str()))
        .cloned()
        .collect();
    let mut terms: Vec<String> = Vec::new();
    for w in if topical.is_empty() { all } else { topical } {
        // Word endings are dropped when a stem of 4+ letters is left, so the
        // term also finds the other forms ("cooking" finds "cook", "cooked"). "-ed" is kept: "contaminated" must not
        // become "contaminat" and rank soil pages first for "contaminated water".
        let stem = ["ing", "s"]
            .iter()
            .find(|e| w.ends_with(*e) && !w.ends_with("ss") && w.len() >= e.len() + 4)
            .map(|e| w[..w.len() - e.len()].to_string());
        // "pregnant" and "pregnancy" share no ending the rule above drops.
        let t = if w.starts_with("pregnan") {
            "pregnan".to_owned()
        } else {
            stem.unwrap_or(w)
        };
        if !terms.contains(&t) {
            terms.push(t);
        }
    }
    terms
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pregnant_and_pregnancy_share_a_term() {
        for q in ["pregnant", "pregnancy", "pregnancies"] {
            assert_eq!(query_terms(q), ["pregnan"], "{q}");
        }
        assert_eq!(query_terms("bleeding"), ["bleed"]);
    }
}
