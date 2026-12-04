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
    preview: String,
    note: Note,
    tags: Vec<String>,
}
#[derive(Default)]
struct SearchMatch {
    title: bool,
    body: bool,
    theme: bool,
}

impl SearchMatch {
    fn for_entry(entry: &Entry, query: &str, include_themes: bool) -> Self {
        if query.is_empty() {
            return Self::default();
        }
        Self {
            title: entry.note.title.to_lowercase().contains(query),
            body: entry.note.body.to_lowercase().contains(query),
            theme: include_themes
                && entry
                    .tags
                    .iter()
                    .any(|tag| tag.to_lowercase().contains(query)),
        }
    }

    fn found(&self) -> bool {
        self.title || self.body || self.theme
    }

    fn description(&self) -> String {
        [
            (self.title, "titre"),
            (self.body, "texte"),
            (self.theme, "thème accepté"),
        ]
        .into_iter()
        .filter_map(|(matched, label)| matched.then_some(label))
        .collect::<Vec<_>>()
        .join(", ")
    }
}

type Suggest = fn(&str, &AtomicBool) -> Result<Vec<String>, String>;

struct Ui {
    suggest_themes: Suggest,
    data_dir: PathBuf,
    win: gtk::ApplicationWindow,
    list: gtk::ListBox,
    query: gtk::SearchEntry,
    include_themes: gtk::CheckButton,
    result_count: gtk::Label,
    source: gtk::TextView,
    rendered: gtk::TextView,
    reading_modes: gtk::Stack,
    accepted: gtk::Label,
    manage: gtk::Button,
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
                    preview: markdown::preview(&note.body, &note.title),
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
            let matched = SearchMatch::for_entry(e, &q, self.include_themes.is_active());
            if q.is_empty() || matched.found() {
                self.visible.borrow_mut().push(i);
                let row = gtk::ListBoxRow::new();
                row.set_child(Some(&session_card(e, &matched)));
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
        let count = self.visible.borrow().len();
        self.result_count.set_visible(!q.is_empty());
        self.result_count.set_text(&match count {
            0 => "Aucune session trouvée".into(),
            1 => "1 session trouvée".into(),
            _ => format!("{count} sessions trouvées"),
        });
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
        self.manage
            .set_sensitive(entry.is_some_and(|e| !e.tags.is_empty()));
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
    fn save_additions(&self, i: usize, additions: Vec<String>) -> std::io::Result<()> {
        let mut themes = self.entries.borrow()[i].tags.clone();
        themes.extend(additions);
        self.save_note_themes(i, themes)
    }

    fn save_note_themes(&self, i: usize, themes: Vec<String>) -> std::io::Result<()> {
        let mut entries = self.entries.borrow_mut();
        let entry = &mut entries[i];
        library::save_themes(&self.state.borrow(), &entry.note, &themes)?;
        entry.tags = themes;
        drop(entries);
        self.refresh();
        if let Some(position) = self.visible.borrow().iter().position(|&entry| entry == i) {
            self.list
                .select_row(self.list.row_at_index(position as i32).as_ref());
        }
        Ok(())
    }

    fn manage_themes(self: &Rc<Self>, i: usize) {
        let entry = self.entries.borrow();
        if entry[i].tags.is_empty() {
            return;
        }
        let themes = entry[i].tags.clone();
        drop(entry);
        let d = dialog(&self.win, "Gérer les thèmes associés");
        let area = d.content_area();
        area.set_spacing(8);
        area.set_margin_start(12);
        area.set_margin_end(12);
        let instructions = gtk::Label::new(Some("Décochez les thèmes à retirer de cette note."));
        instructions.set_wrap(true);
        area.append(&instructions);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let choices: Vec<_> = themes
            .into_iter()
            .map(|theme| {
                let check = gtk::CheckButton::with_label(&theme);
                check.set_active(true);
                list.append(&check);
                (theme, check)
            })
            .collect();
        area.append(&scroll(&list));
        d.add_button("Annuler", gtk::ResponseType::Cancel);
        d.add_button("Enregistrer", gtk::ResponseType::Accept);
        let ui = self.clone();
        d.connect_response(move |d, response| {
            if response == gtk::ResponseType::Accept {
                let remaining: Vec<_> = choices
                    .iter()
                    .filter(|(_, check)| check.is_active())
                    .map(|(theme, _)| theme.clone())
                    .collect();
                if remaining.len() != choices.len() {
                    if let Err(err) = ui.save_note_themes(i, remaining) {
                        instructions
                            .set_text(&format!("Impossible d’enregistrer les thèmes : {err}"));
                        return;
                    }
                }
            }
            d.close();
        });
        d.present();
    }

    fn review(self: &Rc<Self>, i: usize, tags: Vec<String>) {
        let d = dialog(&self.win, "Valider les suggestions");
        d.set_default_height(360);
        let area = d.content_area();
        area.set_spacing(12);
        area.set_margin_start(12);
        area.set_margin_end(12);
        area.set_margin_top(12);
        area.set_margin_bottom(12);
        let instructions = gtk::Label::new(Some("Cochez les thèmes à ajouter. Vous pouvez corriger chaque libellé sans le sélectionner. Les libellés vides, sur plusieurs lignes ou déjà associés ne sont pas ajoutés."));
        instructions.set_wrap(true);
        instructions.set_xalign(0.0);
        area.append(&instructions);
        let error = gtk::Label::new(None);
        error.set_wrap(true);
        error.set_xalign(0.0);
        error.set_visible(false);
        area.append(&error);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let rows: Vec<_> = tags
            .into_iter()
            .enumerate()
            .map(|(index, tag)| {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let check = gtk::CheckButton::with_label("Garder");
                check.set_valign(gtk::Align::Start);
                let field = editor(&tag, true);
                field.set_hexpand(true);
                field.set_accepts_tab(false);
                field.update_property(&[gtk::accessible::Property::Label(&format!(
                    "Libellé du thème {}",
                    index + 1
                ))]);
                check.update_property(&[gtk::accessible::Property::Label(&format!(
                    "Garder le thème {}",
                    index + 1
                ))]);
                row.append(&check);
                row.append(&field);
                list.append(&row);
                (check, field)
            })
            .collect();
        let existing = self.entries.borrow()[i].tags.clone();
        if !existing.is_empty() {
            let current =
                gtk::Label::new(Some(&format!("Déjà associés : {}", existing.join(", "))));
            current.set_wrap(true);
            current.set_xalign(0.0);
            area.append(&current);
        }
        let scroller = scroll(&list);
        scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        area.append(&scroller);
        let rows = Rc::new(rows);
        let existing = Rc::new(existing);
        d.add_button("Annuler", gtk::ResponseType::Cancel);
        let save = d
            .add_button("Ajouter des thèmes", gtk::ResponseType::Accept)
            .downcast::<gtk::Button>();
        let Ok(save) = save else { return };
        save.set_sensitive(false);
        let update = {
            let rows = Rc::downgrade(&rows);
            let existing = existing.clone();
            let save = save.downgrade();
            move || {
                let (Some(rows), Some(save)) = (rows.upgrade(), save.upgrade()) else {
                    return;
                };
                let count = new_themes(
                    &existing,
                    rows.iter()
                        .filter(|(check, _)| check.is_active())
                        .map(|(_, field)| text(field)),
                )
                .len();
                save.set_sensitive(count > 0);
                save.set_label(&match count {
                    0 => "Ajouter des thèmes".into(),
                    1 => "Ajouter 1 thème".into(),
                    _ => format!("Ajouter {count} thèmes"),
                });
            }
        };
        for (check, field) in rows.iter() {
            let changed = update.clone();
            check.connect_toggled(move |_| changed());
            let changed = update.clone();
            field.buffer().connect_changed(move |_| changed());
        }
        let ui = self.clone();
        d.connect_response(move |d, response| {
            if response == gtk::ResponseType::Accept {
                let additions = new_themes(
                    &existing,
                    rows.iter()
                        .filter(|(check, _)| check.is_active())
                        .map(|(_, field)| text(field)),
                );
                if additions.is_empty() {
                    return;
                }
                if let Err(err) = ui.save_additions(i, additions) {
                    d.set_title(Some("Échec de l’enregistrement"));
                    error.set_text(&format!("Impossible d’enregistrer les thèmes : {err}"));
                    error.set_visible(true);
                    return;
                }
            }
            d.close();
        });
        d.present();
    }

    fn add_manual(self: &Rc<Self>, i: usize) {
        let d = dialog(&self.win, "Ajouter des thèmes manuellement");
        let instructions = gtk::Label::new(Some("Saisissez un thème par ligne."));
        d.content_area().append(&instructions);
        let field = editor("", true);
        d.content_area().append(&scroll(&field));
        d.add_button("Annuler", gtk::ResponseType::Cancel);
        d.add_button("Ajouter", gtk::ResponseType::Accept);
        let ui = self.clone();
        d.connect_response(move |d, response| {
            if response == gtk::ResponseType::Accept {
                let additions = new_themes(
                    &ui.entries.borrow()[i].tags,
                    text(&field).lines().map(str::to_owned),
                );
                if additions.is_empty() {
                    instructions.set_text("Saisissez au moins un nouveau thème.");
                    return;
                }
                if let Err(err) = ui.save_additions(i, additions) {
                    instructions.set_text(&format!("Impossible d’enregistrer les thèmes : {err}"));
                    return;
                }
            }
            d.close();
        });
        d.present();
    }
}

fn new_themes(existing: &[String], candidates: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut keys: std::collections::HashSet<_> = existing
        .iter()
        .map(|label| label.trim().to_lowercase())
        .collect();
    candidates
        .into_iter()
        .filter_map(|label| {
            let label = label.trim();
            if label.is_empty()
                || label.chars().any(char::is_control)
                || !keys.insert(label.to_lowercase())
            {
                return None;
            }
            Some(label.to_owned())
        })
        .collect()
}

fn card_label(value: &str, lines: i32) -> gtk::Label {
    let label = gtk::Label::new(Some(value));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_lines(lines);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label
}

fn session_card(entry: &Entry, matched: &SearchMatch) -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
    card.add_css_class("session-card");
    let title = card_label(&entry.note.title, 2);
    title.add_css_class("heading");
    card.append(&title);
    if entry.date.is_some() || !entry.tags.is_empty() {
        let meta = entry
            .date
            .map(|date| date.to_string())
            .into_iter()
            .chain(entry.tags.iter().cloned())
            .collect::<Vec<_>>()
            .join(" · ");
        let meta = card_label(&meta, 2);
        meta.add_css_class("dim-label");
        card.append(&meta);
    }
    let snippet = if entry.preview.is_empty() {
        "Aucun aperçu textuel"
    } else {
        &entry.preview
    };
    card.append(&card_label(snippet, 3));
    if matched.found() {
        let reason = card_label(&format!("Trouvé dans : {}", matched.description()), 2);
        reason.add_css_class("dim-label");
        card.append(&reason);
    }
    card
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
        .default_width(1000)
        .default_height(660)
        .build();
    let layout = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let open = gtk::Button::with_label("Ouvrir un dossier…");
    let ui = Rc::new(Ui {
        suggest_themes,
        data_dir,
        win,
        list: gtk::ListBox::new(),
        query: gtk::SearchEntry::new(),
        include_themes: gtk::CheckButton::with_label("Inclure les thèmes acceptés"),
        result_count: gtk::Label::new(None),
        source: editor("", false),
        rendered: editor("", false),
        reading_modes: gtk::Stack::new(),
        accepted: gtk::Label::new(None),
        manage: gtk::Button::with_label("Gérer les thèmes associés…"),
        suggest: gtk::Button::with_label("Proposer des thèmes…"),
        entries: Default::default(),
        visible: Default::default(),
        state: Default::default(),
    });
    ui.query
        .set_property("placeholder-text", "Rechercher une session…");
    layout.append(&open);
    let search = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    ui.query.set_hexpand(true);
    ui.include_themes.set_active(true);
    search.append(&ui.query);
    search.append(&ui.include_themes);
    layout.append(&search);
    ui.result_count.set_visible(false);
    ui.result_count.set_xalign(0.0);
    layout.append(&ui.result_count);
    ui.list.add_css_class("session-list");
    let cards = scroll(&ui.list);
    cards.set_hscrollbar_policy(gtk::PolicyType::Never);
    cards.set_min_content_width(240);
    let detail = gtk::Box::new(gtk::Orientation::Vertical, 8);
    detail.append(&ui.accepted);
    ui.manage.set_halign(gtk::Align::Start);
    detail.append(&ui.manage);
    let u = ui.clone();
    ui.manage.connect_clicked(move |_| {
        if let Some(i) = u.selected() {
            u.manage_themes(i);
        }
    });
    ui.accepted.set_wrap(true);
    let selection_hint = gtk::Label::new(Some(
        "Sélectionnez un passage pour limiter l’extrait à envoyer",
    ));
    selection_hint.set_wrap(true);
    detail.append(&selection_hint);
    ui.reading_modes
        .add_titled(&scroll(&ui.rendered), Some("rendered"), "Lecture");
    ui.reading_modes
        .add_titled(&scroll(&ui.source), Some("source"), "Source Markdown");
    let modes = gtk::StackSwitcher::new();
    modes.set_stack(Some(&ui.reading_modes));
    detail.append(&modes);
    detail.append(&ui.reading_modes);
    let panes = gtk::Paned::new(gtk::Orientation::Horizontal);
    panes.set_start_child(Some(&cards));
    panes.set_end_child(Some(&detail));
    panes.set_position(330);
    panes.set_resize_start_child(false);
    panes.set_wide_handle(true);
    panes.set_vexpand(true);
    layout.append(&panes);
    layout.append(&ui.suggest);
    let manual = gtk::Button::with_label("Ajouter des thèmes manuellement…");
    layout.append(&manual);
    let u = ui.clone();
    manual.connect_clicked(move |_| {
        if let Some(i) = u.selected() {
            u.add_manual(i);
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
    ui.include_themes.connect_toggled(move |_| u.refresh());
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
    app.connect_startup(|_| {
        if let Some(display) = gtk::gdk::Display::default() {
            let css = gtk::CssProvider::new();
            css.load_from_data(".session-list row { margin: 3px 6px; border-radius: 10px; } .session-card { padding: 10px 12px; border: 1px solid alpha(currentColor, 0.20); border-radius: 10px; }");
            gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }
    });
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

    fn theme_row(dialog: &gtk::Dialog, index: usize) -> (gtk::CheckButton, gtk::TextView) {
        let scroll = dialog
            .content_area()
            .last_child()
            .unwrap()
            .downcast::<gtk::ScrolledWindow>()
            .unwrap();
        let viewport = scroll.child().unwrap().downcast::<gtk::Viewport>().unwrap();
        let list = viewport.child().unwrap().downcast::<gtk::Box>().unwrap();
        let mut row = list.first_child().unwrap();
        for _ in 0..index {
            row = row.next_sibling().unwrap();
        }
        (
            row.first_child().unwrap().downcast().unwrap(),
            row.last_child().unwrap().downcast().unwrap(),
        )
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
        let (check, field) = theme_row(&review, 0);
        let first = text(&field);
        assert!(!first.trim().is_empty());
        let accepted = format!("{first} — thème vérifié");
        assert!(!original.to_lowercase().contains(&accepted.to_lowercase()));
        field.buffer().set_text(&accepted);
        check.set_active(true);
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
        let table = "| Question | Exemple de règle |\n|---|---|\n| Qui fait quoi ? | Un agent **implémente**, un autre relit |\n| Qui tranche ? | Arbitrage humain |\n\nAprès le tableau.";
        markdown::render(&ui.rendered.buffer(), table);
        let rendered = text(&ui.rendered);
        assert!(rendered.contains("Qui fait quoi ? │ Un agent implémente, un autre relit"));
        assert!(rendered.contains("│ Arbitrage humain"));
        assert!(ui.rendered.buffer().start_iter().tags().iter().any(|tag| {
            tag.name().as_deref() == Some("md-table") && tag.wrap_mode() == gtk::WrapMode::None
        }));
        assert!(!rendered.contains("|---|---|"));
        assert!(rendered.contains("\n\nAprès le tableau."));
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
        let row = ui.list.row_at_index(2).unwrap();
        let card = row
            .child()
            .unwrap()
            .downcast::<gtk::Box>()
            .expect("session card");
        let excerpt = card.last_child().unwrap().downcast::<gtk::Label>().unwrap();
        assert_eq!(excerpt.text(), "Un mot distinctif.");
        ui.list.select_row(Some(&row));
        assert!(text(&ui.source).contains("mot distinctif"));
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

    fn check_remove_theme(app: &gtk::Application) {
        let fixture = tempfile::tempdir().unwrap();
        let notes = fixture.path().join("notes");
        std::fs::create_dir(&notes).unwrap();
        let path = notes.join("jardin.md");
        let original = "# Jardin\nUne note.";
        std::fs::write(&path, original).unwrap();
        let ui = build(
            app,
            Some(&notes),
            fixture.path().join("data"),
            synthetic_provider,
        );
        assert!(!ui.manage.is_sensitive());
        ui.save_additions(0, vec!["Potager".into(), "Saisons".into()])
            .unwrap();
        let uncheck = || {
            ui.manage.emit_clicked();
            let dialog = wait_dialog("Gérer les thèmes associés");
            let scroll = dialog
                .content_area()
                .last_child()
                .unwrap()
                .downcast::<gtk::ScrolledWindow>()
                .unwrap();
            let viewport = scroll.child().unwrap().downcast::<gtk::Viewport>().unwrap();
            let list = viewport.child().unwrap().downcast::<gtk::Box>().unwrap();
            let first = list
                .first_child()
                .unwrap()
                .downcast::<gtk::CheckButton>()
                .unwrap();
            assert!(first.is_active());
            first.set_active(false);
            dialog
        };
        uncheck().response(gtk::ResponseType::Cancel);
        assert_eq!(
            library::themes(&ui.state.borrow(), &ui.entries.borrow()[0].note).unwrap(),
            ["Potager", "Saisons"]
        );
        ui.query.set_text("Potager");
        ui.refresh();
        uncheck().response(gtk::ResponseType::Accept);
        assert!(ui.selected().is_none());
        assert_eq!(
            library::themes(&ui.state.borrow(), &ui.entries.borrow()[0].note).unwrap(),
            ["Saisons"]
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), original);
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
        let row = reopened.list.row_at_index(0).unwrap();
        let card = row.child().unwrap().downcast::<gtk::Box>().unwrap();
        let reason = card.last_child().unwrap().downcast::<gtk::Label>().unwrap();
        assert_eq!(reason.text(), "Trouvé dans : thème accepté");
        reopened.include_themes.set_active(false);
        assert!(reopened.selected().is_none());
        assert_eq!(reopened.result_count.text(), "Aucune session trouvée");
        assert_eq!(reopened.query.text(), APPROVED_THEME);
        reopened.include_themes.set_active(true);
        assert_eq!(text(&reopened.source), original);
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
    fn theme_additions_exclude_empty_multiline_and_duplicates() {
        let candidates = [" Rust ", "   ", "GTK", "gtk", "une\nligne", " Markdown "];
        assert_eq!(
            new_themes(&["rust".into()], candidates.map(str::to_owned)),
            ["GTK", "Markdown"]
        );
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
        let save = review
            .widget_for_response(gtk::ResponseType::Accept)
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap();
        let (first, field) = theme_row(&review, 0);
        let (second, _) = theme_row(&review, 1);
        assert!(!first.is_active() && !second.is_active());
        assert!(!save.is_sensitive());
        field.buffer().set_text(APPROVED_THEME);
        assert!(!first.is_active() && !save.is_sensitive());
        first.set_active(true);
        assert!(save.is_sensitive());
        assert_eq!(save.label().as_deref(), Some("Ajouter 1 thème"));
        second.set_active(true);
        assert_eq!(save.label().as_deref(), Some("Ajouter 2 thèmes"));
        second.set_active(false);
        assert_eq!(save.label().as_deref(), Some("Ajouter 1 thème"));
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
        let (check, field) = theme_row(&review, 0);
        check.set_active(true);
        review.response(gtk::ResponseType::Accept);
        assert!(review
            .title()
            .unwrap()
            .starts_with("Échec de l’enregistrement"));
        assert!(check.is_active());
        assert_eq!(text(&field), "Jardinage");
        assert_eq!(std::fs::read(state).unwrap(), b"invalid metadata");
        assert_eq!(
            std::fs::read_to_string(notes.join("potager.md")).unwrap(),
            original
        );
        review.response(gtk::ResponseType::Cancel);
        degraded.win.close();
        check_chronology(&app);
        check_markdown(&app);
        check_remove_theme(&app);

        if std::env::var("CARNET_ECHO_LIVE_GUI").as_deref() == Ok("1") {
            live_review(&app);
        }
    }
}
