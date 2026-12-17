// SPDX-License-Identifier: AGPL-3.0-only
//! Map files the user downloaded by hand (for a PC without a connection).
//!
//! The kit ships a list of every file of its map edition with size and
//! SHA-256 (`data/maps-catalog.tsv`). Files found in the kit folder, the
//! folders above it or the Downloads folder are checked against that list and
//! copied into the viewer's map folder. Nothing is installed unless every
//! file found is intact, and a failed install leaves the map folder as it was.
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub const CATALOG_FILE: &str = "maps-catalog.tsv";
const STAGING: &str = ".install";

pub struct Entry {
    pub size: u64,
    pub sha256: String,
}
pub struct Catalog {
    /// Map edition, e.g. 261110. Files of another edition do not work with this kit's viewer.
    pub version: u32,
    files: BTreeMap<String, Entry>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    /// The catalog's name for the file ("South Korea_South.mwm").
    pub name: String,
}

pub const NONE_FOUND: &str = "No map files found. Put .mwm files from this project's map releases in your Downloads folder or the GlobalSOSAtlasKit folder.";

impl Catalog {
    /// First line `# version <edition>`, then `file<TAB>size<TAB>sha256` lines.
    pub fn parse(text: &str) -> Result<Catalog, String> {
        let mut lines = text.lines();
        let version = lines
            .next()
            .and_then(|l| l.strip_prefix("# version "))
            .and_then(|v| v.trim().parse().ok())
            .ok_or("maps-catalog.tsv: missing \"# version\" line")?;
        let mut files = BTreeMap::new();
        for line in lines.filter(|l| !l.trim().is_empty()) {
            let f: Vec<&str> = line.split('\t').collect();
            let bad = || format!("maps-catalog.tsv: malformed line: {line}");
            if f.len() != 3 || !plain_name(f[0]) {
                return Err(bad());
            }
            let size = f[1].parse().map_err(|_| bad())?;
            if f[2].len() != 64 || !f[2].bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(bad());
            }
            files.insert(
                f[0].to_string(),
                Entry {
                    size,
                    sha256: f[2].to_ascii_lowercase(),
                },
            );
        }
        Ok(Catalog { version, files })
    }
    pub fn load(data: &Path) -> Result<Catalog, String> {
        let text = fs::read_to_string(data.join(CATALOG_FILE)).map_err(|_| {
            format!("The map file list (data/{CATALOG_FILE}) is missing or cannot be read.")
        })?;
        Catalog::parse(&text)
    }
    pub fn get(&self, name: &str) -> Option<&Entry> {
        self.files.get(name)
    }
    pub fn len(&self) -> usize {
        self.files.len()
    }
    /// Size of every file in the list together.
    pub fn total_bytes(&self) -> u64 {
        self.files.values().map(|e| e.size).sum()
    }
    /// The catalog name for a file as it may sit in a downloads folder: with
    /// GitHub's dots for spaces, and with a browser's " (1)" copy mark.
    pub fn canonical_name(&self, found: &str) -> Option<String> {
        let stem = found.strip_suffix(".mwm")?;
        let stem = match stem.rfind('(') {
            Some(at)
                if stem.ends_with(')')
                    && stem[at + 1..stem.len() - 1]
                        .bytes()
                        .all(|b| b.is_ascii_digit())
                    && at + 2 < stem.len() =>
            {
                stem[..at].trim_end()
            }
            _ => stem,
        };
        let want = stem.replace('.', " ");
        self.files
            .keys()
            .find(|k| {
                k.strip_suffix(".mwm")
                    .is_some_and(|s| s == want || s == stem)
            })
            .cloned()
    }
}

/// A bare file name: nothing that could leave the folder it is joined to.
fn plain_name(name: &str) -> bool {
    name.ends_with(".mwm")
        && !name.contains(['/', '\\', '\0'])
        && !name.starts_with('.')
        && name != ".mwm"
}

/// Map files in `dirs` (not their sub-folders), one per catalog name: the
/// first folder that has it wins, and within a folder the newest copy.
pub fn find(dirs: &[PathBuf], catalog: &Catalog) -> Vec<Found> {
    let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
    for dir in dirs {
        let mut here: BTreeMap<String, (std::time::SystemTime, PathBuf)> = BTreeMap::new();
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Some(file) = e.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Some(name) = catalog.canonical_name(&file) else {
                continue;
            };
            let Ok(meta) = e.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let time = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            if here.get(&name).is_none_or(|(t, _)| time > *t) {
                here.insert(name, (time, e.path()));
            }
        }
        for (name, (_, path)) in here {
            found.entry(name).or_insert(path);
        }
    }
    found
        .into_iter()
        .map(|(name, path)| Found { path, name })
        .collect()
}

