use carnet_echo::community_local::{
    ChatEngine, Message, Ollama, Role, MAX_EXCHANGES, MAX_USER_BYTES, MODEL,
};
use gtk::{glib, prelude::*};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Duration,
};

const POLL_INTERVAL: Duration = Duration::from_millis(40);
const MAX_CONVERSATIONS: usize = 12;

#[derive(Default)]
struct SavedConversation {
    id: u64,
    messages: Vec<Message>,
    draft: String,
}

#[derive(Default)]
struct Session {
    active_id: u64,
    last_id: u64,
    inactive: Vec<SavedConversation>,
    messages: Vec<Message>,
    pending: Option<String>,
    worker: Option<Worker>,
    generation: u64,
    closed: bool,
}

struct Worker {
    request_id: u64,
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<(u64, Result<String, String>)>,
    _application_hold: gtk::gio::ApplicationHoldGuard,
}

struct Widgets {
    app: gtk::Application,
    transcript: gtk::Box,
    transcript_scroll: gtk::ScrolledWindow,
    composer: gtk::TextView,
    send: gtk::Button,
    cancel: gtk::Button,
    new_conversation: gtk::Button,
    conversations: gtk::ComboBoxText,
    delete_conversation: gtk::Button,
    status: gtk::Label,
    session: Rc<RefCell<Session>>,
    engine: Option<Arc<dyn ChatEngine>>,
    models: gtk::ComboBoxText,
    refresh_models: gtk::Button,
    model_status: gtk::Label,
}

pub(crate) fn build(app: &gtk::Application) {
    let widgets = build_window(app, None);
    refresh_model_list(&widgets);
}

#[cfg(test)]
fn build_with_engine(app: &gtk::Application, engine: Arc<dyn ChatEngine>) -> Rc<Widgets> {
    build_window(app, Some(engine))
}

