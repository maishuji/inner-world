use carnet_echo::community_local::{
    ChatEngine, Message, Ollama, Role, MAX_EXCHANGES, MAX_USER_BYTES, MODEL,
};
use carnet_echo::community_memory::{ThreadId, WorldStore};
use gtk::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Duration,
};

const POLL_INTERVAL: Duration = Duration::from_millis(40);
const ROOK: &str = "rook";

struct Session {
    store: WorldStore,
    active_id: Option<ThreadId>,
    drafts: BTreeMap<ThreadId, String>,
    worker: Option<Worker>,
    generation: u64,
    closed: bool,
}

impl Session {
    fn history(&self) -> &[Message] {
        self.active_id
            .and_then(|id| self.store.threads().get(&id))
            .map_or(&[], |thread| thread.history())
    }
}

struct Worker {
    request_id: u64,
    thread_id: ThreadId,
    pending: Option<String>,
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<(u64, Result<String, String>)>,
    join: thread::JoinHandle<()>,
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
    archives: gtk::ToggleButton,
    archive_action: gtk::Button,
    delete_conversation: gtk::Button,
    block_rook: gtk::Button,
    blocked_list: gtk::Box,
    rebuilding: Cell<bool>,
    status: gtk::Label,
    session: Rc<RefCell<Session>>,
    engine: Option<Arc<dyn ChatEngine>>,
    models: gtk::ComboBoxText,
    refresh_models: gtk::Button,
    model_status: gtk::Label,
    #[cfg(test)]
    reset: gtk::Button,
    #[cfg(test)]
    _test_dir: Option<tempfile::TempDir>,
}

pub(crate) fn build(app: &gtk::Application, store: WorldStore) {
    build_window(
        app,
        store,
        None,
        #[cfg(test)]
        None,
    );
}

#[cfg(test)]
fn build_with_engine(app: &gtk::Application, engine: Arc<dyn ChatEngine>) -> Rc<Widgets> {
    let dir = tempfile::tempdir().expect("temporary Community data");
    let mut store = WorldStore::open(dir.path()).expect("open Community");
    store.create(ROOK).expect("initial test thread");
    build_window(app, store, Some(engine), Some(dir))
}

