use carnet_echo::community_local::search_mode::{suggested_query, SearchMode};

use super::{can_send, search_settings, Pending, Picker, Route, Session, ThreadId, Widgets};
use carnet_echo::community_local::web::MAX_QUESTION_BYTES;
use gtk::{glib, prelude::*};
use std::{cell::RefCell, rc::Rc};

pub(super) struct Panel {
    pub(super) root: gtk::Box,
    prompt: gtk::Label,
    pub(super) query: gtk::TextView,
    preview: gtk::ScrolledWindow,
    ordinary: gtk::Button,
    pub(super) cancel: gtk::Button,
    context: RefCell<Option<(ThreadId, Route)>>,
}

impl Panel {
    pub(super) fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.set_visible(false);
        let prompt = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .accessible_role(gtk::AccessibleRole::Status)
            .build();
        let query = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .build();
        query.update_property(&[gtk::accessible::Property::Label(
            "Question envoyée aux moteurs externes",
        )]);
        let preview = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_height(64)
            .child(&query)
            .build();
        let ordinary = gtk::Button::with_label("Envoyer sans recherche");
        let cancel = gtk::Button::with_label("Annuler");
        root.append(&prompt);
        root.append(&preview);
        root.append(&ordinary);
        root.append(&cancel);
        Self {
            root,
            prompt,
            query,
            preview,
            ordinary,
            cancel,
            context: RefCell::new(None),
        }
    }

    fn clear(&self) {
        self.root.set_visible(false);
        self.preview.set_visible(false);
        self.query.buffer().set_text("");
    }
}

fn text(view: &gtk::TextView) -> String {
    let buffer = view.buffer();
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string()
}

fn dismiss(w: &Widgets) {
    w.search.clear();
    w.composer.grab_focus();
}

pub(super) fn connect(w: &Rc<Widgets>) {
    w.web_notice.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    let weak = Rc::downgrade(w);
    w.web_notice.connect_activate_link(move |_, _| {
        if let Some(w) = weak.upgrade() {
            search_settings::open(&w);
        }
        glib::Propagation::Stop
    });
    let weak = Rc::downgrade(w);
    w.composer.buffer().connect_changed(move |_| {
        let Some(w) = weak.upgrade() else { return };
        w.search.clear();
        if w.search_mode.get() == SearchMode::Assisted
            && w.session
                .try_borrow()
                .is_ok_and(|s| can_send(&s) && s.worker.is_none())
        {
            prepare(&w, false);
        }
    });
    let weak = Rc::downgrade(w);
    w.search.ordinary.connect_clicked(move |_| {
        if let Some(w) = weak.upgrade() {
            dismiss(&w);
            super::begin_message(&w, Pending::Send);
        }
    });
    let weak = Rc::downgrade(w);
    w.search.cancel.connect_clicked(move |_| {
        if let Some(w) = weak.upgrade() {
            dismiss(&w);
        }
    });
    let keys = gtk::EventControllerKey::new();
    let weak = Rc::downgrade(w);
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape {
            if let Some(w) = weak.upgrade().filter(|w| w.search.root.is_visible()) {
                dismiss(&w);
                return glib::Propagation::Stop;
            }
        }
        glib::Propagation::Proceed
    });
    if let Some(root) = w.composer.root().and_downcast::<gtk::Window>() {
        root.add_controller(keys);
    }
    refresh(w);
}

pub(super) fn sync(w: &Widgets, state: &Session) {
    let route = Picker::selected(w, state);
    let context = state.active_id.zip(route.clone());
    let idle = state.worker.is_none() && !state.closed;
    let writable = idle && can_send(state);
    if w.search.context.replace(context.clone()) != context || !writable {
        w.search.clear();
    }
    let visible = state.persona().is_some();
    w.web.set_visible(visible);
    w.web_notice.set_visible(visible);
    let settings = w.search_mode.get() == SearchMode::Off || w.search_invalid.get();
    w.web.set_sensitive(if settings {
        idle
    } else {
        writable && route.is_some()
    });
    w.web
        .set_label(if settings { "Réglages Web…" } else { "Web" });
    w.web.set_tooltip_text(Some(if settings {
        "Ouvrir les réglages de recherche Internet"
    } else {
        "Rechercher sur Internet sans historique (1 024 octets maximum)"
    }));
    let destination = match route {
        Some(Route::CodexLuna {}) => "Luna → OpenAI (quota ChatGPT)".to_owned(),
        Some(route) => format!("Ollama local · {}", route.model()),
        None => "modèle indisponible : choisissez un modèle".into(),
    };
    let notice = if w.search_mode.get() == SearchMode::Off {
        format!("Web désactivé. Réactivez-le dans Réglages Web. Modèle : {destination}. Un envoi ordinaire peut inclure l’historique.")
    } else if w.search_invalid.get() {
        format!("Port SearXNG incorrect : ouvrez Réglages Web. Envoi ordinaire avec historique possible : {destination}.")
    } else {
        format!("Web : question seule aux moteurs externes via SearXNG. Question et extraits → {destination}. Question et réponse conservées et réutilisables. Un envoi ordinaire peut inclure l’historique.")
    };
    w.web_notice.set_markup(&format!(
        "{} <a href=\"settings:search\">Réglages Web</a>",
        glib::markup_escape_text(&notice)
    ));
}

