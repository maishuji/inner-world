mod community_local_ui;
mod community_ui;
mod library_ui;
mod markdown;
mod theme;

use carnet_echo::codex;
use gtk::{glib, prelude::*};
use std::{ffi::OsString, path::PathBuf};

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
        Startup::CommunityLocal => community_local_ui::build(app),
    });
    app.run_with_args(&["carnet-echo"])
}

#[cfg(test)]
mod cli_tests {
    use super::*;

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
