mod community_local_ui;
mod community_ui;
mod library_ui;
mod markdown;
mod text_zoom;
mod theme;

use carnet_echo::{codex, community_memory::WorldStore};
use gtk::{glib, prelude::*};
use std::{
    ffi::OsString,
    fs::{self, DirBuilder},
    io,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
};

fn open_community(data_dir: &Path) -> io::Result<WorldStore> {
    let uid = gtk::gio::Credentials::new()
        .unix_user()
        .map_err(io::Error::other)?;
    if !data_dir.is_absolute()
        || data_dir
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid application data path",
        ));
    }
    let data_dir: PathBuf = data_dir.components().collect();
    let mut path = PathBuf::new();
    for component in data_dir.components() {
        path.push(component);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match DirBuilder::new().mode(0o700).create(&path) {
                    Ok(()) => fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?,
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                    Err(error) => return Err(error),
                }
                fs::symlink_metadata(&path)?
            }
            Err(error) => return Err(error),
        };
        let trusted_owner = metadata.uid() == uid || (path != data_dir && metadata.uid() == 0);
        // A trusted sticky ancestor (e.g. /tmp) protects the owned child we
        // check on the next iteration. The application directory itself must
        // never be writable by other users.
        let trusted_mode =
            metadata.mode() & 0o022 == 0 || (path != data_dir && metadata.mode() & 0o1000 != 0);
        if !metadata.is_dir() || !trusted_owner || !trusted_mode {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("untrusted application data path: {}", path.display()),
            ));
        }
    }
    WorldStore::open(&data_dir)
}

fn community_startup_error(app: &gtk::Application, error: &io::Error) {
    let title = if error.kind() == io::ErrorKind::WouldBlock {
        "La communauté locale est déjà ouverte"
    } else {
        "Impossible d’ouvrir les données de la communauté locale"
    };
    eprintln!("{title}: {error}");
    let detail = if error.kind() == io::ErrorKind::WouldBlock {
        "Fermez l’autre instance de Carnet Echo avant de relancer la communauté locale.".into()
    } else {
        format!("Les données n’ont pas été remplacées. Vérifiez le dossier de données et ses permissions avant de relancer.\n{error}")
    };
    let dialog = gtk::MessageDialog::builder()
        .application(app)
        .modal(true)
        .message_type(gtk::MessageType::Error)
        .text(title)
        .secondary_text(detail)
        .buttons(gtk::ButtonsType::Close)
        .build();
    dialog.connect_response(|dialog, _| dialog.destroy());
    dialog.present();
}

#[derive(Debug, PartialEq, Eq)]
enum Startup {
    Library(Option<PathBuf>),
    CommunityDemo(PathBuf),
    CommunityLocal,
}

fn parse_args(args: &[OsString]) -> Result<Startup, String> {
    if args.is_empty() {
        return Ok(Startup::Library(None));
    }
    if args[0] == "--community-local" {
        if args.len() != 1 {
            return Err("Usage: carnet-echo --community-local".into());
        }
        return Ok(Startup::CommunityLocal);
    }
    if args[0] == "--community-demo" {
        if args.len() != 2 {
            return Err(
                "Usage: carnet-echo --community-demo <existing-disposable-directory>".into(),
            );
        }
        let directory = PathBuf::from(&args[1]);
        if !directory.is_dir() {
            return Err(format!(
                "Community demo directory does not exist or is not a directory: {}",
                directory.display()
            ));
        }
        return Ok(Startup::CommunityDemo(directory));
    }
    Ok(Startup::Library(Some(PathBuf::from(&args[0]))))
}

fn main() -> glib::ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let startup = match parse_args(&args) {
        Ok(startup) => startup,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let app = gtk::Application::builder()
        .application_id("org.carnetecho.CarnetEcho")
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_startup(|_| {
        if let Some(display) = gtk::gdk::Display::default() {
            theme::install(&display);
            let css = gtk::CssProvider::new();
            css.load_from_data(".session-list row { margin: 3px 6px; border-radius: 10px; } .session-card { padding: 10px 12px; border: 1px solid alpha(currentColor, 0.20); border-radius: 10px; }");
            gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }
    });
    app.connect_activate(move |app| match &startup {
        Startup::Library(initial) => {
            library_ui::build(
                app,
                initial.as_deref(),
                glib::user_data_dir().join("carnet-echo"),
                codex::suggest,
            );
        }
        Startup::CommunityDemo(directory) => community_ui::build(app, directory),
        Startup::CommunityLocal => {
            if let Some(window) = app.active_window() {
                window.present();
            } else {
                match open_community(&glib::user_data_dir().join("carnet-echo")) {
                    Ok(store) => community_local_ui::build(app, store),
                    Err(error) => community_startup_error(app, &error),
                }
            }
        }
    });
    app.run_with_args(&["carnet-echo"])
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[test]
    fn community_startup_creates_private_data_and_preserves_a_shared_library_parent() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("carnet-echo");
        let store = open_community(&path).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o700);
        assert_eq!(
            open_community(&path).err().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(store);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let mut store = open_community(&path).unwrap();
        store.create("rook").unwrap();
        drop(store);
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o755);
        let snapshot = path.join("community/world.json");
        fs::write(&snapshot, b"unreadable snapshot").unwrap();
        assert_eq!(
            open_community(&path).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(snapshot).unwrap(), b"unreadable snapshot");
    }

    #[test]
    fn no_arguments_keep_standard_library_startup() {
        assert_eq!(
            parse_args(&[]).expect("valid arguments"),
            Startup::Library(None)
        );
    }

    #[test]
    fn one_regular_argument_keeps_standard_library_startup() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let args = [dir.path().as_os_str().to_owned()];
        assert_eq!(
            parse_args(&args).expect("valid arguments"),
            Startup::Library(Some(dir.path().to_owned()))
        );
    }

    #[test]
    fn community_local_requires_no_arguments() {
        let flag = OsString::from("--community-local");
        assert_eq!(
            parse_args(std::slice::from_ref(&flag)),
            Ok(Startup::CommunityLocal)
        );
        assert!(parse_args(&[flag.clone(), OsString::from("unexpected")])
            .expect_err("extra argument")
            .contains("Usage: carnet-echo --community-local"));
        assert!(parse_args(&[flag, OsString::from("--community-demo")])
            .expect_err("conflicting option")
            .contains("Usage:"));
    }

    #[test]
    fn community_demo_requires_exactly_one_existing_directory() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let flag = OsString::from("--community-demo");
        let path = dir.path().as_os_str().to_owned();
        assert_eq!(
            parse_args(&[flag.clone(), path.clone()]).expect("valid arguments"),
            Startup::CommunityDemo(dir.path().to_owned())
        );
        assert!(parse_args(std::slice::from_ref(&flag))
            .expect_err("missing path")
            .contains("existing-disposable-directory"));
        assert!(parse_args(&[flag.clone(), path.clone(), path])
            .expect_err("extra path")
            .contains("Usage:"));
        let missing = dir.path().join("missing");
        assert!(parse_args(&[flag, missing.as_os_str().to_owned()])
            .expect_err("missing directory")
            .contains("does not exist"));
        assert!(
            !missing.exists(),
            "CLI validation must not create directories"
        );
    }
}
