// SPDX-License-Identifier: AGPL-3.0-only
// Only explicitly reviewed, hash-bound text is exposed to search and the TUI.
use super::*;
use serde_json::Value;
use std::collections::HashSet;
type Error = Box<dyn std::error::Error>;
fn within(root: &Path, name: &str) -> Result<PathBuf, Error> {
    let p = root.join(name).canonicalize()?;
    if !p.starts_with(root.canonicalize()?) {
        return Err("Content path escapes library".into());
    }
    Ok(p)
}
fn checked(root: &Path, name: &str, expected: &Value) -> Result<Vec<u8>, Error> {
    let b = fs::read(within(root, name)?)?;
    if expected.as_str() != Some(&hash(&b)) {
        return Err(format!("Content hash mismatch: {name}").into());
    }
    Ok(b)
}
pub(super) fn load_approved(root: &Path) -> Result<(Vec<Doc>, PathBuf), Error> {
    let entries: Vec<String> = serde_json::from_slice(&fs::read(root.join("approved.json"))?)?;
    let mut ids = HashSet::new();
    let mut docs = Vec::new();
    for entry in entries {
        let dir = within(root, &entry)?;
        let r: Value = serde_json::from_slice(&fs::read(dir.join("record.json"))?)?;
        for flag in ["redistribute", "translate", "edit"] {
            if r["rights"][flag] != true {
                return Err(format!("Rights not approved: {entry}/{flag}").into());
            }
        }
        if r["content_fit"] != "passed"
            || r["app_approved"] != true
            || r["rights_reviewed_before_acquisition"] != true
            || r["semantic_review"] != "passed"
            || r["english_review"] != "passed"
            || r["universality_review"] != "passed"
        {
            return Err(format!("Review not approved: {entry}").into());
        }
        let id = r["id"].as_str().ok_or("Missing ID")?.to_owned();
        if !ids.insert(id.clone()) {
            return Err("Duplicate approved ID".into());
        }
        let source_name = r["source_file"].as_str().unwrap_or("original.html");
        // Raw site HTML is internal evidence, excluded from distributable text bundles.
        // When present, verify it too; approved source text and the English body are always required.
        if dir.join(source_name).exists() {
            checked(&dir, source_name, &r["source_sha256"])?;
        }
        checked(&dir, "text.txt", &r["text_sha256"])?;
        let text = String::from_utf8(checked(&dir, "en.md", &r["en_sha256"])?)?;
        let policies = r["policy_evidence"]
            .as_array()
            .ok_or("Missing rights evidence")?;
        if policies.is_empty() {
            return Err("Empty rights evidence".into());
        }
        let own_dir = format!("{entry}/");
        for p in policies {
            let file = p["file"].as_str().ok_or("Missing policy path")?;
            // A document's own source page may be its rights evidence (licence
            // footer). Like the raw page above, raw files in the document's folder
            // are left out of the public release (their hashes stay in record.json);
            // verify them when present. Shared evidence under policies/ is required.
            if file.starts_with(&own_dir) && !root.join(file).exists() {
                continue;
            }
            checked(root, file, &p["sha256"])?;
        }
        let (content, record) = text
            .split_once("\n## Sources and edits\n")
            .ok_or("Missing attribution")?;
        let body = content
            .split_once('\n')
            .ok_or("Missing title")?
            .1
            .trim()
            .to_owned();
        if body.chars().count() < 300 || body.chars().any(|c| c < ' ' && c != '\n' && c != '\t') {
            return Err("Insufficient or corrupt reviewed content".into());
        }
        // Offline source is the licensed text, never downloaded site design or remote resources.
        let original_path = dir.join("text.txt").canonicalize()?;
        docs.push(Doc {
            id,
            title: content
                .lines()
                .next()
                .unwrap()
                .trim_start_matches("# ")
                .into(),
            categories: serde_json::from_value(r["app_categories"].clone())?,
            file: format!("{entry}/en.md"),
            display_body: body
                .lines()
                .map(|l| l.trim_start_matches("## "))
                .collect::<Vec<_>>()
                .join("\n"),
            body,
            record: record.trim().into(),
            source: r["url"].as_str().unwrap_or("").into(),
            original_uri: format!(
                "file://{}",
                utf8_percent_encode(&original_path.to_string_lossy(), URI_ESC)
            ),
            original_path,
            spread: 0,
            kit_document: [&r["license"], &r["rights"]["license"]]
                .iter()
                .any(|l| l.as_str().is_some_and(|l| l.contains("NHS terms"))),
        });
    }
    Ok((docs, root.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{copy_fixture_to_temp, fixture_root};

    #[test]
    fn loads_english_bodies_from_the_approved_list() {
        let (docs, _) = load_approved(&fixture_root()).unwrap();
        assert_eq!(docs.len(), 3);
        assert!(docs.iter().all(|d| d.file.ends_with("/en.md")));
        let water = docs
            .iter()
            .find(|d| d.id == "fixture-water-boiling")
            .unwrap();
        assert_eq!(water.title, "Boiling water to make it safer");
        assert_eq!(water.categories, ["Water"]);
        assert!(water.body.contains("rolling boil"));
        assert!(!water.body.contains("Sources and edits"));
        assert!(water
            .record
            .starts_with("Source: Global SOS Atlas Kit test fixture"));
        assert!(water.original_path.is_file());
        for d in &docs {
            for cat in &d.categories {
                assert!(CATS.contains(&cat.as_str()), "{cat}");
            }
        }
    }

    #[test]
    fn an_empty_library_loads_as_zero_documents() {
        let root = crate::project_root().join("dev/fixtures/library-empty");
        let (docs, _) = crate::load(&root).unwrap();
        assert!(docs.is_empty());
    }

    #[test]
    fn a_changed_body_is_rejected() {
        let root = copy_fixture_to_temp("changed-body");
        fs::write(
            root.join("sources/Water/fixture-water-boiling/en.md"),
            "changed",
        )
        .unwrap();
        assert!(load_approved(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_unreviewed_or_unlicensed_record_is_rejected() {
        for (key, value) in [
            ("english_review", "\"pending\""),
            ("universality_review", "\"pending\""),
            ("app_approved", "false"),
        ] {
            let root = copy_fixture_to_temp(&format!("unreviewed-{key}"));
            let path = root.join("sources/Water/fixture-water-boiling/record.json");
            let mut r: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            r[key] = serde_json::from_str(value).unwrap();
            fs::write(&path, serde_json::to_vec(&r).unwrap()).unwrap();
            assert!(load_approved(&root).is_err(), "{key}");
            fs::remove_dir_all(root).unwrap();
        }
        let root = copy_fixture_to_temp("no-translate-right");
        let path = root.join("sources/Water/fixture-water-boiling/record.json");
        let mut r: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        r["rights"]["translate"] = Value::Bool(false);
        fs::write(&path, serde_json::to_vec(&r).unwrap()).unwrap();
        assert!(load_approved(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn local_manual_and_local_default_files_are_ignored() {
        let root = copy_fixture_to_temp("local-files");
        fs::write(root.join("local-manuals.json"), "not json").unwrap();
        fs::write(root.join("default-local.json"), "not json").unwrap();
        assert_eq!(crate::load(&root).unwrap().0.len(), 3);
        fs::remove_dir_all(root).unwrap();
    }
}
