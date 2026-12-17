// SPDX-License-Identifier: AGPL-3.0-only
//! Passage selection preserves whole paragraphs; it does not certify semantic relevance.
use serde_json::{json, Value};
use std::collections::HashSet;
/// Search terms of a text (English words, common words left out).
fn terms(s: &str) -> Vec<String> {
    crate::text::query_terms(s)
}
// Keep a short section's introduction, checklist and exceptions together.
fn sections(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut heading = String::new();
    let mut body = String::new();
    for line in text.lines() {
        if line.starts_with('#') {
            if !body.trim().is_empty() {
                out.push((heading.clone(), body.trim().to_owned()));
            }
            heading = line.to_owned();
            body.clear();
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    if !body.trim().is_empty() {
        out.push((heading, body.trim().to_owned()));
    }
    out.into_iter()
        .flat_map(|(h, b)| {
            if h.chars().count() + b.chars().count() <= 1300 {
                vec![(h, b)]
            } else {
                b.split("\n\n")
                    .filter(|b| !b.trim().is_empty())
                    .map(|b| (h.clone(), b.trim().to_owned()))
                    .collect()
            }
        })
        .collect()
}
pub fn passages(docs: &[Value], question: &str, queries: &[String]) -> Vec<Value> {
    let mut query_terms = terms(question);
    for t in terms(&queries.join(" ")) {
        if !query_terms.contains(&t) {
            query_terms.push(t);
        }
    }
    let weights: Vec<usize> = query_terms
        .iter()
        .map(|t| {
            let n = docs
                .iter()
                .filter(|d| d["body"].as_str().unwrap_or("").to_lowercase().contains(t))
                .count();
            (1 + docs.len() / (1 + n)).min(24)
        })
        .collect();
    let mut ranked = vec![];
    for (doc_index, doc) in docs.iter().enumerate() {
        let doc_title = doc["title"].as_str().unwrap_or("").to_lowercase();
        for (index, (heading, block)) in sections(doc["body"].as_str().unwrap_or(""))
            .into_iter()
            .enumerate()
        {
            let body = block.to_lowercase();
            let title = heading.to_lowercase();
            let score = query_terms
                .iter()
                .zip(&weights)
                .map(|(t, w)| {
                    w * (4 * usize::from(body.contains(t))
                        + usize::from(title.contains(t))
                        + (if index == 0 { 8 } else { 4 }) * usize::from(doc_title.contains(t)))
                })
                .sum::<usize>();
            if score == 0 || block.chars().count() + heading.chars().count() > 1300 {
                continue;
            }
            let text = if heading.is_empty() {
                block.to_owned()
            } else {
                format!("{heading}\n\n{block}")
            };
            ranked.push((score,doc_index,index,json!({"source_id":doc["id"],"title":doc["title"],"body":text,"original_uri":doc["original_uri"],"kit_document":doc["kit_document"]})));
        }
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut chars = 0;
    let mut per_source = std::collections::HashMap::<String, usize>::new();
    for (_, _, _, mut d) in ranked {
        let body = d["body"].as_str().unwrap();
        if !seen.insert(body.to_owned()) {
            continue;
        }
        let source = d["source_id"].as_str().unwrap_or("").to_owned();
        if per_source.get(&source).copied().unwrap_or(0) >= 2 {
            continue;
        }
        let len = body.chars().count();
        if chars + len > 3300 {
            continue;
        }
        chars += len;
        *per_source.entry(source).or_default() += 1;
        d["id"] = json!(format!("P{}", out.len() + 1));
        out.push(d);
        if out.len() == 8 {
            break;
        }
    }
    out
}
pub fn selected_docs(passages: &[Value], ids: &[Value]) -> Vec<Value> {
    // The small model is a reranker, not the sole authority for discarding evidence.
    // Keep the two highest lexical passages when selection is nonempty. All inputs
    // are still bounded by passages(), and whole paragraphs remain intact.
    let mut ids = ids.to_vec();
    if !ids.is_empty() {
        for p in passages.iter().take(2) {
            if !ids.contains(&p["id"]) {
                ids.push(p["id"].clone());
            }
        }
        // A selected document's bounded companion sections may contain the
        // contraindication/exception. The reranker must not remove them.
        let sources: HashSet<_> = passages
            .iter()
            .filter(|p| ids.contains(&p["id"]))
            .filter_map(|p| p["source_id"].as_str())
            .collect();
        for p in passages {
            if sources.contains(p["source_id"].as_str().unwrap_or("")) && !ids.contains(&p["id"]) {
                ids.push(p["id"].clone());
            }
        }
    }
    let mut out: Vec<Value> = vec![];
    for p in passages.iter().filter(|p| ids.contains(&p["id"])) {
        let id = p["source_id"].clone();
        if let Some(d) = out.iter_mut().find(|d| d["id"] == id) {
            let old = d["body"].as_str().unwrap();
            d["body"] = json!(format!("{old}\n\n{}", p["body"].as_str().unwrap()));
        } else {
            out.push(json!({"id":id,"title":p["title"],"body":p["body"],"original_uri":p["original_uri"],"kit_document":p["kit_document"]}));
        }
    }
    out
}

/// Append relevant sections from documents already selected, without replacing
/// existing evidence. The same total character budget still applies.
pub fn complete_context(selected: &mut [Value], documents: &[Value], question: &str) {
    let terms = terms(question);
    let q = crate::text::words(question);
    let asks = |list: &[&str]| q.iter().any(|w| list.iter().any(|s| w.starts_with(s)));
    let audience: &[&str] = if asks(&["baby", "babies", "infant", "newborn"]) {
        &["baby", "babies", "infant", "newborn", "under 1"]
    } else if asks(&["child", "kid", "toddler"]) {
        &["child", "kid", "toddler"]
    } else {
        &[]
    };
    let mut extra = vec![];
    for (i, selected_doc) in selected.iter().enumerate() {
        let Some(doc) = documents.iter().find(|d| d["id"] == selected_doc["id"]) else {
            continue;
        };
        let existing = selected_doc["body"].as_str().unwrap_or("");
        for (heading, body) in sections(doc["body"].as_str().unwrap_or("")) {
            if existing.contains(&body) {
                continue;
            }
            let score = terms
                .iter()
                .filter(|t| t.chars().count() >= 3 && heading.to_lowercase().contains(t.as_str()))
                .count()
                * 12
                + audience
                    .iter()
                    .filter(|t| body.to_lowercase().contains(**t))
                    .count()
                    * 6;
            if score == 0 {
                continue;
            }
            let text = format!("{heading}\n\n{body}");
            if text.chars().count() <= 1300 {
                extra.push((score, i, text));
            }
        }
    }
    extra.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut used = selected
        .iter()
        .map(|d| d["body"].as_str().unwrap_or("").chars().count())
        .sum::<usize>();
    for (_, i, text) in extra {
        let cost = text.chars().count() + 2;
        if used + cost > 3300 {
            continue;
        }
        let old = selected[i]["body"].as_str().unwrap_or("");
        selected[i]["body"] = json!(format!("{old}\n\n{text}"));
        used += cost;
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn terms_are_english_words() {
        let t = terms("Doesn\u{2019}t the bleeding stop?");
        assert!(t.contains(&"doesnt".to_string()), "{t:?}");
        assert!(t.contains(&"bleed".to_string()), "{t:?}");
        assert!(t.contains(&"stop".to_string()), "{t:?}");
        assert!(!t.contains(&"the".to_string()), "{t:?}");
    }

    use super::*;
    #[test]
    fn context_completion_preserves_existing_and_adds_audience_and_named_checklist() {
        let documents = vec![
            json!({"id":"medicine","body":"## How to use\n\nKeep the actions and exceptions.\n\n## Who can use it\n\nFor infants, check the separate product guidance.\n\n## Handover checklist\n\nRecord the main helper, the backup helper and the equipment."}),
        ];
        let original =
            json!({"id":"medicine","body":"## How to use\n\nKeep the actions and exceptions."});
        let mut selected = vec![original.clone()];
        complete_context(
            &mut selected,
            &documents,
            "Can I use it on my baby? Show the handover checklist too",
        );
        let body = selected[0]["body"].as_str().unwrap();
        assert!(body.starts_with(original["body"].as_str().unwrap()));
        assert!(body.contains("For infants, check the separate product guidance"));
        assert!(body.contains("backup helper"));
        let mut unrelated = vec![original.clone()];
        complete_context(&mut unrelated, &documents, "map search");
        assert_eq!(unrelated, vec![original]);
        let mut full = vec![json!({"id":"medicine","body":"keep".repeat(1649)})];
        let before = full.clone();
        complete_context(&mut full, &documents, "handover checklist");
        assert_eq!(
            full, before,
            "Budget cannot be met by deleting earlier conditions"
        );
    }
    #[test]
    fn selected_source_companion_is_not_discarded() {
        let passages = vec![
            json!({"id":"P1","source_id":"a","title":"A","body":"First paragraph"}),
            json!({"id":"P2","source_id":"b","title":"B","body":"Another document"}),
            json!({"id":"P3","source_id":"a","title":"A","body":"Prohibitions and exceptions from the same source"}),
        ];
        let selected = selected_docs(&passages, &[json!("P1")]);
        assert!(selected[0]["body"]
            .as_str()
            .unwrap()
            .contains("Prohibitions and exceptions"));
        assert!(selected_docs(&passages, &[]).is_empty());
    }
    #[test]
    fn title_match_keeps_checklist_and_following_exception_in_same_section() {
        let d = json!({"id":"kit","title":"Supplies","body":"# Supplies\n\n## Getting ready\n\nHow to get ready.\n\n- Water\n- Food\n- Your medicines\n\nBut adjust the kit to your own needs.\n\n## Source\n\nRecord"});
        let p = passages(&[d], "Supplies", &[]);
        assert!(p[0]["body"].as_str().unwrap().contains("- Water"));
        assert!(p.iter().any(|v| {
            let b = v["body"].as_str().unwrap();
            b.contains("- Water") && b.contains("But adjust the kit")
        }));
    }
    #[test]
    fn isolates_question_paragraph_without_cutting_conditions() {
        let docs = vec![
            json!({"id":"a","title":"Power cuts","body":"## Fridge\n\nKeep the fridge door closed. The time is not a guarantee, so also check the temperature.\n\n## Solar\n\nAn electrician checks how solar panels connect to the grid."}),
        ];
        let p = passages(&docs, "Can I open the fridge door?", &["fridge".into()]);
        assert_eq!(p.len(), 1);
        assert!(p[0]["body"].as_str().unwrap().contains("not a guarantee"));
        assert!(!p[0]["body"].as_str().unwrap().contains("electrician"));
        let selected = selected_docs(&p, &[json!("P1")]);
        assert_eq!(selected[0]["id"], "a");
    }
    #[test]
    fn unrelated_and_oversized_blocks_are_not_silently_truncated() {
        assert!(passages(
            &[json!({"id":"x","body":"fridge ".repeat(900)})],
            "fridge",
            &[]
        )
        .is_empty());
        assert!(passages(&[json!({"id":"x","body":"Something else"})], "fridge", &[]).is_empty());
    }
    #[test]
    fn reranker_cannot_drop_both_top_passages_or_override_empty_selection() {
        let p: Vec<_> = (1..=5).map(|i| json!({"id":format!("P{i}"),"source_id":format!("doc{i}"),"title":"t","body":format!("whole paragraph {i}")})).collect();
        assert!(selected_docs(&p, &[]).is_empty());
        let d = selected_docs(&p, &[json!("P3"), json!("P4"), json!("P5")]);
        assert_eq!(d.len(), 5);
        assert_eq!(d[1]["body"], "whole paragraph 2");
    }
}
