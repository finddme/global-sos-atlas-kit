// SPDX-License-Identifier: AGPL-3.0-only
//! Runtime contracts. Passing these checks is not a semantic safety certification.
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    Cancelled,
    Deadline,
    Budget,
    Context,
    Length,
    Repetition,
    Protocol,
    Schema,
    NoEvidence,
    Freshness,
    UnsupportedClaim,
    Memory,
    Asset,
    Engine,
    Internal,
}
#[derive(Debug, Clone)]
pub struct Failure {
    pub code: Code,
    pub detail: String,
}
impl Failure {
    pub fn new(code: Code, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }
    pub fn stops_engine(&self) -> bool {
        matches!(
            self.code,
            Code::Deadline | Code::Repetition | Code::Protocol | Code::Engine | Code::Memory
        )
    }
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{:?}] {}", self.code, self.detail)
    }
}
impl From<String> for Failure {
    fn from(s: String) -> Self {
        Self::new(Code::Internal, s)
    }
}
impl From<&str> for Failure {
    fn from(s: &str) -> Self {
        Self::new(
            if s == "Cancelled" {
                Code::Cancelled
            } else {
                Code::Internal
            },
            s,
        )
    }
}
pub type Result<T> = std::result::Result<T, Failure>;
pub fn fail(code: Code, detail: impl Into<String>) -> Failure {
    Failure::new(code, detail)
}
pub const CONTEXT: usize = 4096;
// Output completeness is determined by engine EOS/limit, not a display-length guess.
// Keep a generous resource ceiling; a complete checklist may legitimately exceed 1200 chars.
pub const ANSWER_CHARS: usize = 16_000;
pub const ANSWER_THINKING_TOKENS: usize = 512;
pub struct Budget {
    pub start: Instant,
    pub calls: usize,
    pub reserved: usize,
    pub stage: &'static str,
}
impl Budget {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            calls: 0,
            reserved: 0,
            stage: "query",
        }
    }
    pub fn remaining(&self) -> Result<Duration> {
        Duration::from_secs(240)
            .checked_sub(self.start.elapsed())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| {
                fail(
                    Code::Deadline,
                    "The question took longer than 240 seconds. Stopping the model.",
                )
            })
    }
    pub fn reserve(&mut self, n: usize) -> Result<()> {
        self.remaining()?;
        if self.calls >= 6 || self.reserved + n > 4000 {
            return Err(fail(
                Code::Budget,
                "Over the per-question limit of 6 model calls and 4000 reserved output tokens.",
            ));
        }
        self.calls += 1;
        self.reserved += n;
        Ok(())
    }
}
pub fn validate(v: &Value, schema: &Value) -> Result<()> {
    let bad = || {
        fail(
            Code::Schema,
            "The model output does not match the requested format (type, field or range).",
        )
    };
    if let Some(items) = schema["enum"].as_array() {
        if !items.contains(v) {
            return Err(bad());
        }
    }
    match schema["type"].as_str() {
        Some("object") => {
            let obj = v.as_object().ok_or_else(bad)?;
            if let Some(keys) = schema["required"].as_array() {
                for k in keys {
                    if !obj.contains_key(k.as_str().ok_or_else(bad)?) {
                        return Err(bad());
                    }
                }
            }
            for (k, value) in obj {
                if let Some(s) = schema["properties"].get(k) {
                    validate(value, s)?;
                } else if schema["additionalProperties"] == false {
                    return Err(bad());
                }
            }
        }
        Some("array") => {
            let a = v.as_array().ok_or_else(bad)?;
            if a.len() < schema["minItems"].as_u64().unwrap_or(0) as usize
                || a.len() > schema["maxItems"].as_u64().unwrap_or(u64::MAX) as usize
            {
                return Err(bad());
            }
            let mut seen = HashSet::new();
            for item in a {
                validate(item, &schema["items"])?;
                if !seen.insert(item.to_string()) {
                    return Err(fail(Code::Schema, "The model returned a duplicate item."));
                }
            }
        }
        Some("string") => {
            let s = v.as_str().ok_or_else(bad)?;
            if s.trim().is_empty()
                || s.chars().count() < schema["minLength"].as_u64().unwrap_or(0) as usize
                || s.chars().count() > schema["maxLength"].as_u64().unwrap_or(u64::MAX) as usize
            {
                return Err(bad());
            }
        }
        Some("integer") => {
            if !v.is_i64() && !v.is_u64() {
                return Err(bad());
            }
        }
        _ => {}
    }
    Ok(())
}
pub fn repetitive(s: &str) -> bool {
    let c: Vec<_> = s.chars().collect();
    // A long periodic tail is stronger evidence than a repeated short safety word.
    for width in 8..=80 {
        if c.len() >= width * 4 {
            let end = c.len();
            let pattern = &c[end - width..];
            if pattern.iter().any(|c| c.is_alphanumeric())
                && (2..=4).all(|i| &c[end - width * i..end - width * (i - 1)] == pattern)
            {
                return true;
            }
        }
    }
    s.ends_with(&" ".repeat(160)) || s.ends_with(&"\n".repeat(80))
}
pub fn completion(v: &Value) -> Result<bool> {
    if v["truncated"] == true {
        return Err(fail(
            Code::Context,
            "The engine reported that the input was cut to fit the context.",
        ));
    }
    if v["stopped_limit"] == true || v["stop_type"] == "limit" {
        return Ok(false);
    }
    if v["stop_type"] != "eos" || v["stop"] == false {
        return Err(fail(
            Code::Protocol,
            "The engine did not report a normal end of generation (EOS).",
        ));
    }
    let text = v["content"]
        .as_str()
        .ok_or_else(|| fail(Code::Protocol, "The response has no body."))?;
    if repetitive(text) {
        return Err(fail(Code::Repetition, "Repeated generation detected."));
    }
    Ok(true)
}
/// Digits of other scripts as ASCII, and Chinese numerals before a unit
/// (十分钟 → 10分钟), so the number check sees them.
fn ascii_numbers(s: &str) -> String {
    const ZEROS: [u32; 7] = [0xFF10, 0x0660, 0x06F0, 0x0966, 0x09E6, 0x0E50, 0x0A66];
    const UNITS: [&str; 14] = [
        "分钟", "分鐘", "秒", "小时", "小時", "天", "周", "度", "毫升", "升", "毫克", "克", "片",
        "岁",
    ];
    let digit = |c: char| {
        ZEROS
            .iter()
            .find(|&&z| (z..z + 10).contains(&(c as u32)))
            .map(|&z| char::from(b'0' + (c as u32 - z) as u8))
    };
    let han = |c: char| {
        "零〇一二两三四五六七八九".find(c).map(|i| {
            let i = "零〇一二两三四五六七八九"[..i].chars().count() as u64;
            [0, 0, 1, 2, 2, 3, 4, 5, 6, 7, 8, 9][i as usize]
        })
    };
    let place = |c: char| match c {
        '十' => Some(10),
        '百' => Some(100),
        '千' => Some(1000),
        _ => None,
    };
    let chars: Vec<char> = s.chars().map(|c| digit(c).unwrap_or(c)).collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let mut j = i;
        while j < chars.len() && (han(chars[j]).is_some() || place(chars[j]).is_some()) {
            j += 1;
        }
        let rest: String = chars[j..].iter().take(2).collect();
        if j > i && UNITS.iter().any(|u| rest.starts_with(u)) {
            let (mut total, mut current) = (0u64, 0u64);
            for &c in &chars[i..j] {
                if let Some(d) = han(c) {
                    current = d;
                } else if let Some(p) = place(c) {
                    total += current.max(1) * p;
                    current = 0;
                }
            }
            out.push_str(&format!(" {} ", total + current));
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}
/// "1,5" as "1.5", the way many languages write decimals. Thousands ("1,000")
/// and lists ("1,2,3") are left alone.
fn decimal_points(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    let separator = |i: usize| matches!(chars.get(i), Some(',' | '.'));
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        let decimal = c == ',' && i > 0 && digit(i - 1) && digit(i + 1) && {
            let start = (0..i).rev().take_while(|&j| digit(j)).last().unwrap_or(i);
            let end = (i + 1..).take_while(|&j| digit(j)).last().unwrap_or(i) + 1;
            let listed_before = start >= 2 && separator(start - 1) && digit(start - 2);
            let listed_after = separator(end) && digit(end + 1);
            end - i - 1 <= 2 && !listed_before && !listed_after
        };
        out.push(if decimal { '.' } else { c });
    }
    out
}
pub fn numbers(s: &str) -> HashSet<String> {
    let s = &decimal_points(&ascii_numbers(s));
    let content = s
        .lines()
        .map(|line| {
            let line = line.trim_start();
            let marker_line = line.trim_start_matches('#').trim_start();
            let marker_line = marker_line.strip_prefix("**").unwrap_or(marker_line);
            if let Some((prefix, rest)) = marker_line.split_once(' ') {
                let prefix = prefix.trim_end_matches('*');
                let digits = prefix.trim_end_matches(['.', ')']);
                if digits.len() < prefix.len()
                    && !digits.is_empty()
                    && digits.chars().all(|c| c.is_ascii_digit())
                {
                    return rest;
                }
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n");
    content
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .filter(|s| s.chars().any(|c| c.is_ascii_digit()))
        .map(|s| s.trim_matches('.').to_string())
        .collect()
}
/// The answer of a model without a thought channel. An empty `<think>` block
/// (Qwen with thinking off) is dropped; any other reasoning markup is refused.
pub fn plain_answer(raw: &str) -> Result<String> {
    let mut text = raw.trim();
    if let Some(rest) = text.strip_prefix("<think>") {
        match rest.split_once("</think>") {
            Some((inside, after)) if inside.trim().is_empty() => text = after.trim(),
            _ => {
                return Err(fail(
                    Code::Protocol,
                    "The answer contains reasoning markup.",
                ))
            }
        }
    }
    if text.is_empty() {
        return Err(fail(Code::Protocol, "The answer is empty."));
    }
    if ["<think>", "</think>", "<|channel>", "<channel|>"]
        .iter()
        .any(|t| text.contains(t))
    {
        return Err(fail(
            Code::Protocol,
            "The answer contains reasoning markup.",
        ));
    }
    Ok(text.to_owned())
}
pub fn thinking_answer(raw: &str) -> Result<String> {
    let body = raw
        .trim_start()
        .strip_prefix("<|channel>thought")
        .ok_or_else(|| {
            fail(
                Code::Protocol,
                "Cannot find the thinking and final answer channels.",
            )
        })?;
    let (_, answer) = body.split_once("<channel|>").ok_or_else(|| {
        fail(
            Code::Protocol,
            "The thinking channel ended without a final answer.",
        )
    })?;
    let answer = answer.trim();
    if answer.is_empty() || answer.contains("<channel|>") || answer.contains("<|channel>") {
        return Err(fail(Code::Protocol, "Invalid final answer channel."));
    }
    Ok(answer.to_owned())
}
pub fn answer_check(text: &str, evidence: &str) -> Result<()> {
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(fail(
            Code::Protocol,
            "The answer contains terminal control characters.",
        ));
    }
    if text.chars().count() >= ANSWER_CHARS {
        return Err(fail(
            Code::Length,
            "The answer is longer than the display limit. Check the documents.",
        ));
    }
    if repetitive(text) {
        return Err(fail(
            Code::Repetition,
            "The answer repeats the same content.",
        ));
    }
    if text.contains("<|") || text.contains("[INST]") || text.contains("source_ids") {
        return Err(fail(
            Code::Protocol,
            "The answer exposed an internal role token.",
        ));
    }
    // Conservative tripwire, not validation of units, negation, or semantic support.
    if !numbers(text).is_subset(&numbers(evidence)) {
        return Err(fail(
            Code::UnsupportedClaim,
            "The answer has a number that is not in the selected documents. Check the documents.",
        ));
    }
    // Conservative lexical tripwire for newly invented exclusivity. This does
    // not establish semantic entailment (including the converse of a condition).
    let (lower_text, lower_evidence) = (text.to_lowercase(), evidence.to_lowercase());
    for phrase in EXCLUSIVE {
        if lower_text.contains(phrase) && !lower_evidence.contains(phrase) {
            return Err(fail(
                Code::UnsupportedClaim,
                "The answer adds a limiting or absolute phrase that is not in the documents. Check the conditions in the documents.",
            ));
        }
    }
    if copied_prohibition_lost(text, evidence) {
        return Err(fail(
            Code::UnsupportedClaim,
            "The answer copies a prohibition from the documents but drops the \"not\". Check the documents.",
        ));
    }
    if energy_is_called_duration(text) {
        return Err(fail(
            Code::UnsupportedClaim,
            "The answer gives an amount of energy as a length of time. Energy (Wh) and run time are different.",
        ));
    }
    Ok(())
}

/// `answer_check`, and for answers based on unadapted NHS copies
/// (`kit_documents`), no mention of the NHS: an AI answer adapts the text, so
/// it must not present the NHS as its source (NHS website terms 3.6).
pub fn grounded_check(text: &str, evidence: &str, kit_documents: bool) -> Result<()> {
    answer_check(text, evidence)?;
    if kit_documents && crate::text::words(text).iter().any(|w| w == "nhs") {
        return Err(fail(
            Code::UnsupportedClaim,
            "The answer names the NHS. Answers based on kit documents must not name a publisher as the source.",
        ));
    }
    Ok(())
}

/// Phrases that turn a condition into an exclusive or absolute rule.
const EXCLUSIVE: [&str; 6] = [
    "only if",
    "only when",
    "in all cases",
    "without exception",
    "no matter what",
    "under any circumstances",
];

/// The kit refuses to answer when no document text supports an answer.
pub fn require_evidence(bodies: &[&str]) -> Result<()> {
    if bodies.iter().all(|b| b.trim().is_empty()) {
        return Err(fail(Code::NoEvidence, crate::agent_prompts::NO_SOURCE));
    }
    Ok(())
}

// Catch the explicit dimensional error "the energy is 1.46 days". This is
// deliberately narrow, not a calculator or a general dimensional proof.
fn energy_is_called_duration(text: &str) -> bool {
    let words: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '.'))
        .map(|w| w.trim_matches('.').to_owned())
        .filter(|w| !w.is_empty())
        .collect();
    let subject = ["energy", "load", "use", "usage", "consumption"];
    for (i, pair) in words.windows(2).enumerate() {
        if !(subject.contains(&pair[0].as_str()) && pair[1] == "is") {
            continue;
        }
        let mut rest = words[i + 2..].iter();
        let mut value = rest.next();
        while value
            .is_some_and(|w| ["about", "roughly", "around", "approximately"].contains(&w.as_str()))
        {
            value = rest.next();
        }
        let Some(value) = value else { continue };
        // "1.46 days" or "1.46days"
        let digits = value
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(value.len());
        if digits == 0 {
            continue;
        }
        let unit = if digits < value.len() {
            value[digits..].to_owned()
        } else {
            rest.next().cloned().unwrap_or_default()
        };
        if ["h", "hour", "hours", "minute", "minutes", "day", "days"].contains(&unit.as_str()) {
            return true;
        }
    }
    false
}

