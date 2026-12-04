mod markdown;

use carnet_echo::{
    codex,
    library::{self, Note},
};
use gtk::{glib, prelude::*};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};

fn text(view: &gtk::TextView) -> String {
    let b = view.buffer();
    b.text(&b.start_iter(), &b.end_iter(), false).to_string()
}

fn editor(value: &str, editable: bool) -> gtk::TextView {
    let v = gtk::TextView::new();
    v.set_editable(editable);
    v.set_wrap_mode(gtk::WrapMode::WordChar);
    v.buffer().set_text(value);
    v
}

fn scroll(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(child)
        .vexpand(true)
        .min_content_height(90)
        .build()
}

fn dialog(parent: &gtk::ApplicationWindow, title: &str) -> gtk::Dialog {
    gtk::Dialog::builder()
        .title(title)
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .default_width(540)
        .build()
}

fn message(parent: &gtk::ApplicationWindow, value: &str) {
    let d = dialog(parent, "Information");
    let label = gtk::Label::new(Some(value));
    label.set_wrap(true);
    d.content_area().append(&label);
    d.add_button("Fermer", gtk::ResponseType::Close);
    d.connect_response(|d, _| d.close());
    d.present();
}

struct Entry {
    date: Option<chrono::NaiveDate>,
    note: Note,
    tags: Vec<String>,
}
type Suggest = fn(&str, &AtomicBool) -> Result<Vec<String>, String>;

struct Ui {
    suggest_themes: Suggest,
    data_dir: PathBuf,
    win: gtk::ApplicationWindow,
    list: gtk::ListBox,
    query: gtk::SearchEntry,
    source: gtk::TextView,
    rendered: gtk::TextView,
    reading_modes: gtk::Stack,
    accepted: gtk::Label,
    suggest: gtk::Button,
    entries: RefCell<Vec<Entry>>,
    visible: RefCell<Vec<usize>>,
    state: RefCell<PathBuf>,
}

