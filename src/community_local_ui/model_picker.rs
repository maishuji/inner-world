use super::{can_send, model_name, Session, Widgets, MODEL};

pub(super) const LUNA: &str = "Codex · Luna · Distant";

fn row_route(row: &gtk::ListBoxRow) -> Option<Route> {
    if row.has_css_class("iw-codex-luna") {
        Some(Route::CodexLuna {})
    } else {
        Route::local(&model_name(row)?)
    }
}
use carnet_echo::community_local::routing::{Route, Scope};
use gtk::prelude::*;
use std::{cell::Cell, rc::Rc};

pub(super) struct Picker {
    menu: gtk::ToggleButton,
    title: gtk::Label,
    scope: gtk::Label,
    save: gtk::Button,
    inherit: gtk::Button,
    pub syncing: Cell<bool>,
}

impl Picker {
    pub fn new(
        panel: &gtk::Box,
        list: &gtk::ScrolledWindow,
        menu: &gtk::ToggleButton,
        title: gtk::Label,
    ) -> Self {
        let scope = gtk::Label::builder().wrap(true).xalign(0.0).build();
        scope.add_css_class("heading");
        panel.prepend(&scope);
        let save = gtk::Button::new();
        let inherit = gtk::Button::with_label("Utiliser le modèle préféré");
        let actions = gtk::Box::new(gtk::Orientation::Vertical, 4);
        actions.append(&save);
        actions.append(&inherit);
        panel.insert_child_after(&actions, Some(list));
        Self {
            menu: menu.clone(),
            title,
            scope,
            save,
            inherit,
            syncing: Cell::new(false),
        }
    }

    pub fn connect(widgets: &Rc<Widgets>) {
        let weak = Rc::downgrade(widgets);
        widgets.models.connect_row_selected(move |_, row| {
            let Some(w) = weak.upgrade() else { return };
            if w.picker.syncing.get() {
                return;
            }
            let Some(route) = row.and_then(row_route) else {
                return;
            };
            let mut state = w.session.borrow_mut();
            let Some(id) = state
                .active_id
                .filter(|_| can_send(&state) && state.worker.is_none()) else { return };
            if matches!(route, Route::CodexLuna {}) {
                let Some(parent) = w.composer.root().and_downcast::<gtk::ApplicationWindow>() else { return };
                let epoch = w.selection_epoch.get();
                drop(state);
                let dialog = gtk::Dialog::builder()
                    .application(&w.app)
                    .transient_for(&parent)
                    .destroy_with_parent(true)
                    .modal(true)
                    .title("Modèle distant : Codex · Luna")
                    .default_width(520)
                    .build();
                let notice = gtk::Label::builder()
                    .label("Luna utilise votre quota ChatGPT. À chaque envoi, OpenAI reçoit votre message et jusqu’à trois échanges récents de ce fil, même écrits hors ligne. Pour une suite, OpenAI reçoit la question et la fin de la réponse interrompue. Le choix du modèle seul ne transmet rien.")
                    .wrap(true).xalign(0.0)
                    .margin_top(16).margin_bottom(16).margin_start(16).margin_end(16).build();
                dialog.content_area().append(&notice);
                dialog.add_button("Annuler", gtk::ResponseType::Cancel);
                dialog.add_button("Choisir Luna", gtk::ResponseType::Accept);
                dialog.set_default_response(gtk::ResponseType::Cancel);
                let weak = Rc::downgrade(&w);
                let handled = Cell::new(false);
                dialog.connect_response(move |dialog, response| {
                    if handled.replace(true) { return; }
                    dialog.close();
                    let Some(w) = weak.upgrade() else { return };
                    let mut state = w.session.borrow_mut();
                    if response == gtk::ResponseType::Accept
                        && w.selection_epoch.get() == epoch
                        && state.active_id == Some(id)
                        && can_send(&state)
                        && state.worker.is_none()
                    {
                        w.selection_epoch.set(w.selection_epoch.get().wrapping_add(1));
                        state.routes.choose(id, route.clone());
                    }
                    w.picker.sync(&w, &state);
                    drop(state);
                    super::describe_thread(&w);
                });
                dialog.present();
                return;
            }
            w.selection_epoch.set(w.selection_epoch.get().wrapping_add(1));
            state.routes.choose(id, route);
            w.picker.sync(&w, &state);
            drop(state);
            super::describe_thread(&w);
        });
        for (button, save) in [
            (&widgets.picker.save, true),
            (&widgets.picker.inherit, false),
        ] {
            let weak = Rc::downgrade(widgets);
            button.connect_clicked(move |_| {
                let Some(w) = weak.upgrade() else { return };
                let mut state = w.session.borrow_mut();
                let Some(id) = state.active_id.filter(|_| can_send(&state) && state.worker.is_none()) else { return };
                if save {
                    if Self::selected(&w, &state).is_none() { return; }
                    let Session { routes, store, .. } = &mut *state;
                    if routes.save(store, id).is_err() {
                        w.model_status.set_text("Impossible d’enregistrer le modèle préféré. Le choix actuel est conservé.");
                        return;
                    }
                } else {
                    w.selection_epoch.set(w.selection_epoch.get().wrapping_add(1));
                    state.routes.inherit(id);
                }
                w.picker.sync(&w, &state);
                drop(state);
                super::describe_thread(&w);
                w.model_status.set_text(if save { "Préférence enregistrée sur cet appareil." } else { "Choix temporaire supprimé." });
            });
        }
    }

