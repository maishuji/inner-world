use carnet_echo::community::thread::{self, SuppliedReply, ThreadError};
use gtk::prelude::*;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

const STORE_NAME: &str = "community-demo-thread.json";

fn error_text(error: ThreadError) -> String {
    match error {
        ThreadError::Io(error) => format!("Impossible d’accéder au fil de démonstration : {error}. Vérifiez les droits d’écriture du dossier choisi."),
        ThreadError::InvalidStore => "Le fichier du fil de démonstration est invalide. Préservez-le ou choisissez un autre dossier temporaire.".into(),
        ThreadError::ConcurrentChange => "Le fil de démonstration est modifié par un autre processus. Fermez l’autre fenêtre puis réessayez.".into(),
    }
}

fn connect_reply_button(
    button: &gtk::Button,
    selection: SuppliedReply,
    path: PathBuf,
    state: Rc<RefCell<thread::Thread>>,
    status: gtk::Label,
    update: Rc<dyn Fn()>,
) {
    button.connect_clicked(move |_| match thread::reply(&path, selection) {
        Ok(updated) => {
            *state.borrow_mut() = updated;
            update();
        }
        Err(error) => status.set_text(&error_text(error)),
    });
}

fn show_startup_error(app: &gtk::Application, message: &str) {
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Carnet Echo — erreur de démonstration")
        .default_width(520)
        .default_height(180)
        .build();
    let layout = gtk::Box::new(gtk::Orientation::Vertical, 12);
    layout.set_margin_top(20);
    layout.set_margin_bottom(20);
    layout.set_margin_start(20);
    layout.set_margin_end(20);
    let label = gtk::Label::new(Some(message));
    label.set_wrap(true);
    label.set_xalign(0.0);
    layout.append(&label);
    let close = gtk::Button::with_label("Fermer");
    layout.append(&close);
    window.set_child(Some(&layout));
    close.connect_clicked({
        let window = window.clone();
        move |_| window.close()
    });
    window.present();
}

fn open_error_text(path: &Path, error: ThreadError) -> String {
    format!(
        "Impossible d’ouvrir le fil de démonstration à l’emplacement exact {}. {}",
        path.display(),
        error_text(error)
    )
}

