// SPDX-License-Identifier: AGPL-3.0-only
//! Single generated source for project numbers. dev/STATUS.md (development only) is produced from the
//! same loaders the app uses, and a test fails when the file drifts.
use super::*;
use serde_json::Value;
use std::collections::BTreeMap;
type Error = Box<dyn std::error::Error>;

fn license_of(record: &Value) -> String {
    record["rights"]["license"]
        .as_str()
        .or_else(|| record["license"].as_str())
        .unwrap_or("(no licence recorded)")
        .to_string()
}

/// The kit's map file list (`data/maps-catalog.tsv`), or in a checkout the
/// committed `integrations/maps/sha256-<edition>.tsv` it is made from.
fn map_catalog(root: &Path) -> Option<map_files::Catalog> {
    let data = root.parent()?;
    if let Ok(c) = map_files::Catalog::load(data) {
        return Some(c);
    }
    let dir = data.parent()?.join("integrations/maps");
    let (edition, path) = fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let v: u32 = name
                .strip_prefix("sha256-")?
                .strip_suffix(".tsv")?
                .parse()
                .ok()?;
            Some((v, e.path()))
        })
        .max()?;
    let text = fs::read_to_string(path).ok()?;
    map_files::Catalog::parse(&format!("# version {edition}\n{text}")).ok()
}

pub(super) fn report(root: &Path) -> Result<String, Error> {
    let entries: Vec<String> = serde_json::from_slice(&fs::read(root.join("approved.json"))?)?;
    let (approved, _) = library::load_approved(root)?;
    let mut licenses: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &entries {
        let r: Value = serde_json::from_slice(&fs::read(root.join(entry).join("record.json"))?)?;
        *licenses.entry(license_of(&r)).or_default() += 1;
    }

    let mut s = String::new();
    s.push_str("# Status\n\n");
    s.push_str("> Generated file. Do not edit; run `dev/status.sh`. ");
    s.push_str("The numbers come from the loaders the app uses, and `dev/check.sh` fails when this file is stale.\n\n");
    s.push_str("## Documents\n\n");
    s.push_str(&format!(
        "Approved for public release (`approved.json`): {} source(s), {} document(s). Only material whose redistribution, translation and editing rights were all confirmed is listed.\n\n",
        entries.len(),
        approved.len()
    ));
    s.push_str("## Licences of approved documents\n\n| Licence | Sources |\n|---|---:|\n");
    for (license, n) in &licenses {
        s.push_str(&format!("| {} | {n} |\n", license.replace('|', "/")));
    }
    s.push_str("\n## Requirement coverage (`coverage.tsv`)\n\n");
    // Columns: `status` and `public_evidence` (number of approved sources per requirement).
    match fs::read_to_string(root.join("coverage.tsv")) {
        Err(_) => s.push_str("No coverage.tsv yet.\n\n"),
        Ok(tsv) => {
            let mut lines = tsv.lines();
            let header: Vec<&str> = lines
                .next()
                .ok_or("Empty coverage.tsv")?
                .split('\t')
                .collect();
            let col = |name: &str| header.iter().position(|h| *h == name);
            let state_col = col("status").ok_or("coverage.tsv: missing status")?;
            let public_col =
                col("public_evidence").ok_or("coverage.tsv: missing public_evidence")?;
            let mut states: BTreeMap<String, usize> = BTreeMap::new();
            let (mut reqs, mut public_zero, mut public_one) = (0, 0, 0);
            for line in lines.filter(|l| !l.trim().is_empty()) {
                let f: Vec<&str> = line.split('\t').collect();
                reqs += 1;
                *states
                    .entry(f.get(state_col).unwrap_or(&"").to_string())
                    .or_default() += 1;
                match f.get(public_col).and_then(|v| v.trim().parse::<u32>().ok()) {
                    Some(0) => public_zero += 1,
                    Some(1) => public_one += 1,
                    _ => {}
                }
            }
            s.push_str("| Status | Requirements |\n|---|---:|\n");
            for (state, n) in &states {
                s.push_str(&format!("| {state} | {n} |\n"));
            }
            s.push_str(&format!(
                "| **Total** | **{reqs}** |\n\n{public_zero} requirement(s) have no approved source and {public_one} have only one.\n\n",
            ));
        }
    }
    s.push_str("## Maps\n\n");
    match map_catalog(root) {
        Some(c) => s.push_str(&format!(
            "- Edition {v}: {n} region files, {size}, on the releases `maps-{v}-a` and `maps-{v}-b`. Installed from the map window, or with `f` in the Maps category.\n\n",
            v = c.version,
            n = c.len(),
            size = map_files::size_text(c.total_bytes())
        )),
        None => s.push_str("- No map file list yet: only the world base map.\n\n"),
    }
    s.push_str("## AI\n\n");
    let model = root
        .parent()
        .and_then(|data| fs::read_to_string(data.join("assets.json")).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|m| m["model"]["name"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "(no assets.json)".into());
    s.push_str(&format!(
        "- Model: {model}. Experimental · sources first; turned on with `p` once the AI pack is installed.\n- Evaluated in {}.\n- Answered in English: {}.\n",
        languages::EVALUATED_LANGUAGES.join(", "),
        languages::ENGLISH_ANSWER_LANGUAGES.join(", ")
    ));
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_lists_no_facility_counts() {
        let text = report(&crate::test_support::fixture_root()).unwrap();
        assert!(text.contains("3 source(s), 3 document(s)"));
        for word in ["shelter", "Shelter", "facilit", "Facilit"] {
            assert!(!text.contains(word), "{word}");
        }
    }

    #[test]
    fn status_reports_the_ai_model_and_languages() {
        let text = report(&crate::test_support::fixture_root()).unwrap();
        let ai = text.split("## AI\n\n").nth(1).unwrap();
        assert!(!ai.contains("Off in the default build"), "{ai}");
        assert!(ai.contains("- Model: "), "{ai}");
        assert!(
            ai.contains(
                "Evaluated in English, Spanish, French, Arabic, Chinese, Hindi, Portuguese, Korean"
            ),
            "{ai}"
        );
        assert!(
            ai.contains("Answered in English: Arabic, Hindi, Portuguese"),
            "{ai}"
        );
    }

    #[test]
    fn status_file_is_current() {
        let base = crate::project_root();
        let root = base.join("dev/content-library");
        if !root.join("approved.json").exists() {
            return;
        }
        let expected = report(&root).unwrap();
        let actual = fs::read_to_string(base.join("dev/STATUS.md")).unwrap_or_default();
        assert!(
            actual == expected,
            "dev/STATUS.md is stale: run dev/status.sh"
        );
    }
}
