#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_omits_cleartext_from_new_and_legacy_assignments() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let state = dir.path().join("state.json");
        let legacy = Note {
            path: "legacy.md".into(),
            title: String::new(),
            body: "private legacy excerpt".into(),
        };
        let new = Note {
            path: "new.md".into(),
            body: "private new excerpt".into(),
            ..legacy.clone()
        };
        fs::write(
            &state,
            r#"{"legacy.md":["private legacy excerpt",["old"]]}"#,
        )?;
        save_themes(&state, &new, &["new".into()])?;
        let json = fs::read_to_string(&state)?;
        assert!(!json.contains("private new excerpt"));
        assert!(!json.contains("private legacy excerpt"));
        assert_eq!(themes(&state, &legacy)?, ["old"]);
        assert_eq!(themes(&state, &new)?, ["new"]);
        Ok(())
    }

    #[test]
    fn searches_nested_notes_without_modifying_sources() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let sub = dir.path().join("notes");
        fs::create_dir(&sub)?;
        let source = "# Jardin\n\nUne idée de saison.\n";
        let path = sub.join("undated.md");
        fs::write(&path, source)?;
        fs::write(sub.join("broken.md"), [255])?;
        fs::write(sub.join("ignored.txt"), source)?;
        let (notes, warnings) = load(dir.path())?;
        assert_eq!((notes.len(), warnings.len()), (1, 1));
        assert_eq!(notes[0].title, "Jardin");
        assert_eq!(
            matching_passage(&notes[0], "IDÉE").as_deref(),
            Some("Une idée de saison.")
        );
        assert!(matching_passage(&notes[0], "absent").is_none());
        assert_eq!(fs::read(path)?, source.as_bytes());
        Ok(())
    }

    #[test]
    fn merges_assignments_and_invalidates_changed_content() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let state = dir.path().join("state.json");
        let mut a = Note {
            path: "a.md".into(),
            title: "A".into(),
            body: "first".into(),
        };
        let b = Note {
            path: "b.md".into(),
            ..a.clone()
        };
        let tags = vec!["jardin".to_owned()];
        save_themes(&state, &a, &tags)?;
        save_themes(&state, &b, &tags)?;
        assert_eq!(themes(&state, &a)?, tags);
        a.body.push('!');
        assert!(themes(&state, &a)?.is_empty());
        save_themes(&state, &a, &[])?;
        assert_eq!(themes(&state, &b)?, tags);
        fs::write(&state, b"invalid")?;
        assert!(save_themes(&state, &b, &[]).is_err());
        assert_eq!(fs::read(state)?, b"invalid");
        Ok(())
    }
}

use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

/// A UTF-8 Markdown source and its display title.
#[derive(Clone, Debug)]
pub struct Note {
    pub path: PathBuf,
    pub title: String,
    pub body: String,
}

/// Recursively read Markdown files, skipping symlinks and Git metadata.
/// Errors below the selected directory are returned as warnings.
pub fn load(root: &Path) -> io::Result<(Vec<Note>, Vec<String>)> {
    let mut dirs = vec![fs::read_dir(root.canonicalize()?)?];
    let mut notes = Vec::new();
    let mut warnings = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in dir {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    warnings.push(e.to_string());
                    continue;
                }
            };
            let path = entry.path();
            let result = (|| -> io::Result<()> {
                let kind = entry.file_type()?;
                if kind.is_dir() && entry.file_name() != ".git" {
                    dirs.push(fs::read_dir(&path)?);
                } else if kind.is_file()
                    && path
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|s| s.eq_ignore_ascii_case("md"))
                {
                    let body = fs::read_to_string(&path)?;
                    let title = body
                        .lines()
                        .find_map(|s| {
                            s.trim()
                                .strip_prefix("# ")
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                        })
                        .map(str::to_owned)
                        .unwrap_or_else(|| {
                            path.file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        });
                    notes.push(Note {
                        path: path.clone(),
                        title,
                        body,
                    });
                }
                Ok(())
            })();
            if let Err(e) = result {
                warnings.push(format!("{}: {e}", path.display()));
            }
        }
    }
    notes.sort_by(|a, b| a.path.cmp(&b.path));
    warnings.sort();
    Ok((notes, warnings))
}

/// Return the first matching source line, preserving case and accents.
pub fn matching_passage(note: &Note, query: &str) -> Option<String> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    note.body
        .lines()
        .find(|line| line.to_lowercase().contains(&query))
        .map(str::to_owned)
}

type Assignments = BTreeMap<PathBuf, ([u8; 32], Vec<String>)>;

fn fingerprint(body: &str) -> [u8; 32] {
    Sha256::digest(body.as_bytes()).into()
}

fn read_state(path: &Path) -> io::Result<Assignments> {
    match fs::File::open(path) {
        Ok(file) => {
            let json: serde_json::Value = serde_json::from_reader(io::BufReader::new(file))?;
            // Legacy files are bare maps. Convert in memory; reads never rewrite state.
            if json.is_object() {
                let legacy: BTreeMap<PathBuf, (String, Vec<String>)> =
                    serde_json::from_value(json)?;
                return Ok(legacy
                    .into_iter()
                    .map(|(path, (body, tags))| (path, (fingerprint(&body), tags)))
                    .collect());
            }
            let (version, assignments): (u32, Assignments) = serde_json::from_value(json)?;
            if version != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unknown annotation format",
                ));
            }
            Ok(assignments)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e),
    }
}

/// Return approved themes for this exact path and body snapshot.
pub fn themes(state: &Path, note: &Note) -> io::Result<Vec<String>> {
    Ok(themes_for_notes(state, std::slice::from_ref(note))?
        .pop()
        .unwrap_or_default())
}

/// Load annotations once and return the approved themes in note order.
pub fn themes_for_notes(state: &Path, notes: &[Note]) -> io::Result<Vec<Vec<String>>> {
    let assignments = read_state(state)?;
    Ok(notes
        .iter()
        .map(|note| {
            assignments
                .get(&note.path)
                .filter(|(digest, _)| *digest == fingerprint(&note.body))
                .map(|(_, tags)| tags.clone())
                .unwrap_or_default()
        })
        .collect())
}

/// Merge this assignment and atomically replace the state file on Linux.
pub fn save_themes(state: &Path, note: &Note, tags: &[String]) -> io::Result<()> {
    let parent = state
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    // Lock the stable directory inode: replacement changes the state file inode.
    let dir = fs::File::open(parent)?;
    dir.lock()?;
    let mut assignments = read_state(state)?;
    if tags.is_empty() {
        assignments.remove(&note.path);
    } else {
        assignments.insert(note.path.clone(), (fingerprint(&note.body), tags.to_vec()));
    }
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(tmp.as_file_mut(), &(1, assignments))?;
    tmp.as_file().sync_all()?;
    tmp.persist(state)?;
    dir.sync_all()
}
