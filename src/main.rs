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
    note: Note,
    tags: Vec<String>,
}
struct Ui {
    win: gtk::ApplicationWindow,
    list: gtk::ListBox,
    query: gtk::SearchEntry,
    source: gtk::TextView,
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
            let state = glib::user_data_dir().join("carnet-echo");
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
            std::fs::create_dir_all(&state)?;
            let state = state.join("themes.json");
            let (notes, warnings) = library::load(&root)?;
            let mut entries = Vec::new();
            for note in notes {
                entries.push(Entry {
                    tags: library::themes(&state, &note)?,
                    note,
                });
            }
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
        for (i, e) in self.entries.borrow().iter().enumerate() {
            if e.note.title.to_lowercase().contains(&q)
                || e.note.body.to_lowercase().contains(&q)
                || e.tags.iter().any(|t| t.to_lowercase().contains(&q))
            {
                self.visible.borrow_mut().push(i);
                self.list.append(&gtk::Label::new(Some(&e.note.title)));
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
    fn preview(self: &Rc<Self>, i: usize) {
        let d = dialog(&self.win, "Vérifier le texte à envoyer à Codex");
        d.content_area().append(&gtk::Label::new(Some(
            "Seul cet extrait de vos notes sera fourni à Codex via Internet. Vérifiez-le avant de confirmer.",
        )));
        let b = self.source.buffer();
        let excerpt = b
            .selection_bounds()
            .map(|(a, z)| b.text(&a, &z, false).to_string())
            .unwrap_or_default();
        let v = editor(&excerpt, true);
        d.content_area().append(&scroll(&v));
        d.add_button("Annuler", gtk::ResponseType::Cancel);
        d.add_button("Confirmer l’envoi", gtk::ResponseType::Accept);
        let ui = self.clone();
        d.connect_response(move |d, r| {
            let input = text(&v);
            d.close();
            if r == gtk::ResponseType::Accept && !input.trim().is_empty() {
                ui.request(i, input);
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
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(codex::suggest(&input, &flag));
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

fn build(app: &gtk::Application, initial: Option<&Path>) {
    let win = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Carnet Écho")
        .default_width(720)
        .default_height(600)
        .build();
    let layout = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let open = gtk::Button::with_label("Ouvrir un dossier…");
    let ui = Rc::new(Ui {
        win,
        list: gtk::ListBox::new(),
        query: gtk::SearchEntry::new(),
        source: editor("", false),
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
        "Note source — sélectionnez un passage pour limiter l’extrait",
    )));
    layout.append(&scroll(&ui.source));
    layout.append(&ui.suggest);
    let manual = gtk::Button::with_label("Ajouter des thèmes manuellement…");
    layout.append(&manual);
    let u = ui.clone();
    manual.connect_clicked(move |_| {
        if let Some(i) = u.selected() {
            u.review(i, Vec::new());
        }
    });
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
}
fn main() -> glib::ExitCode {
    let initial = std::env::args_os().nth(1).map(PathBuf::from);
    let app = gtk::Application::builder()
        .application_id("org.carnetecho.CarnetEcho")
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| build(app, initial.as_deref()));
    app.run_with_args(&["carnet-echo"])
}