    /// Both send paths require the resolved route to still be present in the picker.
    pub fn selected(w: &Widgets, state: &Session) -> Option<Route> {
        let (route, _) = state.routes.resolve(state.active_id?, state.persona()?)?;
        (row_route(&w.models.selected_row()?)? == route).then_some(route)
    }

    pub fn sync(&self, w: &Widgets, state: &Session) {
        let persona = state.persona();
        let writable = can_send(state) && state.worker.is_none();
        let selection = state
            .active_id
            .zip(persona)
            .and_then(|(id, p)| state.routes.resolve(id, p));
        let route = selection.as_ref().map(|(r, _)| r.clone()).or_else(|| {
            if state.active_id.is_none() {
                Route::local(MODEL)
            } else {
                None
            }
        });
        let remote = matches!(route, Some(Route::CodexLuna {}));
        let name = route.as_ref().map(Route::model);
        let scope = match selection.as_ref().map(|(_, scope)| scope) {
            Some(Scope::Thread) => "Cette conversation",
            Some(Scope::Persona) => "Préféré",
            _ => "Par défaut",
        };
        self.syncing.set(true);
        let row = (0..)
            .map_while(|i| w.models.row_at_index(i))
            .find(|row| route.is_some() && row_route(row) == route);
        w.models.select_row(row.as_ref());
        self.syncing.set(false);
        let available = row.is_some();
        let title = match name {
            Some(_) if remote => LUNA.to_owned(),
            Some(model) if available => format!("Local · {model}"),
            Some(model) => format!("Indisponible : {model}"),
            None => "Choisir un modèle".into(),
        };
        self.title.set_text(&title);
        self.menu
            .update_property(&[gtk::accessible::Property::Label(&title)]);
        let detail = if persona.is_none() {
            "Ollama · Local — ouvrez une conversation pour choisir un modèle.".to_owned()
        } else if !state.routes.readable() {
            if remote {
                "Préférences illisibles. Luna temporaire · Message et contexte récent du fil transmis à OpenAI via Internet · quota ChatGPT."
                    .to_owned()
            } else {
                "Préférences illisibles. Choix temporaire uniquement.".to_owned()
            }
        } else if remote {
            format!("Codex · {scope} · Effort faible — message et contexte récent du fil transmis à OpenAI via Internet · quota ChatGPT.")
        } else if !available {
            format!("Ollama · Local · {scope} — {title}. Actualisez ou choisissez un autre modèle.")
        } else {
            format!("Ollama · {scope} — choisissez un modèle pour ce fil uniquement.")
        };
        self.scope.set_text(&detail);
        self.menu
            .set_tooltip_text(Some(&format!("{title}\n{detail}")));
        self.menu
            .update_property(&[gtk::accessible::Property::Description(&detail)]);
        w.web.set_visible(persona.is_some());
        w.web_notice.set_visible(persona.is_some());
        let configured = w.search_port.get().is_some();
        w.web.set_sensitive(configured && writable && available);
        w.web_notice.set_tooltip_text((!configured).then_some(
            "Définissez CARNET_ECHO_SEARXNG_PORT avec le port de votre instance locale SearXNG, puis relancez l’application.",
        ));
        w.web_notice.set_text(if !configured {
            "Web : question seule · SearXNG non configuré."
        } else if remote {
            "Web : question seule aux moteurs externes via SearXNG. Question et extraits à OpenAI (quota ChatGPT). Échange conservé et réutilisable ici."
        } else {
            "Web : question seule aux moteurs externes via SearXNG. Extraits traités par Ollama. Échange conservé et réutilisable ici."
        });
        w.models.set_sensitive(writable);
        w.reply_limit
            .set_sensitive(!remote && state.worker.is_none() && !state.closed);
        w.reply_limit.set_tooltip_text(Some(if remote {
            "Luna utilise une réponse courte à effort faible. Ce réglage concerne Ollama."
        } else {
            "Limite de génération par requête Ollama."
        }));
        self.save.set_visible(persona.is_some());
        self.save
            .set_sensitive(writable && available && state.routes.readable());
        if let Some(persona) = persona {
            self.save.set_label(&format!(
                "Définir comme modèle préféré de {}",
                persona.name()
            ));
        }
        self.inherit
            .set_visible(matches!(selection, Some((_, Scope::Thread))) && state.routes.readable());
        self.inherit.set_sensitive(writable);
    }
}
