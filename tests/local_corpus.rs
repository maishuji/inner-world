use carnet_echo::library::{load, matching_passage, save_themes, themes};
use std::{io, path::PathBuf};

/// Opt-in local rehearsal. Does not disclose text or write into the corpus.
#[test]
#[ignore = "requires an explicitly selected local Markdown note and theme"]
fn real_note_theme_retrieval_offline() -> io::Result<()> {
    let source = PathBuf::from(std::env::var_os("CARNET_ECHO_NOTE").expect("set CARNET_ECHO_NOTE"))
        .canonicalize()?;
    let label = std::env::var("CARNET_ECHO_THEME").expect("set CARNET_ECHO_THEME");
    assert!(!label.trim().is_empty());
    let tmp = tempfile::tempdir()?;
    let state = tmp.path().join("themes.json");
    let load_note = || -> io::Result<_> {
        load(source.parent().expect("note parent"))?
            .0
            .into_iter()
            .find(|note| note.path == source)
            .ok_or_else(|| io::Error::other("the selected Markdown note could not be loaded"))
    };
    let note = load_note()?;
    let bytes = std::fs::read(&source)?;
    assert!(!note
        .title
        .to_lowercase()
        .contains(&label.trim().to_lowercase()));
    assert!(matching_passage(&note, &label).is_none());
    assert!(themes(&state, &note)?.is_empty());
    save_themes(&state, &note, std::slice::from_ref(&label))?;
    assert_eq!(themes(&state, &load_note()?)?, vec![label]);
    assert_eq!(std::fs::read(source)?, bytes);
    Ok(())
}