pub(super) fn refresh(w: &Widgets) {
    sync(w, &w.session.borrow());
}

pub(super) fn mode_changed(w: &Widgets) {
    w.search.clear();
    refresh(w);
}

fn prepare(w: &Widgets, sending: bool) -> bool {
    let mode = w.search_mode.get();
    let draft = text(&w.composer);
    let Some(topic) = suggestion(mode, &draft, sending) else {
        return false;
    };
    let panel = &w.search;
    let assisted = mode == SearchMode::Assisted;
    if !panel.root.is_visible() {
        panel.preview.set_visible(assisted);
        if assisted {
            panel.query.buffer().set_text(topic);
        }
        panel.prompt.set_text(match mode {
            SearchMode::Off => {
                "Recherche désactivée. Ouvrez Réglages Web ou envoyez sans recherche."
            }
            SearchMode::Manual => "Rechercher sur Internet ? Web enverra le brouillon tel quel.",
            SearchMode::Assisted => {
                "Question modifiable : Web enverra et conservera ce texte à la place du brouillon."
            }
        });
        panel.root.set_visible(true);
    }
    if sending {
        if assisted {
            panel.query.grab_focus();
        } else if !w.web.grab_focus() {
            panel.ordinary.grab_focus();
        }
    }
    true
}

pub(super) fn send(w: &Rc<Widgets>) {
    if !w.send.is_sensitive() {
        return;
    }
    if !prepare(w, true) {
        super::begin_message(w, Pending::Send);
    }
}

pub(super) fn web(w: &Rc<Widgets>) {
    if w.search_mode.get() == SearchMode::Off || w.search_invalid.get() {
        search_settings::open(w);
        return;
    }
    if !w.web.is_sensitive() {
        return;
    }
    if w.search_mode.get() == SearchMode::Assisted
        && !w.search.root.is_visible()
        && prepare(w, true)
    {
        return;
    }
    let query = if w.search_mode.get() == SearchMode::Assisted && w.search.root.is_visible() {
        text(&w.search.query)
    } else {
        text(&w.composer)
    };
    if query.trim().is_empty() || query.len() > MAX_QUESTION_BYTES {
        w.status.set_text(
            "Saisissez une question de 1 à 1 024 octets UTF-8. Votre brouillon est conservé.",
        );
        w.composer.grab_focus();
        return;
    }
    dismiss(w);
    super::begin_web(w, query);
}

fn suggestion(mode: SearchMode, draft: &str, sending: bool) -> Option<&str> {
    if !sending && mode != SearchMode::Assisted {
        return None;
    }
    let topic = suggested_query(draft)?;
    Some(if mode == SearchMode::Assisted {
        topic
    } else {
        draft
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_assisted_prepares_a_topic_but_all_modes_intercept() {
        let draft = "Regarde sur internet quelle est la derniere version de python";
        for mode in [SearchMode::Off, SearchMode::Manual, SearchMode::Assisted] {
            assert_eq!(suggestion(mode, "Bonjour", true), None);
            if mode == SearchMode::Assisted {
                for sending in [false, true] {
                    assert_eq!(
                        suggestion(mode, draft, sending),
                        Some("quelle est la derniere version de python")
                    );
                }
            } else {
                assert_eq!(suggestion(mode, draft, false), None);
                assert_eq!(suggestion(mode, draft, true), Some(draft));
            }
        }
    }
}