pub fn total_size(found: &[Found], catalog: &Catalog) -> u64 {
    found
        .iter()
        .filter_map(|f| catalog.get(&f.name))
        .map(|e| e.size)
        .sum()
}

/// "3.4 MB" below a gigabyte, "14.0 GB" above; never "0.0".
pub fn size_text(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else {
        format!("{:.1} MB", (bytes as f64 / 1e6).max(0.1))
    }
}

fn sha256_of(path: &Path) -> io::Result<(u64, String)> {
    use sha2::{Digest, Sha256};
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let got = f.read(&mut buf)?;
        if got == 0 {
            break;
        }
        h.update(&buf[..got]);
        n += got as u64;
    }
    Ok((n, format!("{:x}", h.finalize())))
}

/// The viewer keeps the files of one edition in `<maps_dir>/<edition>/`.
pub fn edition_dir(maps_dir: &Path, catalog: &Catalog) -> PathBuf {
    maps_dir.join(catalog.version.to_string())
}

/// Checks every found file (size, SHA-256) and only then puts them all in
/// place. `free` is the free space of the map folder's drive, if known.
/// Returns the installed names.
pub fn install(
    found: &[Found],
    catalog: &Catalog,
    maps_dir: &Path,
    free: Option<u64>,
) -> Result<Vec<String>, String> {
    if found.is_empty() {
        return Err(NONE_FOUND.into());
    }
    let need = total_size(found, catalog);
    if let Some(free) = free {
        if free < need {
            return Err(format!(
                "Not enough free space. Installing needs {} and {} is free.",
                size_text(need),
                size_text(free)
            ));
        }
    }
    let target = edition_dir(maps_dir, catalog);
    let staging = target.join(STAGING);
    let _ = fs::remove_dir_all(&staging);
    let result = (|| -> Result<Vec<String>, String> {
        fs::create_dir_all(&staging).map_err(|e| format!("Cannot create the map folder: {e}"))?;
        for f in found {
            let entry = catalog
                .get(&f.name)
                .ok_or_else(|| not_ours(&f.name, catalog))?;
            let damaged = || format!("{} is damaged or incomplete. Download it again.", f.name);
            let (size, sum) = sha256_of(&f.path).map_err(|_| damaged())?;
            if size != entry.size || sum != entry.sha256 {
                return Err(damaged());
            }
            copy_checked(&f.path, &staging.join(&f.name), entry)
                .map_err(|e| format!("Cannot copy {}: {e}", f.name))?;
        }
        for f in found {
            fs::rename(staging.join(&f.name), target.join(&f.name))
                .map_err(|e| format!("Cannot move {} into place: {e}", f.name))?;
        }
        Ok(found.iter().map(|f| f.name.clone()).collect())
    })();
    let _ = fs::remove_dir_all(&staging);
    result
}

pub fn not_ours(name: &str, catalog: &Catalog) -> String {
    format!(
        "{name} is not a map file for this kit (edition {}).",
        catalog.version
    )
}

/// Copies and re-checks what was written, so a full disk cannot leave a short file behind.
fn copy_checked(from: &Path, to: &Path, entry: &Entry) -> io::Result<()> {
    let mut src = fs::File::open(from)?;
    let mut dst = fs::File::create(to)?;
    let written = io::copy(&mut src, &mut dst)?;
    dst.flush()?;
    dst.sync_all()?;
    if written != entry.size {
        return Err(io::Error::other("short copy"));
    }
    Ok(())
}

