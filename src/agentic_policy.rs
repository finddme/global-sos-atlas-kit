use serde_json::{json, Value};

pub fn query_schema() -> Value {
    json!({"type":"json_schema","schema":{"type":"object","properties":{"language":{"type":"string","maxLength":40},"queries":{"type":"array","items":{"type":"string","maxLength":256},"minItems":1,"maxItems":3}},"required":["language","queries"],"additionalProperties":false}})
}
// Treat model output as data only. No shell evaluation, no question-specific dictionary.
pub fn queries(raw: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return vec![];
    };
    let mut result = vec![];
    if let Some(a) = v["queries"].as_array() {
        for s in a.iter().take(3).filter_map(Value::as_str) {
            if s.chars().count() > 256 {
                continue;
            }
            let clean: String = s
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || c.is_whitespace() {
                        c
                    } else {
                        ' '
                    }
                })
                .collect();
            let words: Vec<_> = clean.split_whitespace().collect();
            if words.is_empty() {
                continue;
            }
            let q = words.join(" ");
            if !result.contains(&q) {
                result.push(q);
            }
        }
    }
    result
}
pub fn relaxed(q: &str) -> Vec<String> {
    if q.split_whitespace().count() < 2 {
        return vec![];
    }
    q.split_whitespace()
        .filter(|w| w.chars().count() >= 2)
        .take(6)
        .map(str::to_owned)
        .collect()
}
pub fn relevance(doc: &Value, queries: &[String]) -> usize {
    let title = doc["title"].as_str().unwrap_or("").to_lowercase();
    let body = doc["body"].as_str().unwrap_or("").to_lowercase();
    let mut terms = vec![];
    for q in queries {
        for w in q.split_whitespace() {
            let w = w.to_lowercase();
            if !terms.contains(&w) {
                terms.push(w);
            }
        }
    }
    terms
        .iter()
        .map(|t| {
            if title.contains(t) {
                4
            } else if body.contains(t) {
                1
            } else {
                0
            }
        })
        .sum()
}
#[cfg(test)]
mod tests {
    #[test]
    fn query_schema_asks_for_the_question_language() {
        let s = query_schema();
        assert_eq!(s["schema"]["required"], json!(["language", "queries"]));
        assert_eq!(s["schema"]["properties"]["language"]["type"], "string");
    }

    use super::*;
    #[test]
    fn validates_json_and_size_not_word_count() {
        assert!(queries("ORS water").is_empty());
        assert_eq!(
            queries(r#"{"queries":["ORS sachet in a cup of water"]}"#),
            vec!["ORS sachet in a cup of water"]
        );
        assert!(queries(&json!({"queries":["a".repeat(257)]}).to_string()).is_empty());
    }
    #[test]
    fn normalizes_and_deduplicates() {
        assert_eq!(
            queries(r#"{"queries":["**ORS** + water","ORS water"]}"#),
            vec!["ORS water"]
        );
    }
    #[test]
    fn bounded_relaxation() {
        assert_eq!(relaxed("ORS dilution"), vec!["ORS", "dilution"]);
        assert!(relaxed("ORS").is_empty());
    }
    #[test]
    fn ranks_title_above_body() {
        let qs = vec!["chemical alert".into()];
        assert!(
            relevance(&json!({"title":"Chemical alert","body":""}), &qs)
                > relevance(&json!({"title":"Other","body":"Chemical alert"}), &qs)
        );
    }
}