impl Ui {
    fn open(&self, root: &Path) {
        let result = (|| -> std::io::Result<_> {
            let root = root.canonicalize()?;
            let state = self.data_dir.clone();
            // Resolve existing ancestors before creating anything inside the library.
            let mut ancestor = state.as_path();
            while !ancestor.try_exists()? {
                ancestor = ancestor
                    .parent()
                    .ok_or_else(|| std::io::Error::other("Dossier d’état introuvable"))?;
            }
            if ancestor
                .canonicalize()?
                .join(state.strip_prefix(ancestor).unwrap_or(Path::new("")))
                .starts_with(&root)
            {
                return Err(std::io::Error::other(
                    "Le dossier d’état doit être hors de la bibliothèque.",
                ));
            }
            let state = state.join("themes.json");
            let (notes, mut warnings) = library::load(&root)?;
            let tags = match library::themes_for_notes(&state, &notes) {
                Ok(tags) => tags,
                Err(err) => {
                    warnings.push(format!(
                        "Thèmes indisponibles : {err}. Les notes restent consultables ; le fichier de thèmes n’a pas été modifié."
                    ));
                    vec![Vec::new(); notes.len()]
                }
            };
            let mut entries: Vec<_> = notes
                .into_iter()
                .zip(tags)
                .map(|(note, tags)| Entry {
                    date: carnet_echo::chronology::session_date(&note.body),
                    note,
                    tags,
                })
                .collect();
            // Stable ties retain the library's path order.
            entries.sort_by_key(|entry| std::cmp::Reverse(entry.date));
            Ok((state, entries, warnings))
        })();
        match result {
            Ok((state, entries, warnings)) => {
                self.state.replace(state);
                self.entries.replace(entries);
                self.refresh();
                self.win
                    .set_title(Some(&format!("Carnet Écho — {}", root.display())));
                if !warnings.is_empty() {
                    message(&self.win, &warnings.join("\n"));
                }
            }
            Err(e) => message(&self.win, &format!("Ouverture impossible : {e}")),
        }
    }
    fn selected(&self) -> Option<usize> {
        self.visible
            .borrow()
            .get(self.list.selected_row()?.index() as usize)
            .copied()
    }
    fn refresh(&self) {
        while let Some(row) = self.list.first_child() {
            self.list.remove(&row);
        }
        self.visible.borrow_mut().clear();
        let q = self.query.text().trim().to_lowercase();
        let mut previous_group = None;
        for (i, e) in self.entries.borrow().iter().enumerate() {
            if e.note.title.to_lowercase().contains(&q)
                || e.note.body.to_lowercase().contains(&q)
                || e.tags.iter().any(|t| t.to_lowercase().contains(&q))
            {
                self.visible.borrow_mut().push(i);
                let row = gtk::ListBoxRow::new();
                let title = match e.date {
                    Some(date) => format!("{date} — {}", e.note.title),
                    None => e.note.title.clone(),
                };
                row.set_child(Some(&gtk::Label::new(Some(&title))));
                self.list.append(&row);
                let dated = e.date.is_some();
                if previous_group != Some(dated) {
                    let group = if dated {
                        "Sessions datées"
                    } else {
                        "Sessions sans date"
                    };
                    row.set_header(Some(&gtk::Label::new(Some(group))));
                    previous_group = Some(dated);
                }
            }
        }
        self.list.select_row(self.list.row_at_index(0).as_ref());
        self.detail();
    }
    fn detail(&self) {
        let entries = self.entries.borrow();
        let entry = self.selected().and_then(|i| entries.get(i));
        let passage = entry.map(|e| e.note.body.clone());
        self.source
            .buffer()
            .set_text(passage.as_deref().unwrap_or(""));
        markdown::render(&self.rendered.buffer(), passage.as_deref().unwrap_or(""));
        let query = self.query.text();
        if !query.trim().is_empty() {
            let buffer = self.rendered.buffer();
            if let Some((mut start, end)) = buffer.start_iter().forward_search(
                query.trim(),
                gtk::TextSearchFlags::CASE_INSENSITIVE,
                None,
            ) {
                buffer.select_range(&start, &end);
                self.rendered.scroll_to_iter(&mut start, 0.1, false, 0., 0.);
            }
        }
        if let Some(e) = entry {
            if let Some(line) = library::matching_passage(&e.note, self.query.text().trim()) {
                if let Some((mut start, end)) = self.source.buffer().start_iter().forward_search(
                    &line,
                    gtk::TextSearchFlags::TEXT_ONLY,
                    None,
                ) {
                    self.source.buffer().select_range(&start, &end);
                    self.source.scroll_to_iter(&mut start, 0.1, false, 0., 0.);
                }
            }
        }
        self.accepted.set_text(&format!(
            "Thèmes acceptés : {}",
            entry.map(|e| e.tags.join(", ")).unwrap_or_default()
        ));
        self.suggest
            .set_sensitive(passage.is_some_and(|p| !p.trim().is_empty()));
    }
    fn show_statistics(self: &Rc<Self>) {
        let d = dialog(&self.win, "Statistiques de la bibliothèque");
        let area = d.content_area();
        let from = gtk::Entry::new();
        let to = gtk::Entry::new();
        for (entry, label) in [
            (&from, "Depuis (AAAA-MM-JJ)"),
            (&to, "Jusqu’au (AAAA-MM-JJ)"),
        ] {
            let caption = gtk::Label::new(Some(label));
            caption.set_mnemonic_widget(Some(entry));
            area.append(&caption);
            area.append(entry);
        }
        area.append(&gtk::Label::new(Some(
            "Bornes incluses. Sans période, les sessions non datées sont incluses.",
        )));
        let results = editor("", false);
        let window = scroll(&results);
        window.set_min_content_height(180);
        area.append(&window);
        let update = {
            let ui = self.clone();
            let (from, to) = (from.downgrade(), to.downgrade());
            move || {
                let (Some(from), Some(to)) = (from.upgrade(), to.upgrade()) else {
                    return;
                };
                results
                    .buffer()
                    .set_text(&ui.statistics_text(&from.text(), &to.text()));
            }
        };
        update();
        let refresh = update.clone();
        from.connect_changed(move |_| refresh());
        to.connect_changed(move |_| update());
        d.add_button("Fermer", gtk::ResponseType::Close);
        d.connect_response(|d, _| d.close());
        d.present();
    }