/// Catalog files present in the edition folder (by name and size; hashing
/// tens of gigabytes on every start would take minutes).
pub fn installed(maps_dir: &Path, catalog: &Catalog) -> Vec<String> {
    let dir = edition_dir(maps_dir, catalog);
    catalog
        .files
        .iter()
        .filter(|(name, e)| {
            fs::metadata(dir.join(name)).is_ok_and(|m| m.is_file() && m.len() == e.size)
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// `.mwm` files in the edition folder that the catalog does not know or whose
/// size is wrong. The kit refuses to open the map while any exist: the viewer
/// must only ever read files of this edition.
pub fn strangers(maps_dir: &Path, catalog: &Catalog) -> Vec<String> {
    let dir = edition_dir(maps_dir, catalog);
    let mut out = Vec::new();
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Some(name) = e.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !name.ends_with(".mwm") {
            continue;
        }
        let ok = catalog
            .get(&name)
            .is_some_and(|c| e.metadata().is_ok_and(|m| m.len() == c.size));
        if !ok {
            out.push(name);
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gsak-mapfiles-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn catalog(files: &[(&str, &[u8])]) -> Catalog {
        let mut text = String::from("# version 261110\n");
        for (name, body) in files {
            text.push_str(&format!(
                "{name}\t{}\t{:x}\n",
                body.len(),
                Sha256::digest(body)
            ));
        }
        Catalog::parse(&text).unwrap()
    }

    #[test]
    fn sizes_read_in_megabytes_or_gigabytes() {
        assert_eq!(size_text(3_423_680), "3.4 MB");
        assert_eq!(size_text(7), "0.1 MB");
        assert_eq!(size_text(999_949_999), "999.9 MB");
        assert_eq!(size_text(1_000_000_000), "1.0 GB");
        assert_eq!(size_text(13_960_000_000), "14.0 GB");
    }

    #[test]
    fn names_from_release_pages_and_browsers_map_back() {
        let c = catalog(&[("South Korea_South.mwm", b"abc"), ("Andorra.mwm", b"x")]);
        for n in [
            "South.Korea_South.mwm",
            "South Korea_South.mwm",
            "South.Korea_South (1).mwm",
            "South Korea_South(2).mwm",
        ] {
            assert_eq!(
                c.canonical_name(n).as_deref(),
                Some("South Korea_South.mwm"),
                "{n}"
            );
        }
        assert_eq!(
            c.canonical_name("Andorra (12).mwm").as_deref(),
            Some("Andorra.mwm")
        );
        for n in [
            "South Korea_South.mwm.crdownload",
            "Korea.mwm",
            "Andorra.zip",
            "../Andorra.mwm",
            "Andorra ().mwm",
            "Andorra",
        ] {
            assert_eq!(c.canonical_name(n), None, "{n}");
        }
    }

    #[test]
    fn a_catalog_with_a_path_or_a_bad_hash_is_refused() {
        for text in [
            "Andorra.mwm\t1\taa\n",
            "# version 261110\n../x.mwm\t1\t0000000000000000000000000000000000000000000000000000000000000000\n",
            "# version 261110\nAndorra.mwm\t1\tnothex\n",
            "# version 261110\nAndorra.mwm\tone\t0000000000000000000000000000000000000000000000000000000000000000\n",
        ] {
            assert!(Catalog::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn installs_verified_files_into_the_edition_folder() {
        let base = tmp("ok");
        let (down, maps) = (base.join("Downloads"), base.join("maps"));
        fs::create_dir_all(&down).unwrap();
        let c = catalog(&[
            ("Andorra.mwm", b"andorra"),
            ("South Korea_South.mwm", b"korea"),
        ]);
        fs::write(down.join("Andorra.mwm"), b"andorra").unwrap();
        fs::write(down.join("South.Korea_South (1).mwm"), b"korea").unwrap();
        fs::write(down.join("notes.txt"), b"x").unwrap();
        let found = find(&[down.clone()], &c);
        assert_eq!(found.len(), 2);
        assert_eq!(total_size(&found, &c), 12);
        let names = install(&found, &c, &maps, Some(1 << 20)).unwrap();
        assert_eq!(names, ["Andorra.mwm", "South Korea_South.mwm"]);
        assert_eq!(
            fs::read(maps.join("261110/South Korea_South.mwm")).unwrap(),
            b"korea"
        );
        assert_eq!(installed(&maps, &c), names);
        assert!(strangers(&maps, &c).is_empty());
        assert!(!maps.join("261110/.install").exists());
        // The downloads are left where they were.
        assert!(down.join("Andorra.mwm").is_file());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_damaged_file_changes_nothing() {
        let base = tmp("damaged");
        let (down, maps) = (base.join("Downloads"), base.join("maps"));
        fs::create_dir_all(&down).unwrap();
        fs::create_dir_all(maps.join("261110")).unwrap();
        let c = catalog(&[("Andorra.mwm", b"andorra"), ("Malta.mwm", b"malta")]);
        fs::write(maps.join("261110/Andorra.mwm"), b"andorra").unwrap();
        fs::write(down.join("Andorra.mwm"), b"ando").unwrap(); // cut short
        fs::write(down.join("Malta.mwm"), b"malta").unwrap();
        let err = install(&find(&[down.clone()], &c), &c, &maps, None).unwrap_err();
        assert_eq!(
            err,
            "Andorra.mwm is damaged or incomplete. Download it again."
        );
        assert_eq!(
            fs::read(maps.join("261110/Andorra.mwm")).unwrap(),
            b"andorra"
        );
        assert!(!maps.join("261110/Malta.mwm").exists());
        assert!(!maps.join("261110/.install").exists());
        // Same size, different bytes.
        fs::write(down.join("Andorra.mwm"), b"ANDORRA").unwrap();
        assert!(install(&find(&[down], &c), &c, &maps, None)
            .unwrap_err()
            .contains("damaged"));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_file_from_another_edition_is_refused() {
        let base = tmp("edition");
        let (down, maps) = (base.join("Downloads"), base.join("maps"));
        fs::create_dir_all(&down).unwrap();
        let c = catalog(&[("South Korea_North.mwm", b"edition 261110")]);
        // Same name, the Korea edition's older bytes.
        fs::write(down.join("South Korea_North.mwm"), b"edition 260527!").unwrap();
        // A name this edition does not have at all.
        fs::write(down.join("Atlantis.mwm"), b"x").unwrap();
        let found = find(&[down], &c);
        assert_eq!(found.len(), 1);
        assert!(install(&found, &c, &maps, None)
            .unwrap_err()
            .contains("damaged"));
        assert_eq!(
            not_ours("Atlantis.mwm", &c),
            "Atlantis.mwm is not a map file for this kit (edition 261110)."
        );
        assert!(installed(&maps, &c).is_empty());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn not_enough_space_is_reported_before_copying() {
        let base = tmp("space");
        let (down, maps) = (base.join("Downloads"), base.join("maps"));
        fs::create_dir_all(&down).unwrap();
        let c = catalog(&[("Andorra.mwm", b"andorra")]);
        fs::write(down.join("Andorra.mwm"), b"andorra").unwrap();
        let err = install(&find(&[down], &c), &c, &maps, Some(3)).unwrap_err();
        assert!(
            err.starts_with("Not enough free space. Installing needs "),
            "{err}"
        );
        assert!(!maps.exists());
        assert_eq!(install(&[], &c, &maps, None).unwrap_err(), NONE_FOUND);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn files_the_catalog_does_not_know_are_reported() {
        let base = tmp("strangers");
        let maps = base.join("maps");
        fs::create_dir_all(maps.join("261110")).unwrap();
        let c = catalog(&[("Andorra.mwm", b"andorra")]);
        fs::write(maps.join("261110/Andorra.mwm"), b"andorra").unwrap();
        fs::write(maps.join("261110/Atlantis.mwm"), b"x").unwrap();
        fs::write(maps.join("261110/Andorra.mwm.downloading"), b"part").unwrap();
        assert_eq!(strangers(&maps, &c), ["Atlantis.mwm"]);
        fs::write(maps.join("261110/Andorra.mwm"), b"and").unwrap();
        assert_eq!(strangers(&maps, &c), ["Andorra.mwm", "Atlantis.mwm"]);
        assert!(installed(&maps, &c).is_empty());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_first_folder_and_the_newest_copy_win() {
        let base = tmp("order");
        let (kit, down) = (base.join("kit"), base.join("Downloads"));
        fs::create_dir_all(&kit).unwrap();
        fs::create_dir_all(&down).unwrap();
        let c = catalog(&[("Andorra.mwm", b"andorra")]);
        fs::write(down.join("Andorra.mwm"), b"andorra").unwrap();
        fs::write(kit.join("Andorra (1).mwm"), b"andorra").unwrap();
        let found = find(&[kit.clone(), down], &c);
        assert_eq!(found.len(), 1);
        assert!(found[0].path.starts_with(&kit));
        fs::remove_dir_all(base).unwrap();
    }
}
