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

pub(crate) fn build(app: &gtk::Application, directory: &Path) {
    let path = directory.join(STORE_NAME);
    let initial = match thread::open(&path) {
        Ok(thread) => thread,
        Err(error) => {
            eprintln!("{}", error_text(error));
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
        discard.connect_clicked(move |_| match thread::discard(&path) {
            Ok(()) => match thread::open(&path) {
                Ok(fresh) => {
                    *state.borrow_mut() = fresh;
                    update();
                }
                Err(error) => status.set_text(&error_text(error)),
            },
            Err(error) => status.set_text(&error_text(error)),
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
    fn supplied_reply_button_persists_and_reopening_the_screen_reads_it() {
        if gtk::init().is_err() {
            return;
        }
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
}