    fn statistics_text(&self, from: &str, to: &str) -> String {
        use std::fmt::Write;
        let parse = |s: &str| {
            if s.trim().is_empty() {
                Some(None)
            } else {
                carnet_echo::chronology::parse_date(s.trim()).map(Some)
            }
        };
        let (Some(from), Some(to)) = (parse(from), parse(to)) else {
            return "Saisissez des dates valides au format AAAA-MM-JJ.".into();
        };
        if from.zip(to).is_some_and(|(f, t)| f > t) {
            return "La date de début doit précéder ou égaler la date de fin.".into();
        }
        let entries = self.entries.borrow();
        let stats = carnet_echo::statistics::summarize(
            entries.iter().map(|e| (e.date, e.tags.as_slice())),
            from,
            to,
        );
        let mut text = format!(
            "Sessions : {} (sans date : {})\n\nChaque session compte une fois par thème accepté.\n",
            stats.sessions, stats.undated
        );
        let mut rows: Vec<_> = stats.themes.into_iter().collect();
        rows.sort_by(|(a, x), (b, y)| y.sessions.cmp(&x.sessions).then_with(|| a.cmp(b)));
        for (theme, counts) in rows {
            let latest = counts
                .latest
                .map(|d| d.to_string())
                .unwrap_or_else(|| "inconnue".into());
            let _ = writeln!(
                text,
                "{theme} — {} · dernière date : {latest}",
                counts.sessions
            );
        }
        text
    }

    fn preview(self: &Rc<Self>, i: usize) {
        let d = dialog(&self.win, "Vérifier le texte à envoyer à Codex");
        let instructions = gtk::Label::new(Some(
            "Sélectionnez un passage dans la note ou collez-le ci-dessous. Seul le texte affiché sera envoyé à Codex via Internet.",
        ));
        instructions.set_wrap(true);
        d.content_area().append(&instructions);
        let b = if self.reading_modes.visible_child_name().as_deref() == Some("source") {
            self.source.buffer()
        } else {
            self.rendered.buffer()
        };
        let excerpt = b
            .selection_bounds()
            .map(|(a, z)| b.text(&a, &z, false).to_string())
            .unwrap_or_default();
        let v = editor(&excerpt, true);
        d.content_area().append(&scroll(&v));
        d.add_button("Annuler", gtk::ResponseType::Cancel);
        let confirm = d.add_button("Confirmer l’envoi", gtk::ResponseType::Accept);
        confirm.set_sensitive(!excerpt.trim().is_empty());
        let button = confirm.downgrade();
        v.buffer().connect_changed(move |buffer| {
            if let Some(button) = button.upgrade() {
                let content = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                button.set_sensitive(!content.trim().is_empty());
            }
        });
        let ui = self.clone();
        d.connect_response(move |d, r| {
            if r == gtk::ResponseType::Accept {
                let input = text(&v);
                if input.trim().is_empty() {
                    return;
                }
                d.close();
                ui.request(i, input);
            } else {
                d.close();
            }
        });
        d.present();
    }
    fn request(self: &Rc<Self>, i: usize, input: String) {
        let d = dialog(&self.win, "Recherche de suggestions en cours…");
        d.add_button("Annuler", gtk::ResponseType::Cancel);
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        d.connect_response(move |d, _| {
            flag.store(true, Ordering::Release);
            d.close();
        });
        let flag = cancel.clone();
        d.connect_hide(move |_| flag.store(true, Ordering::Release));
        let flag = cancel.clone();
        let suggest_themes = self.suggest_themes;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(suggest_themes(&input, &flag));
        });
        d.present();
        let ui = self.clone();
        glib::timeout_add_local(Duration::from_millis(100), move || {
            if cancel.load(Ordering::Acquire) {
                return glib::ControlFlow::Break;
            }
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                Err(_) => Err("Le traitement s’est interrompu.".into()),
            };
            d.close();
            match result {
                Ok(tags) => ui.review(i, tags),
                Err(e) => message(&ui.win, &e),
            }
            glib::ControlFlow::Break
        });
    }
    fn review(self: &Rc<Self>, i: usize, tags: Vec<String>) {
        let d = dialog(&self.win, "Valider les suggestions");
        d.content_area().append(&gtk::Label::new(Some(
            "Un thème par ligne. Modifiez ou supprimez les suggestions.",
        )));
        let v = editor(&tags.join("\n"), true);
        d.content_area().append(&scroll(&v));
        d.add_button("Tout rejeter", gtk::ResponseType::Cancel);
        d.add_button("Valider et enregistrer", gtk::ResponseType::Accept);
        let ui = self.clone();
        d.connect_response(move |d, r| {
            if r == gtk::ResponseType::Accept {
                let mut entries = ui.entries.borrow_mut();
                let e = &mut entries[i];
                let mut merged = e.tags.clone();
                for t in text(&v).lines().map(str::trim).filter(|s| !s.is_empty()) {
                    if !merged.iter().any(|s| s == t) {
                        merged.push(t.into());
                    }
                }
                if merged != e.tags {
                    if let Err(err) = library::save_themes(&ui.state.borrow(), &e.note, &merged) {
                        d.set_title(Some(&format!("Échec de l’enregistrement : {err}")));
                        return;
                    }
                    e.tags = merged;
                }
                drop(entries);
                ui.refresh();
            }
            d.close();
        });
        d.present();
    }
}

