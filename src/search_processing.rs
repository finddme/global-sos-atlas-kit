use crate::agentic_policy;
use serde_json::{json, Value};
use std::time::Instant;

// Character count is a preview target, not a model token budget.
// Never silently cut a condition or negation out of a paragraph.
pub fn excerpt(doc: &Value, queries: &[String], question: &str, target: usize) -> String {
    let body = doc["body"].as_str().unwrap_or("");
    let terms = terms(&format!("{} {}", queries.join(" "), question));
    let compact_blocks: Vec<String> = body
        .split("\n\n")
        .map(|b| b.to_lowercase().split_whitespace().collect())
        .collect();
    let weights: Vec<usize> = terms
        .iter()
        .map(|t| {
            1 + 8 / compact_blocks
                .iter()
                .filter(|b| b.contains(t))
                .count()
                .max(1)
        })
        .collect();
    let mut heading = "";
    let mut blocks = vec![];
    for (index, block) in body.split("\n\n").enumerate() {
        let block = block.trim();
        if block.is_empty() {
            continue;
        }
        if block
            .lines()
            .all(|l| l.trim().starts_with('#') || l.trim().starts_with("<!--"))
        {
            if block.starts_with('#') {
                heading = block;
            }
            continue;
        }
        let h = if block.starts_with('#') { "" } else { heading };
        let lower: String = block.to_lowercase().split_whitespace().collect();
        let hlower: String = h.to_lowercase().split_whitespace().collect();
        let score = terms
            .iter()
            .zip(&weights)
            .map(|(t, w)| {
                w * (4 * usize::from(lower.contains(t)) + usize::from(hlower.contains(t)))
            })
            .sum::<usize>();
        blocks.push((index, block, h, score));
        if block.starts_with('#') {
            heading = block.lines().next().unwrap_or(heading);
        }
    }
    blocks.sort_by(|a, b| b.3.cmp(&a.3).then(a.0.cmp(&b.0)));
    let mut chosen = vec![];
    let mut used = 0;
    for (i, block, h, _) in blocks {
        let len = block.chars().count() + h.chars().count() + 2;
        if chosen.is_empty() || used + len <= target {
            // Explicitly signal an unreasonably large block instead of returning only headings.
            if chosen.is_empty() && len > target.max(512) {
                return String::new();
            }
            chosen.push((i, block, h));
            used += len;
        }
        if used >= target {
            break;
        }
    }
    chosen.sort_by_key(|x| x.0);
    let mut previous = "";
    let mut out = vec![];
    for (_, block, h) in chosen {
        if !h.is_empty() && h != previous {
            out.push(h);
            previous = h;
        }
        out.push(block);
    }
    out.join("\n\n")
}
/// Search terms of a text (English words, common words left out).
fn terms(s: &str) -> Vec<String> {
    crate::text::query_terms(s)
}
pub struct SearchResult {
    pub queries: Vec<String>,
    pub tools: Vec<Value>,
    pub candidates: Vec<Value>,
}
#[cfg(test)]
pub fn search<F>(raw: &str, question: &str, fetch: F) -> Result<SearchResult, String>
where
    F: FnMut(&str) -> Result<Vec<Value>, String>,
{
    search_with_hints(raw, question, &[], fetch)
}
/// `hints` (fixed topic queries) run before the model's queries, so their
/// documents come first when the result lists are interleaved.
pub fn search_with_hints<F>(
    raw: &str,
    _question: &str,
    hints: &[String],
    mut fetch: F,
) -> Result<SearchResult, String>
where
    F: FnMut(&str) -> Result<Vec<Value>, String>,
{
    let mut initial: Vec<String> = hints.to_vec();
    for q in agentic_policy::queries(raw) {
        if !initial.contains(&q) {
            initial.push(q);
        }
    }
    let mut queue: Vec<(String, bool)> = initial.iter().cloned().map(|q| (q, false)).collect();
    let mut seen = vec![];
    let mut cursor = 0;
    let mut lists = vec![];
    let mut tools = vec![];
    while cursor < queue.len() && tools.len() < 9 {
        let (q, retry) = queue[cursor].clone();
        cursor += 1;
        if seen.contains(&q) {
            continue;
        }
        seen.push(q.clone());
        let now = Instant::now();
        let mut docs = fetch(&q)?;
        if docs.is_empty() && !retry {
            for term in agentic_policy::relaxed(&q) {
                queue.push((term, true));
            }
        }
        docs.sort_by_key(|d| std::cmp::Reverse(agentic_policy::relevance(d, &initial)));
        tools.push(json!({"query":q,"retry":retry,"elapsed_ms":now.elapsed().as_millis(),"hits":docs.len(),"hit_ids":docs.iter().map(|d|d["id"].clone()).collect::<Vec<_>>()}));
        lists.push(docs);
    }
    let mut candidates: Vec<Value> = vec![];
    for rank in 0..24 {
        for list in &lists {
            if let Some(d) = list.get(rank) {
                if candidates.len() < 24 && !candidates.iter().any(|c| c["id"] == d["id"]) {
                    candidates.push(d.clone());
                }
            }
        }
    }

    Ok(SearchResult {
        queries: initial,
        tools,
        candidates,
    })
}
#[cfg(test)]
mod tests {
    #[test]
    fn queries_split_into_english_terms() {
        let t = terms("boil water. Boiling water, wounds");
        assert_eq!(t, vec!["boil", "water", "wound"]);
    }

    use super::*;
    #[test]
    fn long_safety_paragraph_not_replaced_with_heading() {
        let paragraph = format!(
            "{} If you are told to shelter indoors during a chemical alert, do not go outside.",
            "Check. ".repeat(40)
        );
        let body = format!("## Alert\n\n{paragraph}\n\n## Other\n\nShort line.");
        let v = excerpt(
            &json!({"body":body}),
            &["alert".into()],
            "shelter indoors",
            260,
        );
        assert!(v.contains(&paragraph));
        assert!(v.contains("do not go outside."));
    }
    #[test]
    fn question_keeps_specific_condition() {
        let body="## Drinking supplies\n\nIn a power cut, freeze bottles in advance.\n\n## Building pumps\n\nA booster pump needs electricity. Having a generator does not mean the pump runs by itself.";
        let v = excerpt(
            &json!({"body":body}),
            &["power cut".into()],
            "booster pump generator",
            30,
        );
        assert!(v.contains("does not mean the pump runs by itself."));
        assert!(!v.contains("freeze"));
    }
    #[test]
    fn headings_alone_are_not_evidence() {
        assert!(excerpt(&json!({"body":"## Alert\n\n### Evacuate"}), &[], "", 260).is_empty());
    }
    #[test]
    fn oversized_block_is_explicit() {
        let doc = json!({"id":"long","title":"Long document","body":"a".repeat(5000)});
        assert!(excerpt(&doc, &[], "", 260).is_empty());
        let result = search(r#"{"queries":["long document"]}"#, "", |_| {
            Ok(vec![doc.clone()])
        })
        .unwrap();
        assert_eq!(result.candidates.len(), 1);
    }
    #[test]
    fn bounded_retries_preserve_long_initial_queries() {
        let raw = r#"{"queries":["chemical alert basement","ORS sachet water amount","alert all clear"]}"#;
        let mut seen = vec![];
        let r = search(raw, "", |q| {
            seen.push(q.to_string());
            Ok(vec![])
        })
        .unwrap();
        assert_eq!(
            &seen[..3],
            &[
                "chemical alert basement",
                "ORS sachet water amount",
                "alert all clear"
            ]
        );
        assert!(seen.len() <= 9);
        assert_eq!(r.queries.len(), 3);
    }
}
