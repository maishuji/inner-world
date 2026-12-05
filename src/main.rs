mod library_ui;

use carnet_echo::codex;
use gtk::{glib, prelude::*};
use std::path::PathBuf;

fn main() -> glib::ExitCode {
    let initial = std::env::args_os().nth(1).map(PathBuf::from);
    let app = gtk::Application::builder()
        .application_id("org.carnetecho.CarnetEcho")
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_startup(|_| {
        if let Some(display) = gtk::gdk::Display::default() {
            let css = gtk::CssProvider::new();
            css.load_from_data(".session-list row { margin: 3px 6px; border-radius: 10px; } .session-card { padding: 10px 12px; border: 1px solid alpha(currentColor, 0.20); border-radius: 10px; }");
            gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }
    });
    app.connect_activate(move |app| {
        library_ui::build(
            app,
            initial.as_deref(),
            glib::user_data_dir().join("carnet-echo"),
            codex::suggest,
        );
    });
    app.run_with_args(&["carnet-echo"])
}