fn build(
    app: &gtk::Application,
    initial: Option<&Path>,
    data_dir: PathBuf,
    suggest_themes: Suggest,
) -> Rc<Ui> {
    let win = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Carnet Écho")
        .default_width(720)
        .default_height(600)
        .build();
    let layout = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let open = gtk::Button::with_label("Ouvrir un dossier…");
    let ui = Rc::new(Ui {
        suggest_themes,
        data_dir,
        win,
        list: gtk::ListBox::new(),
        query: gtk::SearchEntry::new(),
        source: editor("", false),
        rendered: editor("", false),
        reading_modes: gtk::Stack::new(),
        accepted: gtk::Label::new(None),
        suggest: gtk::Button::with_label("Proposer des thèmes…"),
        entries: Default::default(),
        visible: Default::default(),
        state: Default::default(),
    });
    ui.query.set_property(
        "placeholder-text",
        "Rechercher dans les notes et les thèmes acceptés",
    );
    layout.append(&open);
    layout.append(&ui.query);
    layout.append(&scroll(&ui.list));
    layout.append(&ui.accepted);
    layout.append(&gtk::Label::new(Some(
        "Sélectionnez un passage pour limiter l’extrait à envoyer",
    )));
    ui.reading_modes
        .add_titled(&scroll(&ui.rendered), Some("rendered"), "Lecture");
    ui.reading_modes
        .add_titled(&scroll(&ui.source), Some("source"), "Source Markdown");
    let modes = gtk::StackSwitcher::new();
    modes.set_stack(Some(&ui.reading_modes));
    layout.append(&modes);
    layout.append(&ui.reading_modes);
    layout.append(&ui.suggest);
    let manual = gtk::Button::with_label("Ajouter des thèmes manuellement…");
    layout.append(&manual);
    let u = ui.clone();
    manual.connect_clicked(move |_| {
        if let Some(i) = u.selected() {
            u.review(i, Vec::new());
        }
    });
    let stats = gtk::Button::with_label("Statistiques…");
    layout.append(&stats);
    let u = ui.clone();
    stats.connect_clicked(move |_| u.show_statistics());
    ui.win.set_child(Some(&layout));
    ui.detail();
    let u = ui.clone();
    ui.query.connect_search_changed(move |_| u.refresh());
    let u = ui.clone();
    ui.list.connect_row_selected(move |_, _| u.detail());
    let u = ui.clone();
    ui.suggest.connect_clicked(move |_| {
        if let Some(i) = u.selected() {
            u.preview(i);
        }
    });
    let u = ui.clone();
    open.connect_clicked(move |_| {
        let chooser = gtk::FileChooserNative::new(
            Some("Choisir la bibliothèque"),
            Some(&u.win),
            gtk::FileChooserAction::SelectFolder,
            Some("Ouvrir"),
            Some("Annuler"),
        );
        let keep_alive = RefCell::new(Some(chooser.clone()));
        let u = u.clone();
        chooser.connect_response(move |c, r| {
            if r == gtk::ResponseType::Accept {
                if let Some(path) = c.file().and_then(|f| f.path()) {
                    u.open(&path);
                }
            }
            c.destroy();
            keep_alive.take();
        });
        chooser.show();
    });
    ui.win.present();
    if let Some(root) = initial {
        ui.open(root);
    }
    ui
}
fn main() -> glib::ExitCode {
    let initial = std::env::args_os().nth(1).map(PathBuf::from);
    let app = gtk::Application::builder()
        .application_id("org.carnetecho.CarnetEcho")
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        build(
            app,
            initial.as_deref(),
            glib::user_data_dir().join("carnet-echo"),
            codex::suggest,
        );
    });
    app.run_with_args(&["carnet-echo"])
}