// Detect near-verbatim copying with a dropped prohibition, not arbitrary NLI.
// Two-sided overlap avoids treating a short positive fragment as a reversal of
// an unrelated long sentence. Ambiguous cases remain subject to source review.
fn copied_prohibition_lost(answer: &str, evidence: &str) -> bool {
    // (words, letters without spaces) for each sentence long enough to compare.
    fn sentences(s: &str) -> Vec<(Vec<String>, String)> {
        s.split(['.', '\n', '!', '?', ':', ';'])
            .map(|s| {
                let words: Vec<String> = s
                    .split_whitespace()
                    .map(|w| {
                        w.chars()
                            .filter(|c| c.is_alphanumeric())
                            .flat_map(char::to_lowercase)
                            .collect::<String>()
                    })
                    .filter(|w| !w.is_empty())
                    .collect();
                let compact = words.concat();
                (words, compact)
            })
            .filter(|(_, c)| c.chars().count() >= 16)
            .collect()
    }
    fn negative(words: &[String]) -> bool {
        words.iter().any(|w| {
            [
                "not", "never", "no", "nor", "cannot", "avoid", "dont", "doesnt", "didnt",
                "shouldnt", "mustnt", "wont", "cant", "isnt", "arent",
            ]
            .contains(&w.as_str())
        })
    }
    fn grams(s: &str) -> HashSet<String> {
        s.chars()
            .collect::<Vec<_>>()
            .windows(4)
            .map(|w| w.iter().collect())
            .collect()
    }
    let prohibitions: Vec<_> = sentences(evidence)
        .iter()
        .filter(|(w, _)| negative(w))
        .map(|(_, c)| grams(c))
        .collect();
    for (_, sentence) in sentences(answer).iter().filter(|(w, _)| !negative(w)) {
        let words = grams(sentence);
        for source in &prohibitions {
            let overlap = words.intersection(source).count();
            if overlap * 100 >= words.len() * 70 && overlap * 100 >= source.len() * 55 {
                return true;
            }
        }
    }
    false
}
pub fn fallback_queries(q: &str) -> Value {
    let terms: Vec<_> = crate::text::query_terms(q)
        .into_iter()
        .take(3)
        .map(|s| s.chars().take(80).collect::<String>())
        .collect();
    json!({"queries":terms})
}
/// "Is the shelter open tomorrow?" asks for live status that offline
/// documents cannot give.
pub fn needs_live_status(q: &str) -> bool {
    let words = crate::text::words(q);
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    has(&[
        "now",
        "currently",
        "current",
        "today",
        "tonight",
        "tomorrow",
    ]) && has(&["open", "closed", "operating", "passable", "stock"])
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_not_in_evidence_fail_the_check() {
        assert_eq!(
            answer_check("Boil for 10 minutes.", "Boil for 1 minute.")
                .unwrap_err()
                .code,
            Code::UnsupportedClaim
        );
        assert!(answer_check("Boil for 1 minute.", "Boil for 1 minute.").is_ok());
    }
    #[test]
    fn decimal_commas_match_decimal_points() {
        assert!(answer_check("Beba 1,5 litros.", "Drink 1.5 litres.").is_ok());
        assert!(answer_check("Beba 2,5 litros.", "Drink 1.5 litres.").is_err());
        assert!(answer_check("Beba 1,5 litros.", "Drink 1 to 5 litres.").is_err());
        assert!(answer_check("Use 1,000 ml.", "Use 1,000 ml.").is_ok());
        assert!(answer_check("Steps 1, 2 and 3", "Steps 1,2,3").is_ok());
    }
    #[test]
    fn numbers_in_other_scripts_are_checked() {
        let evidence = "Cool the burn under cool running water for 20 minutes.";
        for changed in [
            "冷水冲洗十分钟。",
            "１０分钟",
            "१० मिनट तक ठंडा पानी",
            "لمدة ١٠ دقائق",
        ] {
            assert_eq!(
                answer_check(changed, evidence).unwrap_err().code,
                Code::UnsupportedClaim,
                "{changed}"
            );
        }
        for kept in [
            "冷水冲洗二十分钟。",
            "２０分钟",
            "२० मिनट तक ठंडा पानी",
            "لمدة ٢٠ دقيقة",
        ] {
            assert!(answer_check(kept, evidence).is_ok(), "{kept}");
        }
        assert!(numbers("两小时").contains("2"));
        assert!(numbers("一百二十五毫升").contains("125"));
    }
    #[test]
    fn refuses_when_no_document_supports_the_answer() {
        let e = require_evidence(&[]).unwrap_err();
        assert_eq!(e.code, Code::NoEvidence);
        assert_eq!(e.detail, crate::agent_prompts::NO_SOURCE);
        assert!(require_evidence(&["  "]).is_err());
        assert!(require_evidence(&["Boil for 1 minute."]).is_ok());
    }
    #[test]
    fn kit_document_answers_cannot_name_the_nhs() {
        let evidence = "Cool the burn for 20 minutes.";
        assert_eq!(
            grounded_check(
                "The NHS says: cool the burn for 20 minutes.",
                evidence,
                true
            )
            .unwrap_err()
            .code,
            Code::UnsupportedClaim
        );
        assert!(
            grounded_check("See nhs.uk. Cool the burn for 20 minutes.", evidence, true).is_err()
        );
        assert!(grounded_check("Cool the burn for 20 minutes.", evidence, true).is_ok());
        assert!(grounded_check("Call NHS 111.", "Call NHS 111.", false).is_ok());
        assert!(grounded_check("Boil for 10 minutes.", "Boil for 1 minute.", false).is_err());
    }
    #[test]
    fn plain_answers_drop_an_empty_think_block_and_reject_channel_tokens() {
        assert_eq!(plain_answer("  Boil water.\n").unwrap(), "Boil water.");
        assert_eq!(
            plain_answer("<think>\n\n</think>\n\nBoil water.").unwrap(),
            "Boil water."
        );
        for bad in [
            "",
            "  ",
            "<think>reasoning</think>Boil",
            "<|channel>thought\nx<channel|>y",
        ] {
            assert_eq!(plain_answer(bad).unwrap_err().code, Code::Protocol, "{bad}");
        }
    }
    #[test]
    fn stop_reasons_and_truncation() {
        for reason in ["none", "word", "unknown", ""] {
            assert_eq!(
                completion(&json!({"stop_type":reason,"content":"{}"}))
                    .unwrap_err()
                    .code,
                Code::Protocol
            );
        }
        assert!(!completion(&json!({"stop_type":"limit"})).unwrap());
        assert_eq!(
            completion(&json!({"stop_type":"eos","content":"{}","truncated":true}))
                .unwrap_err()
                .code,
            Code::Context
        );
        assert!(completion(&json!({"stop_type":"eos","content":"{}"})).unwrap());
    }
    #[test]
    fn strict_schema_checks() {
        let s = json!({"type":"object","required":["ids"],"additionalProperties":false,"properties":{"ids":{"type":"array","minItems":1,"maxItems":2,"items":{"type":"string","enum":["a","b"]}}}});
        for v in [
            json!({}),
            json!({"ids":["x"]}),
            json!({"ids":[1]}),
            json!({"ids":["a","a"]}),
            json!({"ids":["a"],"evil":1}),
            json!({"ids":[]}),
        ] {
            assert!(validate(&v, &s).is_err());
        }
        assert!(validate(&json!({"ids":["a","b"]}), &s).is_ok());
    }
    #[test]
    fn bounded_budget_and_deadline() {
        let mut b = Budget::new();
        for _ in 0..6 {
            b.reserve(100).unwrap();
        }
        assert_eq!(b.reserve(1).unwrap_err().code, Code::Budget);
        let mut b = Budget::new();
        assert_eq!(b.reserve(4001).unwrap_err().code, Code::Budget);
        b.start = Instant::now() - Duration::from_secs(241);
        assert_eq!(b.remaining().unwrap_err().code, Code::Deadline);
    }
    #[test]
    fn repetition_and_normal_lists() {
        assert!(repetitive(&"The same sentence again. ".repeat(8)));
        assert!(!repetitive(
            "Store water\nStore medicines\nWrite down phone numbers"
        ));
        assert!(answer_check("- Water\n- Your medicines\n- Paper contact list", "").is_ok());
        assert!(answer_check(
            "A checked list of supplies\nA note with several conditions",
            ""
        )
        .is_ok());
    }
    #[test]
    fn numeric_tripwire_is_not_semantic_verification() {
        assert!(answer_check("3 days", "at least 3 days").is_ok());
        assert!(answer_check("1. Store water\n2) Store medicines", "").is_ok());
        assert!(answer_check("**1. Check**\n## 2. What to do\n**3.** Warnings", "").is_ok());
        assert_eq!(
            numbers("**20 mg**\n## 3.5 mg\n**2.** water"),
            ["20".to_owned(), "3.5".to_owned()].into_iter().collect()
        );
        assert_eq!(
            answer_check("30 days", "3 days").unwrap_err().code,
            Code::UnsupportedClaim
        );
        assert!(
            answer_check("Do not do it.", "Do it.").is_ok(),
            "semantic negation is deliberately not claimed to be checked"
        );
    }
    #[test]
    fn invented_exclusivity_is_not_accepted_as_a_condition() {
        assert_eq!(
            answer_check(
                "Use the radio only if all networks are down.",
                "If all networks are down, use the radio."
            )
            .unwrap_err()
            .code,
            Code::UnsupportedClaim
        );
        assert!(answer_check(
            "If all networks are down, use the radio.",
            "If all networks are down, use the radio."
        )
        .is_ok());
        assert!(answer_check(
            "Only if the conditions are met, use it.",
            "Use it only if the conditions are met."
        )
        .is_ok());
    }
    #[test]
    fn near_copied_prohibition_cannot_drop_negation() {
        let source =
            "Do not wait until the medical device battery is completely empty before you start to move.";
        for answer in [
            "Wait until the medical device battery is completely empty before you start to move.",
            "* **When to move:** wait until the medical device battery is completely empty before you start to move.",
        ] {
            assert_eq!(
                answer_check(answer, source).unwrap_err().code,
                Code::UnsupportedClaim,
                "{answer}"
            );
        }
        assert!(answer_check(source, source).is_ok());
        assert!(answer_check(
            "Never wait until the medical device battery is completely empty before you start to move.",
            source
        )
        .is_ok());
        assert!(answer_check(
            "You shouldn't wait until the medical device battery is completely empty before you start to move.",
            source
        )
        .is_ok());
        assert!(answer_check(
            "Write down how you will move and check it with your helpers.",
            source
        )
        .is_ok());
    }
    #[test]
    fn energy_value_cannot_be_labelled_as_duration() {
        let evidence = "82 Wh a day; about 1.46 days on paper.";
        for answer in [
            "The daily energy is about 1.46 days.",
            "The daily load is 1.46days.",
        ] {
            assert_eq!(
                answer_check(answer, evidence).unwrap_err().code,
                Code::UnsupportedClaim,
                "{answer}"
            );
        }
        assert!(answer_check(
            "The daily energy is 82 Wh. The run time is about 1.46 days.",
            evidence
        )
        .is_ok());
        assert!(answer_check("The energy is 82 Wh for 1 day.", "1 day 82 Wh").is_ok());
    }
    #[test]
    fn cap_and_role_tokens() {
        assert_eq!(
            answer_check("\u{1b}[2J", "").unwrap_err().code,
            Code::Protocol
        );
        assert_eq!(
            answer_check(&"a".repeat(ANSWER_CHARS), "")
                .unwrap_err()
                .code,
            Code::Length
        );
        assert_eq!(
            answer_check("<|assistant|>", "").unwrap_err().code,
            Code::Protocol
        );
        assert!(answer_check(
            &(0..1400)
                .map(|i| char::from_u32(0x4e00 + i).unwrap())
                .collect::<String>(),
            ""
        )
        .is_ok());
    }
    #[test]
    fn offline_status_boundary() {
        for q in [
            "Is the water station open tomorrow?",
            "Is the road passable today?",
            "Is the hospital open right now?",
        ] {
            assert!(needs_live_status(q), "{q}");
        }
        for q in [
            "What should I do with the fridge door now?",
            "Where can I check if a shelter is open?",
            "Do you know if the shop is open?",
        ] {
            assert!(!needs_live_status(q), "{q}");
        }
    }
    #[test]
    fn fallback_queries_drop_common_words() {
        assert_eq!(
            fallback_queries("What do I do if the water is unsafe?"),
            json!({"queries":["water","unsafe"]})
        );
    }
}
#[test]
fn thought_is_never_displayed_or_accepted_without_final_channel() {
    assert_eq!(
        thinking_answer("<|channel>thought\ninternal\n<channel|>\nanswer").unwrap(),
        "answer"
    );
    for s in [
        "internal only",
        "<|channel>thought\ninternal",
        "<|channel>thought\n<channel|>",
        "<|channel>thought\n<channel|>answer<channel|>late",
    ] {
        assert!(thinking_answer(s).is_err());
    }
}