fn build_window(app: &gtk::Application, engine: Option<Arc<dyn ChatEngine>>) -> Rc<Widgets> {
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Carnet Echo — communauté locale")
        .default_width(720)
        .default_height(700)
        .build();
    let layout = gtk::Box::new(gtk::Orientation::Vertical, 12);

    layout.set_margin_top(18);
    layout.set_margin_bottom(18);
    layout.set_margin_start(18);
    layout.set_margin_end(18);

    let heading = gtk::Label::new(Some("Rook"));
    heading.set_xalign(0.0);
    heading.set_hexpand(true);
    heading.add_css_class("title-2");
    let persona_hint = "Rook est une persona artificielle, pas une personne réelle. Il aime les petits rituels du quotidien, les échecs et les énigmes de logique.";
    heading.set_tooltip_text(Some(persona_hint));
    let details = gtk::MenuButton::builder()
        .label("À propos de Rook")
        .tooltip_text(persona_hint)
        .build();
    let profile = gtk::Label::new(Some(persona_hint));
    profile.set_wrap(true);
    profile.set_max_width_chars(38);
    profile.set_xalign(0.0);
    let profile_popover = gtk::Popover::new();
    profile_popover.set_child(Some(&profile));
    details.set_popover(Some(&profile_popover));
    let heading_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    heading_bar.append(&heading);
    heading_bar.append(&details);
    layout.append(&heading_bar);

    let disclosure = gtk::Label::new(Some(
        "Persona artificielle · Session locale, effacée à la fermeture. Aucun accès à la Library. Seul Envoyer transmet du texte à Ollama.",
    ));
    disclosure.set_wrap(true);
    disclosure.set_xalign(0.0);
    layout.append(&disclosure);
    let model_bar = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let models = gtk::ComboBoxText::new();
    models.update_property(&[gtk::accessible::Property::Label("Modèle local")]);
    models.append(Some(MODEL), MODEL);
    models.set_active_id(Some(MODEL));
    let refresh_models = gtk::Button::with_label("Actualiser les modèles");
    model_bar.append(&gtk::Label::new(Some("Modèle local")));
    model_bar.append(&models);
    model_bar.append(&refresh_models);
    let model_status = gtk::Label::new(None);
    model_status.set_xalign(0.0);
    model_status.set_wrap(true);
    model_bar.append(&model_status);
    let offline_note = gtk::Label::new(Some(
        "Pour un usage hors ligne, désactivez le cloud dans Ollama. L’application ne contrôle pas les connexions du serveur.",
    ));
    offline_note.set_wrap(true);
    offline_note.set_max_width_chars(40);
    offline_note.set_xalign(0.0);
    model_bar.append(&offline_note);
    let model_popover = gtk::Popover::new();
    model_popover.set_child(Some(&model_bar));
    let model_menu = gtk::MenuButton::builder()
        .label(format!("Modèle : {MODEL}"))
        .popover(&model_popover)
        .build();
    models.connect_changed({
        let weak = model_menu.downgrade();
        move |models| {
            if let Some(menu) = weak.upgrade() {
                menu.set_label(
                    &models
                        .active_id()
                        .map_or_else(|| "Choisir un modèle".into(), |id| format!("Modèle : {id}")),
                );
            }
        }
    });
    heading_bar.append(&model_menu);

    let transcript_label = gtk::Label::new(Some("Conversation"));
    transcript_label.set_xalign(0.0);
    let conversation_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let conversations = gtk::ComboBoxText::new();
    conversations.update_property(&[gtk::accessible::Property::Label("Choisir une conversation")]);
    append_conversation(&conversations, 0);
    conversations.set_active_id(Some("0"));
    let delete_conversation = gtk::Button::with_label("Supprimer ce fil…");
    conversation_bar.append(&transcript_label);
    conversation_bar.append(&conversations);
    let new_conversation = gtk::Button::with_label("Nouvelle conversation");
    conversation_bar.append(&new_conversation);
    conversation_bar.append(&delete_conversation);
    layout.append(&conversation_bar);
    let transcript = gtk::Box::new(gtk::Orientation::Vertical, 10);
    transcript.add_css_class("iw-transcript");
    transcript.update_property(&[gtk::accessible::Property::Label(
        "Transcription de la conversation",
    )]);
    let transcript_scroll = scroll(&transcript, 250);
    transcript_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
    layout.append(&transcript_scroll);
    layout.append(&read_more_button(&transcript_scroll.vadjustment()));

    let composer_label = gtk::Label::new(Some("Votre message"));
    composer_label.set_xalign(0.0);
    layout.append(&composer_label);
    let composer = gtk::TextView::new();
    composer.add_css_class("iw-conversation");
    composer.set_wrap_mode(gtk::WrapMode::WordChar);
    composer.set_accepts_tab(false);
    composer.update_property(&[gtk::accessible::Property::Label("Composer un message")]);
    let composer_scroll = scroll(&composer, 110);
    composer_scroll.set_vexpand(false);
    layout.append(&composer_scroll);
    let enter_to_send = gtk::CheckButton::with_label("Envoyer avec Entrée");
    enter_to_send.set_active(true);
    enter_to_send.set_tooltip_text(Some("Maj + Entrée : retour à la ligne"));
    layout.append(&enter_to_send);

    let status = gtk::Label::new(Some("Votre message n’a pas été envoyé."));
    status.set_wrap(true);
    status.set_xalign(0.0);
    layout.append(&status);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let send = gtk::Button::with_label("Envoyer");
    send.add_css_class("suggested-action");
    send.update_property(&[gtk::accessible::Property::Label(
        "Envoyer le message à Rook",
    )]);
    let cancel = gtk::Button::with_label("Annuler");
    cancel.update_property(&[gtk::accessible::Property::Label(
        "Annuler la génération en cours",
    )]);
    cancel.set_sensitive(false);
    let quit = gtk::Button::with_label("Quitter");
    quit.update_property(&[gtk::accessible::Property::Label("Quitter Carnet Echo")]);
    actions.append(&send);
    actions.append(&cancel);
    actions.append(&quit);
    layout.append(&actions);
    window.set_child(Some(&layout));

    let widgets = Rc::new(Widgets {
        app: app.clone(),
        transcript,
        transcript_scroll,
        composer: composer.clone(),
        send: send.clone(),
        cancel: cancel.clone(),
        new_conversation: new_conversation.clone(),
        conversations: conversations.clone(),
        delete_conversation: delete_conversation.clone(),
        status,
        session: Rc::new(RefCell::new(Session::default())),
        engine,
        models,
        refresh_models: refresh_models.clone(),
        model_status,
    });
    refresh_models.connect_clicked({
        let weak = Rc::downgrade(&widgets);
        move |_| {
            if let Some(widgets) = weak.upgrade() {
                refresh_model_list(&widgets);
            }
        }
    });
    send.connect_clicked({
        let widgets = Rc::downgrade(&widgets);
        move |_| {
            if let Some(widgets) = widgets.upgrade() {
                begin_send(&widgets);
            }
        }
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed({
        let widgets = Rc::downgrade(&widgets);
        move |controller, key, _, modifiers| {
            let Some(widgets) = widgets.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if !widgets.send.is_sensitive()
                || !sends_on_key(key, modifiers, enter_to_send.is_active())
            {
                return glib::Propagation::Proceed;
            }
            // Let the input method commit a composition before treating Enter as Send.
            if !controller
                .current_event()
                .is_some_and(|event| widgets.composer.im_context_filter_keypress(event))
            {
                widgets.send.emit_clicked();
            }
            glib::Propagation::Stop
        }
    });
    composer.add_controller(keys);
    cancel.connect_clicked({
        let widgets = Rc::downgrade(&widgets);
        move |_| {
            if let Some(widgets) = widgets.upgrade() {
                cancel_request(&widgets, "Génération annulée. Votre texte est conservé.");
            }
        }
    });
    new_conversation.connect_clicked({
        let widgets = Rc::downgrade(&widgets);
        move |_| {
            if let Some(widgets) = widgets.upgrade() {
                create_conversation(&widgets);
            }
        }
    });
    conversations.connect_changed({
        let widgets = Rc::downgrade(&widgets);
        move |chooser| {
            if let (Some(widgets), Some(id)) = (
                widgets.upgrade(),
                chooser.active_id().and_then(|id| id.parse().ok()),
            ) {
                switch_conversation(&widgets, id);
            }
        }
    });
    delete_conversation.connect_clicked({
        let widgets = Rc::downgrade(&widgets);
        let window = window.downgrade();
        move |_| {
            let (Some(widgets), Some(window)) = (widgets.upgrade(), window.upgrade()) else {
                return;
            };
            let state = widgets.session.borrow();
            if state.closed || state.worker.is_some() {
                return;
            }
            let id = state.active_id;
            drop(state);
            let dialog = gtk::MessageDialog::builder()
                .transient_for(&window)
                .modal(true)
                .text("Supprimer cette conversation ?")
                .secondary_text("Les échanges et le brouillon de ce fil seront perdus.")
                .build();
            dialog.add_button("Annuler", gtk::ResponseType::Cancel);
            dialog.add_button("Supprimer", gtk::ResponseType::Accept);
            dialog.set_default_response(gtk::ResponseType::Cancel);
            let widgets = Rc::downgrade(&widgets);
            dialog.connect_response(move |dialog, response| {
                dialog.close();
                if response == gtk::ResponseType::Accept {
                    if let Some(widgets) = widgets.upgrade() {
                        delete_active_conversation(&widgets, id);
                    }
                }
            });
            dialog.present();
        }
    });
    let weak_window = window.downgrade();
    quit.connect_clicked(move |_| {
        if let Some(window) = weak_window.upgrade() {
            window.close();
        }
    });
    window.connect_close_request({
        let widgets = Rc::downgrade(&widgets);
        move |_| {
            if let Some(widgets) = widgets.upgrade() {
                close_session(&widgets);
            }
            glib::Propagation::Proceed
        }
    });
    glib::timeout_add_local(POLL_INTERVAL, {
        let widgets = widgets.clone();
        move || poll_worker(&widgets)
    });
    crate::theme::add_selector(&window);
    window.present();
    composer.grab_focus();
    widgets
}

fn scroll(child: &impl IsA<gtk::Widget>, height: i32) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(child)
        .vexpand(true)
        .min_content_height(height)
        .build()
}

fn read_more_button(adjustment: &gtk::Adjustment) -> gtk::Button {
    let button = gtk::Button::with_label("Voir la suite ↓");
    button.set_halign(gtk::Align::End);
    button.set_sensitive(has_more_below(adjustment));
    let update = {
        let button = button.downgrade();
        move |adjustment: &gtk::Adjustment| {
            if let Some(button) = button.upgrade() {
                button.set_sensitive(has_more_below(adjustment));
            }
        }
    };
    adjustment.connect_changed(update.clone());
    adjustment.connect_value_changed(update);
    let adjustment = adjustment.clone();
    button.connect_clicked(move |_| {
        adjustment.set_value(adjustment.value() + adjustment.page_size() * 0.85);
    });
    button
}

fn has_more_below(adjustment: &gtk::Adjustment) -> bool {
    adjustment.upper() - adjustment.page_size() - adjustment.value() > 2.0
}

fn sends_on_key(key: gtk::gdk::Key, modifiers: gtk::gdk::ModifierType, enabled: bool) -> bool {
    use gtk::gdk::{Key, ModifierType as Mod};
    enabled
        && matches!(key, Key::Return | Key::KP_Enter)
        && !modifiers.intersects(
            Mod::SHIFT_MASK
                | Mod::CONTROL_MASK
                | Mod::ALT_MASK
                | Mod::SUPER_MASK
                | Mod::META_MASK
                | Mod::HYPER_MASK,
        )
}

fn refresh_model_list(widgets: &Rc<Widgets>) {
    if widgets.session.borrow().worker.is_some() || !widgets.refresh_models.is_sensitive() {
        return;
    }
    widgets.refresh_models.set_sensitive(false);
    widgets
        .model_status
        .set_text("Recherche des modèles Ollama installés…");
    let (sender, receiver) = mpsc::channel();
    if thread::Builder::new()
        .name("inner-world-models".into())
        .spawn(move || {
            let _ = sender.send(Ollama::installed_models());
        })
        .is_err()
    {
        widgets
            .model_status
            .set_text("Impossible de démarrer la recherche des modèles.");
        widgets.refresh_models.set_sensitive(true);
        return;
    }
    let widgets = Rc::downgrade(widgets);
    glib::timeout_add_local(POLL_INTERVAL, move || {
        let Some(widgets) = widgets.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Recherche des modèles interrompue.".into())
            }
        };
        if widgets.session.borrow().closed {
            return glib::ControlFlow::Break;
        }
        // Never replace the selection while a generation owns a model snapshot.
        if widgets.session.borrow().worker.is_some() {
            widgets
                .model_status
                .set_text("Actualisez la liste après la réponse.");
            return glib::ControlFlow::Break;
        }
        match result {
            Ok(names) => {
                let selected = widgets.models.active_id();
                widgets.models.remove_all();
                for name in &names {
                    widgets.models.append(Some(name), name);
                }
                if let Some(name) = selected {
                    widgets.models.set_active_id(Some(&name));
                }
                widgets.model_status.set_text(if names.is_empty() {
                    "Aucun modèle local GGUF trouvé. Installez un modèle dans Ollama puis actualisez."
                } else if widgets.models.active_id().is_none() {
                    "Choisissez un modèle local dans la liste."
                } else { "" });
            }
            Err(error) => widgets.model_status.set_text(&error),
        }
        widgets.refresh_models.set_sensitive(true);
        glib::ControlFlow::Break
    });
}