fn build_window(
    app: &gtk::Application,
    store: WorldStore,
    engine: Option<Arc<dyn ChatEngine>>,
    #[cfg(test)] test_dir: Option<tempfile::TempDir>,
) -> Rc<Widgets> {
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
    let profile_content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let block_rook = gtk::Button::with_label("Bloquer Rook");
    profile_content.append(&profile);
    profile_content.append(&block_rook);
    profile_popover.set_child(Some(&profile_content));
    details.set_popover(Some(&profile_popover));
    let heading_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    heading_bar.append(&heading);
    heading_bar.append(&details);
    layout.append(&heading_bar);

    let disclosure = gtk::Label::new(Some(
        "Persona artificielle · Échanges enregistrés sur cet appareil. Brouillons non enregistrés. Aucun accès à la Library. Seul Envoyer transmet vos messages à Ollama.",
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
    let model_status = gtk::Label::new(Some(
        "La liste des modèles n’est consultée que sur demande.",
    ));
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

    let settings = gtk::MenuButton::builder().label("Paramètres").build();
    let settings_panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
    settings_panel.append(&gtk::Label::new(Some("Personas bloquées")));
    let blocked_list = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let blocked_scroll = scroll(&blocked_list, 100);
    blocked_scroll.set_vexpand(false);
    settings_panel.append(&blocked_scroll);
    settings_panel.append(&gtk::Label::new(Some("Débogage")));
    let reset = gtk::Button::with_label("Réinitialiser le monde…");
    reset.add_css_class("destructive-action");
    settings_panel.append(&reset);
    let settings_popover = gtk::Popover::new();
    settings_popover.set_child(Some(&settings_panel));
    settings.set_popover(Some(&settings_popover));
    heading_bar.append(&settings);

    let conversation_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let conversations = gtk::ComboBoxText::new();
    conversations.update_property(&[gtk::accessible::Property::Label("Choisir une conversation")]);
    let archives = gtk::ToggleButton::with_label("Archives");
    let archive_action = gtk::Button::with_label("Archiver");
    let delete_conversation = gtk::Button::with_label("Supprimer définitivement…");
    let new_conversation = gtk::Button::with_label("Nouvelle conversation");
    conversation_bar.append(&archives);
    conversation_bar.append(&conversations);
    conversation_bar.append(&new_conversation);
    conversation_bar.append(&archive_action);
    layout.append(&conversation_bar);
    layout.append(&delete_conversation);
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
    let context_hint = gtk::Label::new(Some(&format!(
        "Ollama : {} échanges maximum par fil, avec une limite de taille. Aucun historique n’est tronqué.",
        MAX_EXCHANGES
    )));
    context_hint.set_wrap(true);
    context_hint.set_xalign(0.0);
    layout.append(&context_hint);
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
        archives: archives.clone(),
        archive_action: archive_action.clone(),
        block_rook: block_rook.clone(),
        blocked_list,
        rebuilding: Cell::new(false),
        status,
        session: Rc::new(RefCell::new(Session {
            store,
            active_id: None,
            drafts: BTreeMap::new(),
            worker: None,
            generation: 0,
            closed: false,
        })),
        engine,
        models,
        refresh_models: refresh_models.clone(),
        model_status,
        #[cfg(test)]
        reset: reset.clone(),
        #[cfg(test)]
        _test_dir: test_dir,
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
    archives.connect_toggled({
        let weak = Rc::downgrade(&widgets);
        move |_| {
            if let Some(widgets) = weak.upgrade() {
                if widgets.rebuilding.get() {
                    return;
                }
                save_draft(&widgets);
                refresh_threads(&widgets, None);
                describe_thread(&widgets);
            }
        }
    });
    archive_action.connect_clicked({
        let weak = Rc::downgrade(&widgets);
        move |_| {
            if let Some(widgets) = weak.upgrade() {
                let id = widgets.session.borrow().active_id;
                if let Some(id) = id {
                    let action = if widgets.archives.is_active() {
                        WorldAction::Restore(id)
                    } else {
                        WorldAction::Archive(id)
                    };
                    apply_action(&widgets, action);
                }
            }
        }
    });
    block_rook.connect_clicked({
        let weak = Rc::downgrade(&widgets);
        move |_| {
            if let Some(widgets) = weak.upgrade() {
                apply_action(&widgets, WorldAction::Block);
            }
        }
    });
    delete_conversation.connect_clicked({
        let weak = Rc::downgrade(&widgets);
        let window = window.downgrade();
        move |_| {
            let (Some(widgets), Some(window)) = (weak.upgrade(), window.upgrade()) else {
                return;
            };
            let id = widgets.session.borrow().active_id;
            if let Some(id) = id.filter(|_| widgets.archives.is_active()) {
                confirm(&window, &widgets, WorldAction::Delete(id),
                    "Supprimer définitivement cette conversation ?",
                    "Les échanges et le brouillon seront perdus, sans possibilité de récupération dans l’application.",
                    "Supprimer définitivement");
            }
        }
    });
    reset.connect_clicked({
        let weak = Rc::downgrade(&widgets);
        let window = window.downgrade();
        let settings_popover = settings_popover.downgrade();
        move |_| {
            if let (Some(widgets), Some(window)) = (weak.upgrade(), window.upgrade()) {
                if let Some(popover) = settings_popover.upgrade() { popover.popdown(); }
                confirm(&window, &widgets, WorldAction::Reset,
                    "Réinitialiser le monde ?",
                    "Les conversations locales, archives, blocages et brouillons seront effacés. La Library, les fichiers Markdown, la démo et les modèles Ollama ne seront pas modifiés.",
                    "Réinitialiser le monde");
            }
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
    refresh_threads(&widgets, None);
    refresh_blocked_list(&widgets);
    describe_thread(&widgets);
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
    let Some(thread_id) = state.active_id.filter(|_| can_send(&state)) else {
        return;
    };
    if state.history().len() / 2 >= MAX_EXCHANGES {
        widgets.status.set_text(&format!(
            "Limite de {MAX_EXCHANGES} échanges atteinte. Commencez une nouvelle conversation."
        ));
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
    let mut history = state.history().to_vec();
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
    let Ok(join) = spawn_result else {
        widgets
            .status
            .set_text("Impossible de démarrer la requête locale. Votre texte est conservé.");
        return;
    };
    state.drafts.remove(&thread_id);
    state.worker = Some(Worker {
        request_id,
        thread_id,
        pending: Some(text),
        cancel,
        receiver,
        join,
        _application_hold: application_hold,
    });
    drop(state);
    widgets.refresh_models.set_sensitive(false);
    render_view(widgets);
    widgets.status.set_text("Rook prépare une réponse locale…");
}

fn invalidate(state: &mut Session, preserve_draft: bool) {
    if let Some(worker) = state.worker.as_mut() {
        state.generation = state.generation.wrapping_add(1);
        worker.cancel.store(true, Ordering::Relaxed);
        if let Some(text) = worker.pending.take().filter(|_| preserve_draft) {
            state.drafts.insert(worker.thread_id, text);
        }
    }
}

fn cancel_request(widgets: &Widgets, message: &str) {
    invalidate(&mut widgets.session.borrow_mut(), true);
    render_view(widgets);
    widgets.status.set_text(message);
}

fn close_session(widgets: &Widgets) {
    let mut state = widgets.session.borrow_mut();
    state.closed = true;
    invalidate(&mut state, false);
    state.drafts.clear();
    state.active_id = None;
    drop(state);
    render_view(widgets);
}

fn can_send(state: &Session) -> bool {
    !state.closed
        && state
            .active_id
            .and_then(|id| state.store.threads().get(&id))
            .is_some_and(|thread| {
                thread.persona_id() == ROOK
                    && !thread.is_archived()
                    && !state.store.blocked_personas().contains(thread.persona_id())
            })
}

fn render_view(widgets: &Widgets) {
    let state = widgets.session.borrow();
    let pending = state.worker.as_ref().and_then(|worker| {
        (Some(worker.thread_id) == state.active_id)
            .then_some(worker.pending.as_deref())
            .flatten()
    });
    let draft = state.active_id.and_then(|id| state.drafts.get(&id));
    widgets
        .composer
        .buffer()
        .set_text(draft.map_or("", String::as_str));
    render_transcript(widgets, state.history(), pending);
    update_controls(widgets, &state);
}

fn update_controls(widgets: &Widgets, state: &Session) {
    let idle = state.worker.is_none() && !state.closed;
    let writable = idle && can_send(state);
    let archived = widgets.archives.is_active();
    widgets.composer.set_editable(writable);
    widgets.send.set_sensitive(writable);
    widgets.cancel.set_sensitive(
        !state.closed
            && state
                .worker
                .as_ref()
                .is_some_and(|worker| worker.pending.is_some()),
    );
    let can_browse = !state.closed
        && state
            .worker
            .as_ref()
            .is_none_or(|worker| worker.pending.is_none());
    widgets.conversations.set_sensitive(can_browse);
    widgets.archives.set_sensitive(can_browse);
    widgets.new_conversation.set_visible(!archived);
    widgets.new_conversation.set_sensitive(idle);
    widgets
        .archive_action
        .set_label(if archived { "Restaurer" } else { "Archiver" });
    widgets
        .archive_action
        .set_sensitive(!state.closed && state.active_id.is_some());
    widgets
        .delete_conversation
        .set_visible(archived && state.active_id.is_some());
    widgets.models.set_sensitive(idle);
}

fn save_draft(widgets: &Widgets) {
    let mut state = widgets.session.borrow_mut();
    if let Some(id) = state.active_id {
        if state
            .worker
            .as_ref()
            .is_some_and(|worker| worker.thread_id == id && worker.pending.is_some())
        {
            return;
        }
        let buffer = widgets.composer.buffer();
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        if text.is_empty() {
            state.drafts.remove(&id);
        } else {
            state.drafts.insert(id, text.to_string());
        }
    }
}

fn refresh_threads(widgets: &Widgets, preferred: Option<ThreadId>) {
    widgets.rebuilding.set(true);
    let archived = widgets.archives.is_active();
    widgets.conversations.remove_all();
    let mut state = widgets.session.borrow_mut();
    let mut first = None;
    for (&id, thread) in state.store.threads() {
        if thread.is_archived() == archived {
            first.get_or_insert(id);
            widgets
                .conversations
                .append(Some(&id.to_string()), &format!("Conversation {id}"));
        }
    }
    state.active_id = preferred
        .filter(|id| {
            state
                .store
                .threads()
                .get(id)
                .is_some_and(|thread| thread.is_archived() == archived)
        })
        .or(first);
    if let Some(id) = state.active_id {
        widgets.conversations.set_active_id(Some(&id.to_string()));
    }
    drop(state);
    widgets.rebuilding.set(false);
    render_view(widgets);
}

fn describe_thread(widgets: &Widgets) {
    let state = widgets.session.borrow();
    widgets.status.set_text(match state.active_id {
        None if widgets.archives.is_active() => "Aucune conversation archivée.",
        None => "Aucune conversation active. Créez une nouvelle conversation.",
        Some(_) if widgets.archives.is_active() => "Conversation archivée, en lecture seule.",
        Some(_) if !can_send(&state) => {
            "Conversation en lecture seule. Consultez les personas bloquées dans Paramètres."
        }
        Some(_) => "Conversation locale. Aucun envoi automatique.",
    });
}

fn create_conversation(widgets: &Widgets) {
    let result = {
        let mut state = widgets.session.borrow_mut();
        if state.closed || state.worker.is_some() {
            return;
        }
        state.store.create(ROOK)
    };
    match result {
        Ok(id) => {
            save_draft(widgets);
            refresh_threads(widgets, Some(id));
            describe_thread(widgets);
        }
        Err(error) => save_error(widgets, &error),
    }
}

fn switch_conversation(widgets: &Widgets, id: ThreadId) {
    if widgets.rebuilding.get() {
        return;
    }
    {
        let state = widgets.session.borrow();
        if state.active_id == Some(id)
            || state.closed
            || state
                .worker
                .as_ref()
                .is_some_and(|worker| worker.pending.is_some())
            || state
                .store
                .threads()
                .get(&id)
                .is_none_or(|thread| thread.is_archived() != widgets.archives.is_active())
        {
            return;
        }
    }
    save_draft(widgets);
    widgets.session.borrow_mut().active_id = Some(id);
    render_view(widgets);
    describe_thread(widgets);
}

#[derive(Clone)]
enum WorldAction {
    Archive(ThreadId),
    Restore(ThreadId),
    Delete(ThreadId),
    Block,
    Unblock(String),
    Reset,
}

fn save_error(widgets: &Widgets, error: &std::io::Error) {
    widgets.status.set_text(&format!(
        "Échec de l’enregistrement local : {error}. Rien n’a été modifié."
    ));
}

fn apply_action(widgets: &Rc<Widgets>, action: WorldAction) {
    let (result, previous, affected) = {
        let mut state = widgets.session.borrow_mut();
        if state.closed {
            return;
        }
        let affected = state.worker.as_ref().is_some_and(|worker| match &action {
            WorldAction::Archive(id) => *id == worker.thread_id,
            WorldAction::Block => state
                .store
                .threads()
                .get(&worker.thread_id)
                .is_some_and(|thread| thread.persona_id() == ROOK),
            WorldAction::Reset => true,
            _ => false,
        });
        let result = match &action {
            WorldAction::Archive(id) => state.store.archive(*id),
            WorldAction::Restore(id) => state.store.restore(*id),
            WorldAction::Delete(id) => state.store.delete_archived(*id),
            WorldAction::Block => state.store.block(ROOK),
            WorldAction::Unblock(persona) => state.store.unblock(persona),
            WorldAction::Reset => state.store.reset(),
        };
        (result, state.active_id, affected)
    };
    if let Err(error) = result {
        save_error(widgets, &error);
        return;
    }
    if !matches!(action, WorldAction::Reset) {
        save_draft(widgets);
    }
    {
        let mut state = widgets.session.borrow_mut();
        if affected {
            invalidate(&mut state, !matches!(action, WorldAction::Reset));
        }
        match &action {
            WorldAction::Delete(id) => {
                state.drafts.remove(id);
            }
            WorldAction::Reset => state.drafts.clear(),
            _ => (),
        }
    }
    let preferred = match action {
        WorldAction::Restore(id) => {
            show_active_threads(widgets);
            Some(id)
        }
        WorldAction::Reset => {
            show_active_threads(widgets);
            None
        }
        _ => previous,
    };
    refresh_threads(widgets, preferred);
    refresh_blocked_list(widgets);
    widgets.status.set_text(match action {
        WorldAction::Archive(_) => "Conversation archivée.",
        WorldAction::Restore(_) if !can_send(&widgets.session.borrow()) => {
            "Conversation restaurée en lecture seule : persona bloquée ou indisponible."
        }
        WorldAction::Restore(_) => "Conversation restaurée.",
        WorldAction::Delete(_) => "Conversation supprimée définitivement.",
        WorldAction::Block => "Rook est bloqué dans toutes ses conversations.",
        WorldAction::Unblock(_) => "Persona débloquée. Aucun envoi automatique.",
        WorldAction::Reset => "Le monde local a été réinitialisé.",
    });
}

fn show_active_threads(widgets: &Widgets) {
    widgets.rebuilding.set(true);
    widgets.archives.set_active(false);
    widgets.rebuilding.set(false);
}

fn refresh_blocked_list(widgets: &Rc<Widgets>) {
    clear_transcript(&widgets.blocked_list);
    let state = widgets.session.borrow();
    let blocked = state.store.blocked_personas();
    widgets.block_rook.set_sensitive(!blocked.contains(ROOK));
    widgets.block_rook.set_label(if blocked.contains(ROOK) {
        "Rook est bloqué"
    } else {
        "Bloquer Rook"
    });
    if blocked.is_empty() {
        widgets
            .blocked_list
            .append(&gtk::Label::new(Some("Aucune")));
    }
    for persona in blocked {
        let name = if persona == ROOK { "Rook" } else { persona };
        let button = gtk::Button::with_label(&format!("Débloquer {name}"));
        let persona = persona.clone();
        let weak = Rc::downgrade(widgets);
        button.connect_clicked(move |_| {
            if let Some(widgets) = weak.upgrade() {
                apply_action(&widgets, WorldAction::Unblock(persona.clone()));
            }
        });
        widgets.blocked_list.append(&button);
    }
}

fn confirm(
    window: &gtk::ApplicationWindow,
    widgets: &Rc<Widgets>,
    action: WorldAction,
    title: &str,
    detail: &str,
    accept: &str,
) {
    let dialog = gtk::MessageDialog::builder()
        .application(&widgets.app)
        .transient_for(window)
        .destroy_with_parent(true)
        .modal(true)
        .text(title)
        .secondary_text(detail)
        .build();
    dialog.add_button("Annuler", gtk::ResponseType::Cancel);
    dialog
        .add_button(accept, gtk::ResponseType::Accept)
        .add_css_class("destructive-action");
    dialog.set_default_response(gtk::ResponseType::Cancel);
    let weak = Rc::downgrade(widgets);
    dialog.connect_response(move |dialog, response| {
        dialog.close();
        if response == gtk::ResponseType::Accept {
            if let Some(widgets) = weak.upgrade() {
                apply_action(&widgets, action.clone());
            }
        }
    });
    dialog.present();
}

fn poll_worker(widgets: &Widgets) -> glib::ControlFlow {
    let mut state = widgets.session.borrow_mut();
    let Some(worker) = state.worker.as_ref() else {
        return if state.closed {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        };
    };
    if !worker.join.is_finished() {
        return glib::ControlFlow::Continue;
    }
    let result = match worker.receiver.try_recv() {
        Ok((id, result)) if id == worker.request_id => result,
        Ok(_) => Err("Résultat local devenu obsolète.".into()),
        Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
        Err(mpsc::TryRecvError::Disconnected) => Err("La requête locale s’est interrompue.".into()),
    };
    let Some(worker) = state.worker.take() else {
        return glib::ControlFlow::Continue;
    };
    let _ = worker.join.join();
    if state.closed {
        return glib::ControlFlow::Break;
    }
    let current =
        worker.request_id == state.generation && Some(worker.thread_id) == state.active_id;
    if let Some(text) = worker.pending.filter(|_| current) {
        match result {
            Ok(reply) => match state.store.commit_pair(worker.thread_id, &text, &reply) {
                Ok(()) => widgets.status.set_text("Réponse locale enregistrée."),
                Err(error) => {
                    state.drafts.insert(worker.thread_id, text);
                    save_error(widgets, &error);
                }
            },
            Err(error) => {
                state.drafts.insert(worker.thread_id, text);
                widgets.status.set_text(&format!("Impossible d’obtenir une réponse locale : {error} Votre texte est conservé ; corrigez le problème ou commencez une nouvelle conversation."));
            }
        }
        drop(state);
        render_view(widgets);
    } else {
        update_controls(widgets, &state);
    }
    widgets.refresh_models.set_sensitive(true);
    glib::ControlFlow::Continue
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
            let id = state.active_id.unwrap();
            state
                .store
                .commit_pair(id, "Premier sujet", &"Un long paragraphe.\n\n".repeat(80))
                .unwrap();
        }
        render_view(&widgets);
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

    fn close_and_release(app: &gtk::Application, widgets: Rc<Widgets>) {
        app.windows()[0].close();
        let weak = Rc::downgrade(&widgets);
        drop(widgets);
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while weak.upgrade().is_some() && std::time::Instant::now() < deadline {
            while glib::MainContext::default().iteration(false) {}
            thread::sleep(Duration::from_millis(5));
        }
        assert!(weak.upgrade().is_none());
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn restart_preserves_threads_archive_and_block_then_delete_and_reset() {
        let app = test_app("org.carnetecho.LocalRestartTest");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let library = path.join("library-sentinel");
        let demo = path.join("demo-sentinel");
        std::fs::write(&library, b"library").unwrap();
        std::fs::write(&demo, b"demo").unwrap();
        let open = || {
            build_window(
                &app,
                WorldStore::open(path).unwrap(),
                Some(Arc::new(FakeEngine)),
                None,
            )
        };
        let widgets = open();
        assert!(!widgets.send.is_sensitive());
        widgets.new_conversation.emit_clicked();
        widgets.composer.buffer().set_text("Premier échange");
        widgets.send.emit_clicked();
        wait_for_worker(&widgets);
        widgets.new_conversation.emit_clicked();
        widgets.composer.buffer().set_text("Second échange");
        widgets.send.emit_clicked();
        wait_for_worker(&widgets);
        widgets.composer.buffer().set_text("Brouillon de session");
        widgets.archive_action.emit_clicked();
        widgets.block_rook.emit_clicked();
        close_and_release(&app, widgets);

        let widgets = open();
        assert!(transcript_text(&widgets.transcript).contains("Premier échange"));
        assert!(!widgets.composer.is_editable());
        widgets.archives.set_active(true);
        assert!(transcript_text(&widgets.transcript).contains("Second échange"));
        assert_eq!(widgets.composer.buffer().char_count(), 0);
        widgets.archive_action.emit_clicked();
        assert!(!widgets.archives.is_active());
        assert!(!widgets.composer.is_editable());
        let unblock = widgets
            .blocked_list
            .first_child()
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(unblock.label().as_deref(), Some("Débloquer Rook"));
        unblock.emit_clicked();
        assert!(widgets.composer.is_editable());
        widgets.archive_action.emit_clicked();
        widgets.archives.set_active(true);
        widgets.delete_conversation.emit_clicked();
        let dialog = app
            .windows()
            .into_iter()
            .find_map(|window| window.downcast::<gtk::MessageDialog>().ok())
            .unwrap();
        assert_eq!(
            dialog.default_widget(),
            dialog.widget_for_response(gtk::ResponseType::Cancel)
        );
        dialog.response(gtk::ResponseType::Cancel);
        drop(dialog);
        assert!(widgets.session.borrow().store.threads().contains_key(&2));
        widgets.delete_conversation.emit_clicked();
        let dialog = app
            .windows()
            .into_iter()
            .find_map(|window| window.downcast::<gtk::MessageDialog>().ok())
            .unwrap();
        dialog.response(gtk::ResponseType::Accept);
        drop(dialog);
        close_and_release(&app, widgets);

        let widgets = open();
        assert_eq!(widgets.session.borrow().store.threads().len(), 1);
        assert!(transcript_text(&widgets.transcript).contains("Premier échange"));
        widgets.reset.emit_clicked();
        let dialog = app
            .windows()
            .into_iter()
            .find_map(|window| window.downcast::<gtk::MessageDialog>().ok())
            .unwrap();
        assert_eq!(
            dialog.default_widget(),
            dialog.widget_for_response(gtk::ResponseType::Cancel)
        );
        dialog.response(gtk::ResponseType::Accept);
        drop(dialog);
        close_and_release(&app, widgets);
        assert!(WorldStore::open(path).unwrap().threads().is_empty());
        assert_eq!(std::fs::read(library).unwrap(), b"library");
        assert_eq!(std::fs::read(demo).unwrap(), b"demo");
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn delayed_reply_stays_invalid_after_restore_and_unblock() {
        let app = test_app("org.carnetecho.LocalInvalidationTest");
        for action in [WorldAction::Archive(1), WorldAction::Block] {
            let release = Arc::new(AtomicBool::new(false));
            let widgets = build_with_engine(&app, Arc::new(GatedEngine(release.clone())));
            widgets.composer.buffer().set_text("Message retardé");
            begin_send(&widgets);
            apply_action(&widgets, action.clone());
            match action {
                WorldAction::Archive(id) => {
                    widgets.archives.set_active(true);
                    widgets.archive_action.emit_clicked();
                    assert_eq!(widgets.session.borrow().active_id, Some(id));
                }
                WorldAction::Block => apply_action(&widgets, WorldAction::Unblock(ROOK.into())),
                _ => (),
            }
            assert!(widgets
                .session
                .borrow()
                .worker
                .as_ref()
                .unwrap()
                .cancel
                .load(Ordering::Relaxed));
            release.store(true, Ordering::Release);
            wait_for_worker(&widgets);
            let state = widgets.session.borrow();
            assert!(state.history().is_empty());
            assert_eq!(
                state.drafts.get(&1).map(String::as_str),
                Some("Message retardé")
            );
            assert!(widgets.composer.is_editable());
            drop(state);
            assert!(transcript_text(&widgets.transcript).is_empty());
            close_and_release(&app, widgets);
        }
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn confirmed_reset_discards_pending_reply_and_reopens_empty() {
        let app = test_app("org.carnetecho.LocalPendingResetTest");
        let dir = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(dir.path()).unwrap();
        let active = store.create(ROOK).unwrap();
        store
            .commit_pair(active, "Un échange", "Une réponse")
            .unwrap();
        let archived = store.create(ROOK).unwrap();
        store.archive(archived).unwrap();
        store.block("other-persona").unwrap();
        let release = Arc::new(AtomicBool::new(false));
        let widgets = build_window(
            &app,
            store,
            Some(Arc::new(GatedEngine(release.clone()))),
            None,
        );
        widgets.composer.buffer().set_text("Message retardé");
        begin_send(&widgets);

        let prompt = || {
            widgets.reset.emit_clicked();
            app.windows()
                .into_iter()
                .find_map(|window| window.downcast::<gtk::MessageDialog>().ok())
                .unwrap()
        };
        let dialog = prompt();
        assert_eq!(
            dialog.default_widget(),
            dialog.widget_for_response(gtk::ResponseType::Cancel)
        );
        dialog.response(gtk::ResponseType::Cancel);
        drop(dialog);
        {
            let state = widgets.session.borrow();
            assert_eq!(state.store.threads().len(), 2);
            let worker = state.worker.as_ref().unwrap();
            assert!(!worker.cancel.load(Ordering::Relaxed));
            assert_eq!(worker.pending.as_deref(), Some("Message retardé"));
        }
        let dialog = prompt();
        dialog.response(gtk::ResponseType::Accept);
        drop(dialog);
        {
            let state = widgets.session.borrow();
            assert!(state
                .worker
                .as_ref()
                .unwrap()
                .cancel
                .load(Ordering::Relaxed));
            assert!(state.drafts.is_empty());
        }
        release.store(true, Ordering::Release);
        wait_for_worker(&widgets);
        assert!(transcript_text(&widgets.transcript).is_empty());
        close_and_release(&app, widgets);

        let reopened = build_window(
            &app,
            WorldStore::open(dir.path()).unwrap(),
            Some(Arc::new(FakeEngine)),
            None,
        );
        assert!(reopened.session.borrow().store.threads().is_empty());
        assert!(reopened
            .session
            .borrow()
            .store
            .blocked_personas()
            .is_empty());
        assert!(reopened.session.borrow().drafts.is_empty());
        assert!(transcript_text(&reopened.transcript).is_empty());
        assert!(!reopened.send.is_sensitive());
        close_and_release(&app, reopened);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn failed_save_preserves_selection_history_draft_and_pending_request() {
        let app = test_app("org.carnetecho.LocalWriteFailureTest");
        let release = Arc::new(AtomicBool::new(true));
        let widgets = build_with_engine(&app, Arc::new(GatedEngine(release.clone())));
        widgets.composer.buffer().set_text("Échange enregistré");
        begin_send(&widgets);
        wait_for_worker(&widgets);
        let prior = transcript_text(&widgets.transcript);
        let snapshot = widgets
            ._test_dir
            .as_ref()
            .unwrap()
            .path()
            .join("community/world.json");
        let backup = snapshot.with_extension("test-backup");
        std::fs::rename(&snapshot, &backup).unwrap();
        std::fs::create_dir(&snapshot).unwrap(); // Force atomic replacement to fail even as root.
        release.store(false, Ordering::Release);
        widgets
            .composer
            .buffer()
            .set_text("Brouillon non enregistré");
        begin_send(&widgets);
        apply_action(&widgets, WorldAction::Archive(1));
        {
            let state = widgets.session.borrow();
            assert!(!state.store.threads()[&1].is_archived());
            assert!(!state
                .worker
                .as_ref()
                .unwrap()
                .cancel
                .load(Ordering::Relaxed));
        }
        release.store(true, Ordering::Release);
        wait_for_worker(&widgets);
        assert_eq!(widgets.session.borrow().active_id, Some(1));
        assert_eq!(transcript_text(&widgets.transcript), prior);
        let draft = widgets.composer.buffer();
        assert_eq!(
            draft.text(&draft.start_iter(), &draft.end_iter(), false),
            "Brouillon non enregistré"
        );
        assert!(widgets.status.text().contains("Échec de l’enregistrement"));
        std::fs::remove_dir(&snapshot).unwrap();
        std::fs::rename(&backup, &snapshot).unwrap();
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn explicit_send_displays_pending_turn_then_one_completed_pair() {
        let app = test_app("org.carnetecho.LocalSendTest");
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        widgets.composer.buffer().set_text("Mon rituel du matin");
        begin_send(&widgets);
        assert!(widgets.session.borrow().history().is_empty());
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
        assert_eq!(state.history().len(), 2);
        assert_eq!(state.history()[0].content, "Mon rituel du matin");
        assert_eq!(state.history()[1].content, "Réponse à Mon rituel du matin");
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
        assert!(!widgets.delete_conversation.is_visible());
        assert!(widgets.archive_action.is_sensitive());
        switch_conversation(&widgets, 1);
        create_conversation(&widgets);
        assert_eq!(widgets.session.borrow().active_id, Some(2));
        assert_eq!(widgets.session.borrow().store.threads().len(), 2);
        cancel_request(&widgets, "Annulée");
        wait_for_worker(&widgets);
        assert!(widgets.conversations.is_sensitive());
        assert!(widgets.transcript.first_child().is_none());
        assert!(widgets.session.borrow().worker.is_none());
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
            widgets.session.borrow().history()[1].content,
            "1 message(s) dans ce fil"
        );
        assert!(!transcript_text(&widgets.transcript).contains("Premier sujet"));
        composer.set_text("Brouillon du second fil");
        assert!(widgets.conversations.set_active_id(Some("1")));
        assert!(transcript_text(&widgets.transcript).contains("Premier sujet"));
        assert_eq!(
            composer.text(&composer.start_iter(), &composer.end_iter(), false),
            "Brouillon du premier fil"
        );
        assert!(widgets.conversations.set_active_id(Some("2")));
        assert_eq!(
            composer.text(&composer.start_iter(), &composer.end_iter(), false),
            "Brouillon du second fil"
        );
        widgets.archive_action.emit_clicked();
        assert_eq!(widgets.conversations.active_id().as_deref(), Some("1"));
        widgets.archives.set_active(true);
        assert_eq!(widgets.conversations.active_id().as_deref(), Some("2"));
        apply_action(&widgets, WorldAction::Delete(2));
        assert!(widgets.conversations.active_id().is_none());
        widgets.archives.set_active(false);
        assert!(transcript_text(&widgets.transcript).contains("Premier sujet"));
        assert_eq!(
            composer.text(&composer.start_iter(), &composer.end_iter(), false),
            "Brouillon du premier fil"
        );
        app.windows()[0].close();
        assert!(widgets.session.borrow().drafts.is_empty());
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
        wait_for_worker(&widgets);
        assert!(widgets.send.is_sensitive());
        assert!(widgets.session.borrow().history().is_empty());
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
        assert!(widgets.session.borrow().history().is_empty());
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
        assert_eq!(widgets.session.borrow().history().len(), 2);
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
    fn full_engine_context_keeps_all_exchanges_and_the_unsent_draft() {
        let app = test_app("org.carnetecho.LocalFullContextTest");
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        for _ in 0..MAX_EXCHANGES {
            widgets
                .session
                .borrow_mut()
                .store
                .commit_pair(1, "Question", "Réponse")
                .unwrap();
        }
        render_view(&widgets);
        let prior = transcript_text(&widgets.transcript);
        let buffer = widgets.composer.buffer();
        buffer.set_text("Ne pas tronquer");
        widgets.send.emit_clicked();
        assert!(widgets.session.borrow().worker.is_none());
        assert_eq!(widgets.session.borrow().history().len(), MAX_EXCHANGES * 2);
        assert_eq!(transcript_text(&widgets.transcript), prior);
        assert_eq!(
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
            "Ne pas tronquer"
        );
        assert!(widgets
            .status
            .text()
            .contains(&format!("{MAX_EXCHANGES} échanges")));
        close_and_release(&app, widgets);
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
        assert!(state.history().is_empty());
        assert!(state.worker.is_none());
        drop(state);
        drop(widgets);
        while glib::MainContext::default().iteration(false) {}
        assert!(weak_widgets.upgrade().is_none());
    }
}