#[cfg(test)]
mod gtk_tests {
    use super::*;

    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn synthetic_provider(input: &str, _: &AtomicBool) -> Result<Vec<String>, String> {
        CALLS.fetch_add(1, Ordering::SeqCst);
        assert_eq!(input, "Le basilic pousse.");
        Ok(vec!["Potager".into(), "À écarter".into()])
    }

    fn wait_dialog(title: &str) -> gtk::Dialog {
        wait_dialog_until(title, Duration::from_secs(3))
    }

    fn wait_dialog_until(title: &str, timeout: Duration) -> gtk::Dialog {
        let context = glib::MainContext::default();
        let deadline = std::time::Instant::now() + timeout;
        while std::time::Instant::now() < deadline {
            context.iteration(false);
            for window in gtk::Window::list_toplevels() {
                if let Ok(dialog) = window.downcast::<gtk::Dialog>() {
                    if dialog.is_visible() && dialog.title().as_deref() == Some(title) {
                        return dialog;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("dialog not shown: {title}");
    }

    fn dialog_editor(dialog: &gtk::Dialog) -> gtk::TextView {
        let area = dialog.content_area();
        let scroll = area
            .last_child()
            .unwrap()
            .downcast::<gtk::ScrolledWindow>()
            .unwrap();
        scroll.child().unwrap().downcast::<gtk::TextView>().unwrap()
    }

    fn set_dialog_text(dialog: &gtk::Dialog, value: &str) {
        dialog_editor(dialog).buffer().set_text(value);
    }

    fn live_review(app: &gtk::Application) {
        let tmp = tempfile::tempdir().unwrap();
        let notes = tmp.path().join("notes");
        let data = tmp.path().join("data");
        std::fs::create_dir(&notes).unwrap();
        let file = notes.join("potager.md");
        let excerpt = "Dans mon potager fictif, je plante du basilic et je récolte des tomates.";
        let original = format!("# Jardin\n\n{excerpt}\n");
        std::fs::write(&file, &original).unwrap();
        let ui = build(app, Some(&notes), data.clone(), codex::suggest);
        ui.suggest.emit_clicked();
        let preview = wait_dialog("Vérifier le texte à envoyer à Codex");
        set_dialog_text(&preview, excerpt);
        preview.response(gtk::ResponseType::Accept);
        let review = wait_dialog_until("Valider les suggestions", Duration::from_secs(65));
        assert!(!data.join("themes.json").exists());
        let suggestions = text(&dialog_editor(&review));
        let first = suggestions
            .lines()
            .next()
            .filter(|s| !s.is_empty())
            .unwrap();
        let accepted = format!("{first} — thème vérifié");
        assert!(!original.to_lowercase().contains(&accepted.to_lowercase()));
        set_dialog_text(&review, &accepted);
        review.response(gtk::ResponseType::Accept);
        ui.win.close();

        let reopened = build(app, Some(&notes), data, synthetic_provider);
        reopened.query.set_text(&accepted);
        reopened.refresh();
        assert_eq!(text(&reopened.source), original);
        assert_eq!(
            reopened.accepted.text(),
            format!("Thèmes acceptés : {accepted}")
        );
        assert_eq!(std::fs::read_to_string(file).unwrap(), original);
        reopened.win.close();
    }

    fn check_markdown(app: &gtk::Application) {
        let tmp = tempfile::tempdir().unwrap();
        let notes = tmp.path().join("notes");
        std::fs::create_dir(&notes).unwrap();
        let source = "# Jardin\n\nLe **basilic** pousse.\n\n- Une idée\n";
        std::fs::write(notes.join("jardin.md"), source).unwrap();
        let ui = build(
            app,
            Some(&notes),
            tmp.path().join("data"),
            synthetic_provider,
        );
        assert_eq!(
            ui.reading_modes.visible_child_name().as_deref(),
            Some("rendered")
        );
        let rendered = text(&ui.rendered);
        assert!(rendered.contains("Le basilic pousse."));
        assert!(!rendered.contains("**"));
        assert!(rendered.contains("• Une idée"));
        let rendered_buffer = ui.rendered.buffer();
        assert!(rendered_buffer
            .start_iter()
            .tags()
            .iter()
            .any(|tag| tag.name().as_deref() == Some("md-h1")));
        assert_eq!(text(&ui.source), source);
        let buffer = ui.rendered.buffer();
        let (start, end) = buffer
            .start_iter()
            .forward_search("Le basilic pousse.", gtk::TextSearchFlags::TEXT_ONLY, None)
            .unwrap();
        buffer.select_range(&start, &end);
        ui.suggest.emit_clicked();
        let preview = wait_dialog("Vérifier le texte à envoyer à Codex");
        assert_eq!(text(&dialog_editor(&preview)), "Le basilic pousse.");
        preview.response(gtk::ResponseType::Cancel);
        ui.reading_modes.set_visible_child_name("source");
        assert_eq!(text(&ui.source), source);
        ui.win.close();
    }

    fn check_chronology(app: &gtk::Application) {
        let tmp = tempfile::tempdir().unwrap();
        let notes = tmp.path().join("notes");
        std::fs::create_dir(&notes).unwrap();
        for (file, body) in [
            ("a.md", "---\ndate: 2020-01-02\n---\n# Ancienne"),
            ("b.md", "# Inconnue\nUn mot distinctif."),
            ("c.md", "---\ndate: 2024-01-02\n---\n# Récente"),
        ] {
            std::fs::write(notes.join(file), body).unwrap();
        }
        let ui = build(
            app,
            Some(&notes),
            tmp.path().join("state"),
            synthetic_provider,
        );
        let titles: Vec<_> = ui
            .entries
            .borrow()
            .iter()
            .map(|e| e.note.title.clone())
            .collect();
        assert_eq!(titles, ["Récente", "Ancienne", "Inconnue"]);
        assert!(ui.list.row_at_index(2).unwrap().header().is_some());
        ui.query.set_text("distinctif");
        ui.refresh();
        assert_eq!(ui.list.row_at_index(1), None);
        assert!(text(&ui.source).contains("mot distinctif"));
        assert!(ui
            .statistics_text("", "")
            .contains("Sessions : 3 (sans date : 1)"));
        assert!(ui
            .statistics_text("2021-01-01", "")
            .contains("Sessions : 1 (sans date : 0)"));
        assert!(ui
            .statistics_text("2024-01-02", "2020-01-02")
            .contains("date de début"));
        ui.win.close();
    }

    const RESTART_TEST_ROOT: &str = "CARNET_ECHO_GTK_RESTART_FIXTURE";
    const APPROVED_THEME: &str = "Plantes aromatiques";

    fn assert_reopened_library(app: &gtk::Application, fixture: &Path) {
        let notes = fixture.join("notes");
        let original = std::fs::read_to_string(notes.join("potager.md")).unwrap();
        let reopened = build(app, Some(&notes), fixture.join("data"), synthetic_provider);
        reopened.query.set_text(APPROVED_THEME);
        reopened.refresh();
        assert_eq!(text(&reopened.source), original);
        assert_eq!(
            reopened.accepted.text(),
            format!("Thèmes acceptés : {APPROVED_THEME}")
        );
        for rejected in ["À écarter", "Potager"] {
            reopened.query.set_text(rejected);
            reopened.refresh();
            assert!(reopened.selected().is_none());
        }
        reopened.win.close();
    }

    fn verify_in_fresh_process(fixture: &Path) {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "gtk_tests::confirmed_excerpt_and_review_survive_restart",
            ])
            .env(RESTART_TEST_ROOT, fixture)
            .env_remove("CARNET_ECHO_LIVE_GUI")
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(
                    status.success(),
                    "fresh process did not recover the approved theme"
                );
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("fresh-process GTK verification timed out");
    }

    #[test]
    #[ignore = "requires a desktop display"]
    fn confirmed_excerpt_and_review_survive_restart() {
        gtk::init().unwrap();
        let app = gtk::Application::builder()
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gtk::gio::Cancellable>).unwrap();
        if let Some(fixture) = std::env::var_os(RESTART_TEST_ROOT) {
            assert_reopened_library(&app, Path::new(&fixture));
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let notes = tmp.path().join("notes");
        let data = tmp.path().join("data");
        std::fs::create_dir(&notes).unwrap();
        let file = notes.join("potager.md");
        let original = "# Jardin\n\nLe basilic pousse.\nUne autre phrase.\n";
        std::fs::write(&file, original).unwrap();
        let ui = build(&app, Some(&notes), data.clone(), synthetic_provider);
        ui.suggest.emit_clicked();
        let preview = wait_dialog("Vérifier le texte à envoyer à Codex");
        let confirm = preview
            .widget_for_response(gtk::ResponseType::Accept)
            .unwrap();
        assert!(
            !confirm.is_sensitive(),
            "an empty preview must disable sending"
        );
        set_dialog_text(&preview, "  ");
        assert!(!confirm.is_sensitive(), "whitespace is not an excerpt");
        preview.response(gtk::ResponseType::Accept);
        assert!(
            preview.is_visible(),
            "invalid confirmation must keep the preview open"
        );
        assert_eq!(CALLS.load(Ordering::SeqCst), 0);
        set_dialog_text(&preview, "Annulé");
        assert!(confirm.is_sensitive());
        preview.response(gtk::ResponseType::Cancel);
        assert_eq!(CALLS.load(Ordering::SeqCst), 0);
        assert!(!data.join("themes.json").exists());

        ui.suggest.emit_clicked();
        let preview = wait_dialog("Vérifier le texte à envoyer à Codex");
        set_dialog_text(&preview, "Le basilic pousse.");
        preview.response(gtk::ResponseType::Accept);
        let review = wait_dialog("Valider les suggestions");
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
        assert!(!data.join("themes.json").exists());
        set_dialog_text(&review, APPROVED_THEME);
        review.response(gtk::ResponseType::Accept);
        ui.win.close();

        verify_in_fresh_process(tmp.path());
        assert_eq!(std::fs::read_to_string(file).unwrap(), original);

        let state = data.join("themes.json");
        std::fs::write(&state, b"invalid metadata").unwrap();
        let degraded = build(&app, Some(&notes), data, synthetic_provider);
        let warning = wait_dialog("Information");
        warning.response(gtk::ResponseType::Close);
        degraded.query.set_text("basilic");
        degraded.refresh();
        assert_eq!(
            text(&degraded.source),
            original,
            "metadata must not block reading"
        );
        assert_eq!(degraded.accepted.text(), "Thèmes acceptés : ");

        degraded.review(degraded.selected().unwrap(), vec!["Jardinage".into()]);
        let review = wait_dialog("Valider les suggestions");
        review.response(gtk::ResponseType::Accept);
        assert!(review
            .title()
            .unwrap()
            .starts_with("Échec de l’enregistrement"));
        assert_eq!(std::fs::read(state).unwrap(), b"invalid metadata");
        assert_eq!(
            std::fs::read_to_string(notes.join("potager.md")).unwrap(),
            original
        );
        review.response(gtk::ResponseType::Cancel);
        degraded.win.close();
        check_chronology(&app);
        check_markdown(&app);

        if std::env::var("CARNET_ECHO_LIVE_GUI").as_deref() == Ok("1") {
            live_review(&app);
        }
    }
}