fn begin_send(widgets: &Widgets) {
    let buffer = widgets.composer.buffer();
    let text = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string();
    if text.trim().is_empty() {
        widgets
            .status
            .set_text("Écrivez un message avant de l’envoyer.");
        return;
    }
    if text.len() > MAX_USER_BYTES {
        widgets.status.set_text(&format!(
            "Message trop long : maximum {} octets UTF-8. Votre texte est conservé.",
            MAX_USER_BYTES
        ));
        return;
    }
    let mut state = widgets.session.borrow_mut();
    if state.worker.is_some() {
        widgets
            .status
            .set_text("Annulez ou attendez la requête en cours.");
        return;
    }
    if state.messages.len() / 2 >= MAX_EXCHANGES {
        widgets
            .status
            .set_text("Limite atteinte. Commencez une nouvelle conversation.");
        return;
    }
    if !widgets.refresh_models.is_sensitive() {
        widgets
            .status
            .set_text("Attendez la fin de la recherche des modèles.");
        return;
    }
    let Some(model) = widgets.models.active_id() else {
        widgets
            .status
            .set_text("Choisissez un modèle local avant d’envoyer.");
        return;
    };
    let model = model.to_string();
    state.generation = state.generation.wrapping_add(1);
    let request_id = state.generation;
    let mut history = state.messages.clone();
    history.push(Message {
        role: Role::User,
        content: text.clone(),
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let engine = widgets.engine.clone();
    let application_hold = widgets.app.hold();
    let (sender, receiver) = mpsc::channel();
    let spawn_result = thread::Builder::new()
        .name("carnet-echo-local-chat".into())
        .spawn(move || {
            let result = match engine {
                Some(engine) => engine.reply(&history, &worker_cancel),
                None => Ollama::reply_with_model(&model, &history, &worker_cancel),
            };
            let _ = sender.send((request_id, result));
        });
    if spawn_result.is_err() {
        widgets
            .status
            .set_text("Impossible de démarrer la requête locale. Votre texte est conservé.");
        return;
    }
    state.pending = Some(text);
    state.worker = Some(Worker {
        request_id,
        cancel,
        receiver,
        _application_hold: application_hold,
    });
    widgets.composer.buffer().set_text("");
    render_transcript(widgets, &state.messages, state.pending.as_deref());
    widgets.composer.set_editable(false);
    widgets.send.set_sensitive(false);
    widgets.cancel.set_sensitive(true);
    set_conversation_controls(widgets, false);
    widgets.status.set_text("Rook prépare une réponse locale…");
}

fn cancel_request(widgets: &Widgets, message: &str) {
    let state = &mut *widgets.session.borrow_mut();
    if let Some(worker) = &state.worker {
        worker.cancel.store(true, Ordering::Relaxed);
        state.generation = state.generation.wrapping_add(1);
        restore_pending_draft(widgets, state);
        widgets.status.set_text(message);
        widgets.cancel.set_sensitive(false);
        set_conversation_controls(widgets, false);
    }
}

fn restore_pending_draft(widgets: &Widgets, state: &mut Session) {
    if let Some(text) = state.pending.take() {
        widgets.composer.buffer().set_text(&text);
        render_transcript(widgets, &state.messages, None);
    }
}

fn close_session(widgets: &Widgets) {
    let mut state = widgets.session.borrow_mut();
    state.closed = true;
    state.generation = state.generation.wrapping_add(1);
    state.messages.clear();
    state.inactive.clear();
    state.pending = None;
    if let Some(worker) = &state.worker {
        worker.cancel.store(true, Ordering::Relaxed);
    }
    clear_transcript(&widgets.transcript);
    widgets.composer.buffer().set_text("");
    widgets.composer.set_editable(false);
    widgets.send.set_sensitive(false);
    widgets.cancel.set_sensitive(false);
    set_conversation_controls(widgets, false);
}

fn set_conversation_controls(widgets: &Widgets, idle: bool) {
    widgets.conversations.set_sensitive(idle);
    widgets.new_conversation.set_sensitive(idle);
    widgets.delete_conversation.set_sensitive(idle);
    widgets.models.set_sensitive(idle);
    widgets.refresh_models.set_sensitive(idle);
}

fn append_conversation(chooser: &gtk::ComboBoxText, id: u64) {
    chooser.append(Some(&id.to_string()), &format!("Conversation {}", id + 1));
}

fn create_conversation(widgets: &Widgets) {
    let id = {
        let mut state = widgets.session.borrow_mut();
        if state.closed || state.worker.is_some() {
            return;
        }
        if state.inactive.len() + 1 >= MAX_CONVERSATIONS {
            widgets
                .status
                .set_text("Limite de 12 conversations. Supprimez un fil pour en créer un autre.");
            return;
        }
        state.last_id += 1;
        let id = state.last_id;
        state.inactive.push(SavedConversation {
            id,
            ..Default::default()
        });
        id
    };
    append_conversation(&widgets.conversations, id);
    widgets.conversations.set_active_id(Some(&id.to_string()));
}

fn switch_conversation(widgets: &Widgets, id: u64) {
    let mut state = widgets.session.borrow_mut();
    if state.active_id == id || state.closed || state.worker.is_some() {
        return;
    }
    let Some(index) = state
        .inactive
        .iter()
        .position(|conversation| conversation.id == id)
    else {
        return;
    };
    let buffer = widgets.composer.buffer();
    let draft = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string();
    let previous = SavedConversation {
        id: state.active_id,
        messages: std::mem::take(&mut state.messages),
        draft,
    };
    let next = std::mem::replace(&mut state.inactive[index], previous);
    state.active_id = next.id;
    state.messages = next.messages;
    buffer.set_text(&next.draft);
    render_transcript(widgets, &state.messages, None);
    widgets
        .status
        .set_text("Conversation en mémoire. Aucun envoi automatique.");
}

fn delete_active_conversation(widgets: &Widgets, id: u64) {
    let next = {
        let mut state = widgets.session.borrow_mut();
        if state.active_id != id || state.closed || state.worker.is_some() {
            return;
        }
        state.messages.clear();
        widgets.composer.buffer().set_text("");
        state
            .inactive
            .iter()
            .map(|conversation| conversation.id)
            .min()
    };
    if let Some(next) = next {
        widgets.conversations.set_active_id(Some(&next.to_string()));
        let mut state = widgets.session.borrow_mut();
        state.inactive.retain(|conversation| conversation.id != id);
        // IDs are appended in order, but previously deleted rows leave gaps.
        let index = state
            .inactive
            .iter()
            .filter(|conversation| conversation.id < id)
            .count()
            + usize::from(next < id);
        drop(state);
        widgets.conversations.remove(index as i32);
    } else {
        clear_transcript(&widgets.transcript);
    }
    widgets.status.set_text("Conversation supprimée.");
}

fn poll_worker(widgets: &Widgets) -> glib::ControlFlow {
    let (request_id, result) = {
        let mut state = widgets.session.borrow_mut();
        let Some(worker) = state.worker.as_ref() else {
            return if state.closed {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            };
        };
        match worker.receiver.try_recv() {
            Ok((completed_id, result)) => {
                let Some(worker) = state.worker.take() else {
                    return glib::ControlFlow::Continue;
                };
                if completed_id == worker.request_id {
                    (worker.request_id, result)
                } else {
                    (
                        worker.request_id,
                        Err("Résultat local devenu obsolète.".into()),
                    )
                }
            }
            Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => {
                let Some(worker) = state.worker.take() else {
                    return glib::ControlFlow::Continue;
                };
                (
                    worker.request_id,
                    Err("La requête locale s’est interrompue.".into()),
                )
            }
        }
    };
    let mut state = widgets.session.borrow_mut();
    let current = request_id == state.generation && !state.closed;
    if current {
        match result {
            Ok(reply) => {
                if let Some(user_text) = state.pending.take() {
                    state.messages.push(Message {
                        role: Role::User,
                        content: user_text,
                    });
                    state.messages.push(Message {
                        role: Role::Assistant,
                        content: reply,
                    });
                    render_transcript(widgets, &state.messages, None);
                    widgets
                        .status
                        .set_text("Réponse locale terminée. Cette session n’est pas enregistrée.");
                }
            }
            Err(error) => {
                restore_pending_draft(widgets, &mut state);
                widgets.status.set_text(&format!(
                    "Impossible d’obtenir une réponse locale : {error}. Votre texte est conservé ; corrigez le problème ou commencez une nouvelle conversation."
                ));
            }
        }
    }
    let idle = state.worker.is_none();
    widgets.composer.set_editable(idle && !state.closed);
    widgets.send.set_sensitive(idle && !state.closed);
    widgets.cancel.set_sensitive(false);
    set_conversation_controls(widgets, idle && !state.closed);
    if state.closed {
        glib::ControlFlow::Break
    } else {
        glib::ControlFlow::Continue
    }
}

fn clear_transcript(transcript: &gtk::Box) {
    while let Some(row) = transcript.first_child() {
        transcript.remove(&row);
    }
}

fn message_card(role: &Role, content: &str, markdown: bool) -> gtk::Grid {
    let (name, class, column) = match role {
        Role::User => ("Vous", "iw-outgoing", 1),
        Role::Assistant => ("Rook", "iw-incoming", 0),
    };
    // The viewport can be taller than a short thread; only the viewport should grow.
    let row = gtk::Grid::builder()
        .column_homogeneous(true)
        .valign(gtk::Align::Start)
        .vexpand(false)
        .build();
    let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
    card.set_valign(gtk::Align::Start);
    card.set_vexpand(false);
    card.add_css_class("iw-message");
    card.add_css_class(class);
    let heading = gtk::Label::new(Some(name));
    heading.set_xalign(0.0);
    heading.add_css_class("iw-speaker");
    card.append(&heading);

    if markdown {
        let body = gtk::TextView::new();
        body.set_vexpand(false);
        body.set_editable(false);
        body.set_cursor_visible(false);
        body.set_wrap_mode(gtk::WrapMode::WordChar);
        body.set_accepts_tab(false);
        body.update_property(&[gtk::accessible::Property::Label(name)]);
        let buffer = body.buffer();
        crate::markdown::render(&buffer, content);
        // Unlike the Library, a chat card must stay within the conversation width.
        if let Some(table) = buffer.tag_table().lookup("md-table") {
            table.set_wrap_mode(gtk::WrapMode::WordChar);
        }
        card.append(&body);
    } else {
        // Plain turns do not need a text editor's delayed layout and measurement.
        let body = gtk::Label::new(Some(content));
        body.set_selectable(true);
        body.set_xalign(0.0);
        body.set_wrap(true);
        body.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        card.append(&body);
    }
    row.attach(&card, column, 0, 4, 1);
    row.attach(
        &gtk::Box::new(gtk::Orientation::Horizontal, 0),
        if column == 0 { 4 } else { 0 },
        0,
        1,
        1,
    );
    row
}

fn render_transcript(widgets: &Widgets, messages: &[Message], pending: Option<&str>) {
    clear_transcript(&widgets.transcript);
    let mut anchor = None;
    for message in messages {
        let row = message_card(
            &message.role,
            &message.content,
            message.role == Role::Assistant,
        );
        if message.role == Role::Assistant {
            anchor = Some(row.downgrade());
        }
        widgets.transcript.append(&row);
    }
    if let Some(text) = pending {
        let row = message_card(&Role::User, text, false);
        anchor = Some(row.downgrade());
        widgets.transcript.append(&row);
        widgets.transcript.append(&message_card(
            &Role::Assistant,
            "Prépare une réponse…",
            false,
        ));
    }
    let Some(anchor) = anchor else { return };
    let adjustment = widgets.transcript_scroll.vadjustment().downgrade();
    // A newly allocated TextView can reflow after its first frame, changing both
    // the anchor and the scroll range. Track both until layout has settled.
    let previous = std::cell::Cell::new(None);
    let stable = std::cell::Cell::new(0);
    let remaining = std::cell::Cell::new(24);
    widgets.transcript.add_tick_callback(move |transcript, _| {
        let (Some(row), Some(adjustment)) = (anchor.upgrade(), adjustment.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        if row.height() > 0 && adjustment.page_size() > 0.0 {
            if let Some(bounds) = row.compute_bounds(transcript) {
                let geometry = (
                    f64::from(bounds.y()),
                    adjustment.upper(),
                    adjustment.page_size(),
                );
                let target = geometry.0.clamp(
                    adjustment.lower(),
                    (geometry.1 - geometry.2).max(adjustment.lower()),
                );
                let already_positioned = (adjustment.value() - target).abs() <= 1.0;
                if previous.replace(Some(geometry)) == Some(geometry) && already_positioned {
                    stable.set(stable.get() + 1);
                    if stable.get() >= 3 {
                        return glib::ControlFlow::Break;
                    }
                } else {
                    stable.set(0);
                    adjustment.set_value(target);
                }
            }
        }
        remaining.set(remaining.get() - 1);
        if remaining.get() > 0 {
            glib::ControlFlow::Continue
        } else {
            glib::ControlFlow::Break
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unmodified_enter_sends_when_enabled() {
        use gtk::gdk::{Key, ModifierType as Mod};
        assert!(sends_on_key(Key::Return, Mod::empty(), true));
        assert!(sends_on_key(Key::KP_Enter, Mod::LOCK_MASK, true));
        assert!(!sends_on_key(Key::Return, Mod::SHIFT_MASK, true));
        assert!(!sends_on_key(Key::Return, Mod::CONTROL_MASK, true));
        assert!(!sends_on_key(Key::Return, Mod::empty(), false));
        assert!(!sends_on_key(Key::space, Mod::empty(), true));
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn first_pending_bubbles_stay_compact_in_a_tall_window() {
        let app = test_app("org.carnetecho.LocalCompactTest");
        let widgets = build_with_engine(&app, Arc::new(WaitForCancel));
        let window = app.windows()[0].clone();
        crate::theme::install(&gtk::prelude::WidgetExt::display(&window));
        window
            .child()
            .expect("theme surface")
            .add_css_class("iw-cherry");
        window.set_default_size(720, 980);
        widgets.composer.buffer().set_text("Bonjour");
        begin_send(&widgets);
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            while glib::MainContext::default().iteration(false) {}
            if widgets
                .transcript
                .last_child()
                .is_some_and(|row| row.height() > 0)
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "pending cards were not allocated"
            );
            thread::sleep(Duration::from_millis(5));
        }
        let heights = [
            widgets.transcript.first_child().unwrap(),
            widgets.transcript.last_child().unwrap(),
        ]
        .map(|row| row.height());
        let has_extra_scroll = has_more_below(&widgets.transcript_scroll.vadjustment());
        cancel_request(&widgets, "Annulée");
        wait_for_worker(&widgets);
        window.close();
        assert!(!has_extra_scroll, "two short pending cards should fit");
        assert!(
            heights.into_iter().all(|height| (1..110).contains(&height)),
            "pending card heights: {heights:?}"
        );
    }

    fn transcript_text(transcript: &gtk::Box) -> String {
        let mut turns = Vec::new();
        let mut row = transcript.first_child();
        while let Some(widget) = row {
            let grid = widget.downcast_ref::<gtk::Grid>().expect("message row");
            let card = grid.child_at(1, 0).expect("message card");
            let heading = card
                .first_child()
                .unwrap()
                .downcast::<gtk::Label>()
                .unwrap();
            let body = card.last_child().unwrap();
            let text = if let Some(label) = body.downcast_ref::<gtk::Label>() {
                label.text()
            } else {
                let buffer = body.downcast_ref::<gtk::TextView>().unwrap().buffer();
                buffer.text(&buffer.start_iter(), &buffer.end_iter(), false)
            };
            turns.push(format!("{}\n{text}", heading.text()));
            row = widget.next_sibling();
        }
        turns.join("\n\n")
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn bubbles_distinguish_speakers_and_open_long_replies_at_the_start() {
        let app = test_app("org.carnetecho.LocalTranscriptTest");
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        render_transcript(
            &widgets,
            &[
                Message {
                    role: Role::User,
                    content: "**Texte littéral**".into(),
                },
                Message {
                    role: Role::Assistant,
                    content: "**Énigme**\n\n".repeat(80),
                },
            ],
            None,
        );
        let first = widgets
            .transcript
            .first_child()
            .unwrap()
            .downcast::<gtk::Grid>()
            .unwrap();
        let last = widgets
            .transcript
            .last_child()
            .unwrap()
            .downcast::<gtk::Grid>()
            .unwrap();
        assert!(first.child_at(4, 0).unwrap().has_css_class("iw-outgoing"));
        let rook = last.child_at(0, 0).unwrap();
        assert!(rook.has_css_class("iw-incoming"));
        let text = transcript_text(&widgets.transcript);
        assert!(text.starts_with("Vous\n**Texte littéral**\n\nRook\nÉnigme"));
        assert!(!text.contains("**Énigme**"));
        let view = rook
            .last_child()
            .unwrap()
            .downcast::<gtk::TextView>()
            .unwrap();
        let buffer = view.buffer();
        let tag = buffer.tag_table().lookup("md-strong").unwrap();
        assert!(buffer.start_iter().has_tag(&tag));
        let adjustment = widgets.transcript_scroll.vadjustment();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            while glib::MainContext::default().iteration(false) {}
            if let Some(bounds) = last.compute_bounds(&widgets.transcript) {
                if has_more_below(&adjustment)
                    && (f64::from(bounds.y()) - adjustment.value()).abs() <= 2.0
                {
                    break;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "reply start not visible: scroll {}, upper {}, page {}, body height {}",
                adjustment.value(),
                adjustment.upper(),
                adjustment.page_size(),
                view.height()
            );
            thread::sleep(Duration::from_millis(5));
        }
        let more = read_more_button(&adjustment);
        let before = adjustment.value();
        more.emit_clicked();
        assert!(adjustment.value() > before);
        adjustment.set_value(adjustment.upper());
        assert!(!more.is_sensitive());
        app.windows()[0].close();
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn sending_after_a_long_reply_reveals_the_new_message_and_waiting_card() {
        struct LongReply(Arc<AtomicBool>);
        impl ChatEngine for LongReply {
            fn reply(&self, _: &[Message], cancel: &AtomicBool) -> Result<String, String> {
                while !self.0.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(5));
                }
                Ok("Début de la nouvelle réponse.\n\n".repeat(60))
            }
        }
        let app = test_app("org.carnetecho.LocalPendingScrollTest");
        let release = Arc::new(AtomicBool::new(false));
        let widgets = build_with_engine(&app, Arc::new(LongReply(release.clone())));
        {
            let mut state = widgets.session.borrow_mut();
            state.messages = vec![
                Message {
                    role: Role::User,
                    content: "Premier sujet".into(),
                },
                Message {
                    role: Role::Assistant,
                    content: "Un long paragraphe.\n\n".repeat(80),
                },
            ];
            render_transcript(&widgets, &state.messages, None);
        }
        let adjustment = widgets.transcript_scroll.vadjustment();
        let settle = || {
            let end = std::time::Instant::now() + Duration::from_millis(450);
            while std::time::Instant::now() < end {
                while glib::MainContext::default().iteration(false) {}
                thread::sleep(Duration::from_millis(5));
            }
        };
        settle();
        assert!(adjustment.upper() > 2.0 * adjustment.page_size());
        adjustment.set_value(adjustment.lower());
        widgets.composer.buffer().set_text("Une nouvelle question");
        widgets.send.emit_clicked();
        settle();
        let waiting = widgets.transcript.last_child().unwrap();
        let outgoing = waiting.prev_sibling().unwrap();
        let y = f64::from(outgoing.compute_bounds(&widgets.transcript).unwrap().y());
        let bottom = waiting.compute_bounds(&widgets.transcript).unwrap();
        assert!(
            adjustment.value() <= y + 2.0,
            "message heading is above the viewport"
        );
        assert!(
            f64::from(bottom.y() + bottom.height())
                <= adjustment.value() + adjustment.page_size() + 2.0,
            "waiting card is below the viewport: scroll={} page={} outgoing={y} waiting={bottom:?}",
            adjustment.value(),
            adjustment.page_size()
        );
        release.store(true, Ordering::Release);
        wait_for_worker(&widgets);
        settle();
        let reply = widgets.transcript.last_child().unwrap();
        let y = f64::from(reply.compute_bounds(&widgets.transcript).unwrap().y());
        assert!(
            (adjustment.value() - y).abs() <= 2.0,
            "latest reply should start at the viewport top"
        );
        assert!(has_more_below(&adjustment));
        app.windows()[0].close();
    }

    struct FakeEngine;
    impl ChatEngine for FakeEngine {
        fn reply(&self, history: &[Message], _: &AtomicBool) -> Result<String, String> {
            let message = history
                .last()
                .map(|message| message.content.as_str())
                .unwrap_or("");
            Ok(format!("Réponse à {message}"))
        }
    }

    struct WaitForCancel;
    impl ChatEngine for WaitForCancel {
        fn reply(&self, _: &[Message], cancel: &AtomicBool) -> Result<String, String> {
            while !cancel.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(2));
            }
            Ok("Réponse devenue obsolète".into())
        }
    }

    struct GatedEngine(Arc<AtomicBool>);
    impl ChatEngine for GatedEngine {
        fn reply(&self, _: &[Message], _: &AtomicBool) -> Result<String, String> {
            while !self.0.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(2));
            }
            Ok("Réponse terminée".into())
        }
    }

    struct FailsAfterOneExchange;
    impl ChatEngine for FailsAfterOneExchange {
        fn reply(&self, history: &[Message], _: &AtomicBool) -> Result<String, String> {
            if history.len() == 1 {
                Ok("Première réponse valide".into())
            } else {
                Err("Réponse Ollama invalide ou incomplète.".into())
            }
        }
    }

    struct ContextLimitEngine;
    impl ChatEngine for ContextLimitEngine {
        fn reply(&self, _: &[Message], _: &AtomicBool) -> Result<String, String> {
            Err("Conversation trop longue. Commencez une nouvelle conversation.".into())
        }
    }

    struct SlowCancelEngine(Arc<AtomicBool>);
    impl ChatEngine for SlowCancelEngine {
        fn reply(&self, _: &[Message], cancel: &AtomicBool) -> Result<String, String> {
            while !cancel.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(2));
            }
            thread::sleep(Duration::from_millis(180));
            self.0.store(true, Ordering::Release);
            Ok("Réponse après fermeture".into())
        }
    }

    fn test_app(id: &str) -> gtk::Application {
        gtk::init().expect("GTK display available");
        let app = gtk::Application::builder()
            .application_id(id)
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gtk::gio::Cancellable>)
            .expect("application registration");
        app
    }

    fn wait_for_worker(widgets: &Widgets) {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while widgets.session.borrow().worker.is_some() && std::time::Instant::now() < deadline {
            let _ = poll_worker(widgets);
            while glib::MainContext::default().iteration(false) {}
            thread::sleep(Duration::from_millis(3));
        }
        assert!(
            widgets.session.borrow().worker.is_none(),
            "worker did not finish in time"
        );
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn explicit_send_displays_pending_turn_then_one_completed_pair() {
        let app = test_app("org.carnetecho.LocalSendTest");
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        widgets.composer.buffer().set_text("Mon rituel du matin");
        begin_send(&widgets);
        assert!(widgets.session.borrow().messages.is_empty());
        let text = || transcript_text(&widgets.transcript);
        assert_eq!(
            text(),
            "Vous\nMon rituel du matin\n\nRook\nPrépare une réponse…"
        );
        assert_eq!(widgets.composer.buffer().char_count(), 0);
        wait_for_worker(&widgets);
        assert_eq!(text().matches("Vous\n").count(), 1);
        assert!(!text().contains("Prépare une réponse"));
        let state = widgets.session.borrow();
        assert_eq!(state.messages.len(), 2);
        assert_eq!(state.messages[0].content, "Mon rituel du matin");
        assert_eq!(state.messages[1].content, "Réponse à Mon rituel du matin");
        assert!(text().contains("Rook\nRéponse à Mon rituel du matin"));
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn switching_and_creating_are_disabled_until_cancel_cleanup() {
        let app = test_app("org.carnetecho.LocalSwitchWaitTest");
        let widgets = build_with_engine(&app, Arc::new(WaitForCancel));
        create_conversation(&widgets);
        widgets.composer.buffer().set_text("Texte temporaire");
        begin_send(&widgets);
        assert!(!widgets.conversations.is_sensitive());
        assert!(!widgets.new_conversation.is_sensitive());
        assert!(!widgets.delete_conversation.is_sensitive());
        switch_conversation(&widgets, 0);
        create_conversation(&widgets);
        delete_active_conversation(&widgets, 1);
        assert_eq!(widgets.session.borrow().active_id, 1);
        assert_eq!(widgets.session.borrow().last_id, 1);
        cancel_request(&widgets, "Annulée");
        wait_for_worker(&widgets);
        assert!(widgets.conversations.is_sensitive());
        assert!(widgets.transcript.first_child().is_none());
        assert!(widgets.session.borrow().pending.is_none());
        app.windows()[0].close();
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn switching_preserves_distinct_history_and_drafts_and_deletes_only_selected_thread() {
        struct CountsHistory;
        impl ChatEngine for CountsHistory {
            fn reply(&self, history: &[Message], _: &AtomicBool) -> Result<String, String> {
                Ok(format!("{} message(s) dans ce fil", history.len()))
            }
        }
        let app = test_app("org.carnetecho.LocalSwitchTest");
        let widgets = build_with_engine(&app, Arc::new(CountsHistory));
        let composer = widgets.composer.buffer();
        composer.set_text("Premier sujet");
        widgets.send.emit_clicked();
        wait_for_worker(&widgets);
        composer.set_text("Brouillon du premier fil");
        widgets.new_conversation.emit_clicked();
        assert!(widgets.transcript.first_child().is_none());
        assert_eq!(composer.char_count(), 0);
        composer.set_text("Second sujet");
        widgets.send.emit_clicked();
        wait_for_worker(&widgets);
        assert_eq!(
            widgets.session.borrow().messages[1].content,
            "1 message(s) dans ce fil"
        );
        assert!(!transcript_text(&widgets.transcript).contains("Premier sujet"));
        composer.set_text("Brouillon du second fil");
        assert!(widgets.conversations.set_active_id(Some("0")));
        assert!(transcript_text(&widgets.transcript).contains("Premier sujet"));
        assert_eq!(
            composer.text(&composer.start_iter(), &composer.end_iter(), false),
            "Brouillon du premier fil"
        );
        assert!(widgets.conversations.set_active_id(Some("1")));
        assert_eq!(
            composer.text(&composer.start_iter(), &composer.end_iter(), false),
            "Brouillon du second fil"
        );
        delete_active_conversation(&widgets, 1);
        assert_eq!(widgets.conversations.active_id().as_deref(), Some("0"));
        assert!(!widgets.conversations.set_active_id(Some("1")));
        assert!(transcript_text(&widgets.transcript).contains("Premier sujet"));
        assert_eq!(
            composer.text(&composer.start_iter(), &composer.end_iter(), false),
            "Brouillon du premier fil"
        );
        app.windows()[0].close();
        assert!(widgets.session.borrow().inactive.is_empty());
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn composer_is_locked_until_a_successful_reply_is_committed() {
        let app = test_app("org.carnetecho.LocalComposerTest");
        let release = Arc::new(AtomicBool::new(false));
        let widgets = build_with_engine(&app, Arc::new(GatedEngine(release.clone())));
        widgets.composer.buffer().set_text("Texte envoyé");
        begin_send(&widgets);
        assert!(!widgets.composer.is_editable());
        release.store(true, Ordering::Release);
        wait_for_worker(&widgets);
        assert!(widgets.composer.is_editable());
        assert_eq!(
            widgets.composer.buffer().text(
                &widgets.composer.buffer().start_iter(),
                &widgets.composer.buffer().end_iter(),
                false,
            ),
            ""
        );
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn cancel_button_discards_queued_success_then_new_conversation_opens_empty() {
        let app = test_app("org.carnetecho.LocalCancelButtonTest");
        let release = Arc::new(AtomicBool::new(false));
        let widgets = build_with_engine(&app, Arc::new(GatedEngine(release.clone())));
        widgets.composer.buffer().set_text("Brouillon envoyé");
        begin_send(&widgets);
        release.store(true, Ordering::Release);
        let completed = widgets
            .session
            .borrow()
            .worker
            .as_ref()
            .expect("active worker")
            .receiver
            .recv_timeout(Duration::from_secs(3))
            .expect("completed reply before cancellation");
        let (sender, receiver) = mpsc::channel();
        sender.send(completed).expect("queue the completed reply");
        widgets
            .session
            .borrow_mut()
            .worker
            .as_mut()
            .expect("active worker")
            .receiver = receiver;
        widgets.cancel.emit_clicked();
        assert!(widgets.transcript.first_child().is_none());
        assert!(!widgets.send.is_sensitive());
        let _ = poll_worker(&widgets);
        assert!(widgets.send.is_sensitive());
        assert!(widgets.session.borrow().messages.is_empty());
        assert_eq!(
            widgets.composer.buffer().text(
                &widgets.composer.buffer().start_iter(),
                &widgets.composer.buffer().end_iter(),
                false,
            ),
            "Brouillon envoyé"
        );
        assert!(widgets.status.text().contains("Génération annulée"));
        widgets.new_conversation.emit_clicked();
        assert!(widgets.session.borrow().messages.is_empty());
        assert_eq!(
            widgets.composer.buffer().text(
                &widgets.composer.buffer().start_iter(),
                &widgets.composer.buffer().end_iter(),
                false,
            ),
            ""
        );
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn failed_reply_preserves_prior_exchange_and_pending_draft() {
        let app = test_app("org.carnetecho.LocalFailedReplyTest");
        let widgets = build_with_engine(&app, Arc::new(FailsAfterOneExchange));
        widgets.composer.buffer().set_text("Premier message");
        widgets.send.emit_clicked();
        wait_for_worker(&widgets);
        let previous = transcript_text(&widgets.transcript);
        widgets.composer.buffer().set_text("Brouillon à préserver");
        widgets.send.emit_clicked();
        wait_for_worker(&widgets);
        assert_eq!(widgets.session.borrow().messages.len(), 2);
        assert_eq!(transcript_text(&widgets.transcript), previous);
        let draft = widgets.composer.buffer();
        assert_eq!(
            draft.text(&draft.start_iter(), &draft.end_iter(), false),
            "Brouillon à préserver"
        );
        assert!(widgets.composer.is_editable());
        assert!(widgets.send.is_sensitive());
        assert!(widgets.status.text().contains("invalide"));
        app.windows()[0].close();
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn context_limit_error_does_not_recommend_an_unconditional_retry() {
        let app = test_app("org.carnetecho.LocalContextLimitTest");
        let widgets = build_with_engine(&app, Arc::new(ContextLimitEngine));
        widgets.composer.buffer().set_text("Encore une question");
        begin_send(&widgets);
        wait_for_worker(&widgets);
        let status = widgets.status.text().to_string();
        assert!(status.contains("nouvelle conversation"));
        assert!(!status.contains("réessayer"));
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn closing_last_window_waits_for_worker_cleanup_and_releases_ui_references() {
        let app = test_app("org.carnetecho.LocalCloseTest");
        let worker_finished = Arc::new(AtomicBool::new(false));
        let widgets = build_with_engine(&app, Arc::new(SlowCancelEngine(worker_finished.clone())));
        let weak_widgets = Rc::downgrade(&widgets);
        let session = widgets.session.clone();
        widgets.composer.buffer().set_text("Message à annuler");
        begin_send(&widgets);
        let window = app.windows()[0].clone();
        glib::timeout_add_local_once(Duration::from_millis(30), move || window.close());
        app.run_with_args(&["carnet-echo-test"]);
        assert!(worker_finished.load(Ordering::Acquire));
        let state = session.borrow();
        assert!(state.closed);
        assert!(state.messages.is_empty());
        assert!(state.pending.is_none());
        drop(state);
        drop(widgets);
        while glib::MainContext::default().iteration(false) {}
        assert!(weak_widgets.upgrade().is_none());
    }
}
