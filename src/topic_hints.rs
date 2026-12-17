// SPDX-License-Identifier: AGPL-3.0-only
//! Deterministic help for the small model's retrieval.
//!
//! The model writes broad search terms ("emergency what to do") that miss the
//! words the core documents actually use. A fixed, reviewed table adds the
//! core documents' own title words for common emergency topics.

/// (question words or phrases, extra search queries). Queries are words from
/// the titles of the kit's documents, so each one finds them.
const TOPICS: &[(&[&str], &[&str])] = &[
    (
        &[
            "poison",
            "poisoned",
            "poisoning",
            "swallow",
            "swallowed",
            "bleach",
            "overdose",
        ],
        &["poisoning"],
    ),
    (
        &[
            "earthquake",
            "earthquakes",
            "quake",
            "aftershock",
            "aftershocks",
        ],
        &["earthquake"],
    ),
    (&["flood", "floods", "flooding", "flooded"], &["flood"]),
    (&["tsunami"], &["tsunami"]),
    (&["wildfire", "bushfire", "forest fire"], &["wildfire"]),
    (
        &[
            "go bag",
            "grab bag",
            "emergency kit",
            "emergency bag",
            "supplies",
            "pack",
        ],
        &["emergency supplies"],
    ),
    (
        &[
            "power cut",
            "power cuts",
            "power outage",
            "blackout",
            "no power",
            "no electricity",
        ],
        &["power cuts"],
    ),
    (
        &["no water", "water cut", "water outage", "store water"],
        &["storing water"],
    ),
    (
        &["purify", "boil water", "treat water", "safe to drink"],
        &["purify water"],
    ),
    (
        &["chemical", "gas leak", "toxic gas", "fumes"],
        &["chemical emergency"],
    ),
    (
        &["radiation", "radioactive", "nuclear"],
        &["radiation emergency"],
    ),
    (&["carbon monoxide", "generator"], &["carbon monoxide"]),
    (
        &["no signal", "no phone", "no internet", "phone line"],
        &["no phone"],
    ),
    (
        &["war", "conflict", "checkpoint", "checkpoints", "air raid"],
        &["war zone"],
    ),
];
const MAX_HINTS: usize = 3;

/// Extra search queries for the question, most specific topic first.
pub fn hints(question: &str) -> Vec<String> {
    let padded = format!(" {} ", crate::text::words(question).join(" "));
    let mut out: Vec<String> = Vec::new();
    for (words, queries) in TOPICS {
        if words.iter().any(|w| padded.contains(&format!(" {w} "))) {
            for q in *queries {
                if out.len() < MAX_HINTS && !out.iter().any(|o| o == q) {
                    out.push((*q).to_owned());
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_topics() {
        assert!(hints("my child swallowed bleach").contains(&"poisoning".to_owned()));
        assert_eq!(hints("What goes in a go bag?"), ["emergency supplies"]);
        assert!(hints("How do I treat a burn?").is_empty());
    }

    #[test]
    fn topics_match_whole_words_and_stay_bounded() {
        assert_eq!(hints("There's a POWER CUT, what now?"), ["power cuts"]);
        // "warm" must not trigger the war topic, nor "packet" the supplies topic.
        assert!(hints("How do I keep warm with a packet of soup?").is_empty());
        assert!(hints("war flood earthquake tsunami power cut").len() <= MAX_HINTS);
    }
}