pub(crate) fn build(app: &gtk::Application, directory: &Path) {
    let directory = match directory.canonicalize() {
        Ok(directory) => directory,
        Err(error) => {
            show_startup_error(
                app,
                &format!(
                    "Impossible de résoudre le dossier Community choisi ({}): {error}. Vérifiez que le dossier existe et reste accessible.",
                    directory.display()
                ),
            );
            return;
        }
    };
    let path = directory.join(STORE_NAME);
    let initial = match thread::open(&path) {
        Ok(thread) => thread,
        Err(error) => {
            show_startup_error(app, &open_error_text(&path, error));
            return;
        }
    };
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Carnet Echo — démonstration Community")
        .default_width(620)
        .default_height(520)
        .build();
    let layout = gtk::Box::new(gtk::Orientation::Vertical, 12);
    layout.set_margin_top(24);
    layout.set_margin_bottom(24);
    layout.set_margin_start(24);
    layout.set_margin_end(24);
    let heading = gtk::Label::new(Some("Fil synthétique — démonstration locale"));
    heading.add_css_class("title-2");
    heading.set_xalign(0.0);
    let persona = gtk::Label::new(None);
    persona.set_xalign(0.0);
    let opening = gtk::Label::new(None);
    opening.set_wrap(true);
    opening.set_xalign(0.0);
    let reply_label = gtk::Label::new(None);
    reply_label.set_wrap(true);
    reply_label.set_xalign(0.0);
    let status = gtk::Label::new(Some("Aucune réponse choisie."));
    status.set_wrap(true);
    status.set_xalign(0.0);
    layout.append(&heading);
    let store_path = gtk::Label::new(Some(&format!("Fichier d’état exact : {}", path.display())));
    store_path.set_selectable(true);
    store_path.set_wrap(true);
    store_path.set_xalign(0.0);
    layout.append(&store_path);
    layout.append(&persona);
    layout.append(&opening);
    layout.append(&reply_label);
    layout.append(&status);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let agree = gtk::Button::with_label("Je suis d’accord");
    let disagree = gtk::Button::with_label("Je ne suis pas d’accord");
    let ask_more = gtk::Button::with_label("Peux-tu préciser ?");
    buttons.append(&agree);
    buttons.append(&disagree);
    buttons.append(&ask_more);
    layout.append(&buttons);
    let discard = gtk::Button::with_label("Supprimer le fil de démonstration et recommencer");
    layout.append(&discard);
    let stop = gtk::Button::with_label("Arrêter");
    layout.append(&stop);
    window.set_child(Some(&layout));

    let state = Rc::new(RefCell::new(initial));
    let update: Rc<dyn Fn()> = Rc::new({
        let state = Rc::clone(&state);
        let persona = persona.clone();
        let opening = opening.clone();
        let reply_label = reply_label.clone();
        let status = status.clone();
        let agree = agree.clone();
        let disagree = disagree.clone();
        let ask_more = ask_more.clone();
        move || {
            let current = state.borrow();
            persona.set_text(&format!("Persona simulée : {}", current.persona_id));
            opening.set_text(&format!("Ouverture : {}", current.opening_text()));
            if let Some(reply) = current.reply_text() {
                reply_label.set_text(&format!("Réponse choisie : {reply}"));
                status.set_text("Réponse enregistrée dans le dossier explicitement choisi.");
            } else {
                reply_label.set_text("");
                status.set_text("Aucune réponse choisie.");
            }
            let available = current.reply.is_none();
            agree.set_sensitive(available);
            disagree.set_sensitive(available);
            ask_more.set_sensitive(available);
        }
    });
    update();

    for (button, selection) in [
        (agree, SuppliedReply::Agree),
        (disagree, SuppliedReply::Disagree),
        (ask_more, SuppliedReply::AskMore),
    ] {
        connect_reply_button(
            &button,
            selection,
            path.clone(),
            Rc::clone(&state),
            status.clone(),
            Rc::clone(&update),
        );
    }

    {
        let state = Rc::clone(&state);
        let update = update.clone();
        let status = status.clone();
        let window = window.clone();
        discard.connect_clicked(move |button| {
            button.set_sensitive(false);
            let confirmation = gtk::Dialog::builder()
                .title("Confirmer la suppression")
                .transient_for(&window)
                .modal(true)
                .destroy_with_parent(true)
                .default_width(520)
                .build();
            let prompt = gtk::Label::new(Some(&format!(
                "Supprimer le fil synthétique enregistré dans ce fichier ?\n{}\nSeul ce fichier de démonstration sera supprimé.",
                path.display()
            )));
            prompt.set_wrap(true);
            prompt.set_xalign(0.0);
            confirmation.content_area().append(&prompt);
            confirmation.add_button("Annuler", gtk::ResponseType::Cancel);
            confirmation.add_button("Supprimer", gtk::ResponseType::Accept);
            confirmation.set_default_response(gtk::ResponseType::Cancel);
            let close_button = button.clone();
            confirmation.connect_close_request(move |_| {
                close_button.set_sensitive(true);
                gtk::glib::Propagation::Proceed
            });
            let response_button = button.clone();

            let state = Rc::clone(&state);
            let update = update.clone();
            let status = status.clone();
            let path = path.clone();
            confirmation.connect_response(move |dialog, response| {
                response_button.set_sensitive(true);
                if response == gtk::ResponseType::Accept {
                    match thread::discard(&path) {
                        Ok(()) => match thread::open(&path) {
                            Ok(fresh) => {
                                *state.borrow_mut() = fresh;
                                update();
                            }
                            Err(error) => status.set_text(&error_text(error)),
                        },
                        Err(error) => status.set_text(&error_text(error)),
                    }
                }
                dialog.close();
            });
            confirmation.present();
        });
    }
    {
        let window = window.clone();
        stop.connect_clicked(move |_| window.close());
    }
    window.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a desktop display"]
    fn reply_button_handler_persists_choice_for_reopening() {
        gtk::init().expect("GTK must initialize for this display-dependent test");
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join(STORE_NAME);
        let initial = thread::open(&path).expect("open fixture");
        let state = Rc::new(RefCell::new(initial));
        let button = gtk::Button::with_label("Je suis d’accord");
        let status = gtk::Label::new(None);
        connect_reply_button(
            &button,
            SuppliedReply::Agree,
            path.clone(),
            Rc::clone(&state),
            status,
            Rc::new(|| {}),
        );
        button.emit_clicked();
        assert_eq!(
            state.borrow().reply_text(),
            Some("That sounds worth paying attention to.")
        );
        let reopened = thread::open(&path).expect("reopen fixture");
        assert_eq!(reopened, *state.borrow());
    }

    #[test]
    fn store_open_error_includes_exact_path_and_recovery_guidance() {
        let path = Path::new("/tmp/community-demo-thread.json");
        let message = open_error_text(
            path,
            ThreadError::Io(std::io::Error::other("permission denied")),
        );
        assert!(message.contains("/tmp/community-demo-thread.json"));
        assert!(message.contains("Vérifiez les droits d’écriture"));
    }
}
