use carnet_echo::codex::CodexTurn;
mod appearance;
mod model_picker;
mod search_settings;
mod search_ui;
use carnet_echo::community_local::search_mode::{self, SearchMode};

use carnet_echo::community_local::routing::{Route, Routes};
use model_picker::Picker;

use appearance::Appearance;
use carnet_echo::community_local::{
    continue_answer, prepare_reply_with_limit, ChatEngine, ContextReply, Message, Ollama, Persona,
    ReplyLimit, Role, SelectedOllama, MAX_USER_BYTES, MIN_CONTINUATION_BYTES, MODEL,
};
use carnet_echo::community_memory::{
    ThreadId, WorldStore, MAX_ASSISTANT_BYTES, MAX_PAIRS_PER_THREAD,
};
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
#[cfg(test)]
const ROOK: &str = "rook";

struct Session {
    store: WorldStore,
    routes: Routes,
    active_id: Option<ThreadId>,
    drafts: BTreeMap<ThreadId, String>,
    worker: Option<Worker>,
    generation: u64,
    closed: bool,
}

impl Session {
    fn persona(&self) -> Option<Persona> {
        let thread = self.store.threads().get(&self.active_id?)?;
        Persona::from_id(thread.persona_id())
    }

    fn history(&self) -> &[Message] {
        self.active_id
            .and_then(|id| self.store.threads().get(&id))
            .map_or(&[], |thread| thread.history())
    }
}

#[derive(Debug)]
enum Pending {
    Send(String),
    Web(String),
    Continue(String),
}

enum SearchProgress {
    Searching,
    Sources(Vec<String>),
}
struct Worker {
    original: Option<String>,
    progress: mpsc::Receiver<SearchProgress>,
    sources: Vec<String>,
    request_id: u64,
    thread_id: ThreadId,
    pending: Option<Pending>,
    cancel: Arc<AtomicBool>,
    compacting: Arc<AtomicBool>,
    receiver: mpsc::Receiver<(u64, Result<ContextReply, String>)>,
    join: thread::JoinHandle<()>,
    _application_hold: gtk::gio::ApplicationHoldGuard,
}

struct Widgets {
    app: gtk::Application,
    transcript: gtk::Box,
    transcript_scroll: gtk::ScrolledWindow,
    appearance: Appearance,
    composer: gtk::TextView,
    send: gtk::Button,
    web: gtk::Button,
    web_notice: gtk::Label,
    search_port: Cell<Option<u16>>,
    search_mode: Cell<SearchMode>,
    search_invalid: Cell<bool>,
    search: search_ui::Panel,
    probe: search_settings::Probe,
    links: gtk::Label,
    continue_button: gtk::Button,
    reply_limit: gtk::DropDown,
    cancel: gtk::Button,
    new_conversation: gtk::Button,
    conversations: gtk::ComboBoxText,
    archives: gtk::ToggleButton,
    archive_action: gtk::Button,
    delete_conversation: gtk::Button,
    heading: gtk::Label,
    details: gtk::MenuButton,
    profile: gtk::Label,
    block_persona: gtk::Button,
    blocked_list: gtk::Box,
    rebuilding: Cell<bool>,
    status: gtk::Label,
    memory: gtk::MenuButton,
    summary_text: gtk::Label,
    session: Rc<RefCell<Session>>,
    engine: Option<Arc<dyn ChatEngine>>,
    selection_epoch: Cell<u64>,
    picker: Picker,
    models: gtk::ListBox,
    model_scroll: gtk::ScrolledWindow,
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
        .title("Carnet Echo — Communauté")
        .default_width(720)
        .default_height(700)
        .build();
    let layout = gtk::Box::new(gtk::Orientation::Vertical, 6);

    layout.set_margin_top(10);
    layout.set_margin_bottom(10);
    layout.set_margin_start(18);
    layout.set_margin_end(18);

    let heading = gtk::Label::new(None);
    heading.set_xalign(0.0);
    heading.add_css_class("title-2");
    let details = gtk::MenuButton::builder()
        .icon_name("help-about-symbolic")
        .build();
    let profile = gtk::Label::new(None);
    profile.set_wrap(true);
    profile.set_max_width_chars(38);
    profile.set_xalign(0.0);
    let profile_popover = gtk::Popover::new();
    let profile_content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let block_persona = gtk::Button::new();
    profile_content.append(&profile);
    profile_content.append(&block_persona);
    profile_popover.set_child(Some(&profile_content));
    details.set_popover(Some(&profile_popover));
    let heading_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    heading_bar.append(&heading);
    heading_bar.append(&details);
    layout.append(&heading_bar);

    let disclosure = gtk::Label::new(Some(
        "Persona artificielle · Échanges enregistrés sur cet appareil. Brouillons non enregistrés. Aucun accès à la Library. Ollama : traitement local. Luna : message et jusqu’à trois échanges récents, même locaux, envoyés à OpenAI via Internet · quota ChatGPT.",
    ));
    disclosure.add_css_class("caption");
    disclosure.set_wrap(true);
    disclosure.set_xalign(0.0);
    layout.append(&disclosure);
    let model_panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
    model_panel.add_css_class("iw-model-panel");
    model_panel.set_visible(false);
    let models = gtk::ListBox::new();
    models.set_selection_mode(gtk::SelectionMode::Single);
    models.update_property(&[gtk::accessible::Property::Label("Modèles de conversation")]);
    let model_scroll = gtk::ScrolledWindow::builder()
        .child(&models)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .overlay_scrolling(false)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .build();
    model_scroll.add_css_class("iw-model-list");
    model_panel.append(&model_scroll);
    let model_status = gtk::Label::new(Some(
        "La liste des modèles n’est consultée que sur demande.",
    ));
    model_status.set_xalign(0.0);
    model_status.set_wrap(true);
    model_status.connect_label_notify(|label| label.set_visible(!label.text().is_empty()));
    model_panel.append(&model_status);
    let offline_note = gtk::Label::new(Some(
        "Hors ligne : désactivez le cloud dans le serveur Ollama.",
    ));
    offline_note.set_wrap(true);
    offline_note.set_xalign(0.0);
    model_panel.append(&offline_note);
    let model_actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    model_actions.set_halign(gtk::Align::End);
    let refresh_models = gtk::Button::with_label("Actualiser les modèles");
    let close_models = gtk::Button::with_label("Fermer");
    model_actions.append(&refresh_models);
    model_actions.append(&close_models);
    model_panel.append(&model_actions);
    let model_view = gtk::ScrolledWindow::builder()
        .child(&model_panel)
        .visible(false)
        .overlay_scrolling(false)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(360)
        .build();
    layout.append(&model_view);

    let model_menu = gtk::ToggleButton::new();
    model_menu.set_hexpand(true);
    model_menu.set_halign(gtk::Align::End);
    let model_label = gtk::Label::new(None);
    model_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    model_label.set_max_width_chars(28);
    model_menu.set_child(Some(&model_label));
    heading_bar.append(&model_menu);
    let picker = Picker::new(&model_panel, &model_scroll, &model_menu, model_label);
    let routes = Routes::load(&store);
    replace_models(&models, &routes.initial_models(), Some(MODEL));

    let transcript = gtk::Box::new(gtk::Orientation::Vertical, 10);
    transcript.add_css_class("iw-transcript");
    transcript.update_property(&[gtk::accessible::Property::Label(
        "Transcription de la conversation",
    )]);
    // The transcript takes the remaining height; the composer stays in the window.
    let transcript_scroll = scroll(&transcript, 80);
    model_menu.connect_toggled({
        let close = close_models.downgrade();
        let models = models.downgrade();
        move |menu| {
            let open = menu.is_active();
            model_view.set_visible(open);
            model_panel.set_visible(open);
            if open {
                let focused_selection = models
                    .upgrade()
                    .and_then(|list| list.selected_row())
                    .is_some_and(|row| row.grab_focus());
                if !focused_selection {
                    if let Some(close) = close.upgrade() {
                        close.grab_focus();
                    }
                }
            } else {
                menu.grab_focus();
            }
        }
    });
    close_models.connect_clicked({
        let menu = model_menu.downgrade();
        move |_| {
            if let Some(menu) = menu.upgrade() {
                menu.set_active(false);
            }
        }
    });
    let model_keys = gtk::EventControllerKey::new();
    model_keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape && model_menu.is_active() {
            model_menu.set_active(false);
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    layout.add_controller(model_keys);

    let settings = gtk::MenuButton::builder()
        .icon_name("emblem-system-symbolic")
        .tooltip_text("Paramètres")
        .build();
    settings.update_property(&[gtk::accessible::Property::Label("Paramètres")]);
    let settings_panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
    crate::text_zoom::install(&window, &layout, &settings_panel);
    let limit_label = "Longueur maximale des réponses";
    settings_panel.append(&gtk::Label::new(Some(limit_label)));
    let reply_limit = gtk::DropDown::from_strings(&[
        "Courte · 512 tokens",
        "Normale · 1 024 tokens",
        "Détaillée · 2 048 tokens",
        "Étendue · 4 096 tokens",
    ]);
    reply_limit.set_selected(2);
    reply_limit.update_property(&[gtk::accessible::Property::Label(limit_label)]);
    reply_limit.set_tooltip_text(Some(
        "Par génération. Une réponse plus longue laisse moins de place à l’historique.",
    ));
    settings_panel.append(&reply_limit);
    settings_panel.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    settings_panel.append(&gtk::Label::new(Some("Personas bloquées")));
    let blocked_list = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let blocked_scroll = scroll(&blocked_list, 100);
    blocked_scroll.set_vexpand(false);
    settings_panel.append(&blocked_scroll);
    settings_panel.append(&gtk::Label::new(Some("Débogage")));
    let reset = gtk::Button::with_label("Réinitialiser le monde…");
    reset.add_css_class("destructive-action");
    settings_panel.append(&reset);
    let settings_popover = appearance::settings_popover(&window, &settings);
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
    transcript_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
    transcript_scroll.set_overlay_scrolling(false);
    layout.append(&transcript_scroll);

    let composer_label = gtk::Label::new(Some("Votre message"));
    composer_label.set_xalign(0.0);
    composer_label.set_hexpand(true);
    let composer_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    composer_bar.append(&composer_label);
    let summary_text = gtk::Label::builder()
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .xalign(0.0)
        .yalign(0.0)
        .build();
    let summary_scroll = gtk::ScrolledWindow::builder()
        .min_content_width(330)
        .min_content_height(220)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&summary_text)
        .build();
    let memory = gtk::MenuButton::builder()
        .label("Mémoire du fil")
        .popover(&gtk::Popover::builder().child(&summary_scroll).build())
        .build();
    composer_bar.append(&memory);
    composer_bar.append(&read_more_button(&transcript_scroll.vadjustment()));
    layout.append(&composer_bar);
    let composer = gtk::TextView::new();
    composer.add_css_class("iw-conversation");
    composer.set_wrap_mode(gtk::WrapMode::WordChar);
    composer.set_accepts_tab(false);
    composer.update_property(&[gtk::accessible::Property::Label("Composer un message")]);
    let composer_scroll = scroll(&composer, 80);
    composer_scroll.set_vexpand(false);
    layout.append(&composer_scroll);
    let enter_to_send = gtk::CheckButton::with_label("Envoyer avec Entrée");
    enter_to_send.set_active(true);
    enter_to_send.set_tooltip_text(Some("Maj + Entrée : retour à la ligne"));
    layout.append(&enter_to_send);

    let status = gtk::Label::builder()
        .accessible_role(gtk::AccessibleRole::Status)
        .label("Votre message n’a pas été envoyé.")
        .build();
    status.set_wrap(true);
    status.set_xalign(0.0);
    layout.append(&status);
    let web_notice = gtk::Label::builder().wrap(true).xalign(0.0).build();
    web_notice.add_css_class("caption");
    layout.append(&web_notice);
    web_notice.set_tooltip_text(Some("SearXNG est un métamoteur local : il transmet la question aux moteurs de recherche externes. Ce n’est ni le modèle ni la persona."));
    let search = search_ui::Panel::new();
    layout.append(&search.root);
    let links = gtk::Label::builder()
        .visible(false)
        .selectable(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build();
    layout.append(&links);
    let port = std::env::var_os("CARNET_ECHO_SEARXNG_PORT");
    let parsed = port
        .as_ref()
        .and_then(|v| v.to_str()?.parse::<u16>().ok())
        .filter(|p| *p != 0);
    let mode = search_mode::load(&store);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let send = gtk::Button::with_label("Envoyer");
    send.add_css_class("suggested-action");

    let cancel = gtk::Button::with_label("Annuler");
    cancel.update_property(&[gtk::accessible::Property::Label(
        "Annuler la génération en cours",
    )]);
    cancel.set_sensitive(false);
    let quit = gtk::Button::with_label("Quitter");
    quit.update_property(&[gtk::accessible::Property::Label("Quitter Carnet Echo")]);
    let web = gtk::Button::with_label("Rechercher sur le Web");
    web.set_tooltip_text(Some("Question publique sans historique (1 024 octets maximum). Les extraits sont transmis au modèle choisi."));
    actions.append(&send);
    actions.append(&web);
    actions.append(&cancel);
    actions.append(&quit);
    layout.append(&actions);
    window.set_child(Some(&layout));
    let appearance = Appearance::install(&window, &transcript, &settings_popover, &settings_panel);

    let widgets = Rc::new(Widgets {
        appearance,
        app: app.clone(),
        transcript,
        transcript_scroll,
        composer: composer.clone(),
        send: send.clone(),
        web: web.clone(),
        web_notice,
        search_port: Cell::new(parsed),
        search_invalid: Cell::new(port.is_some() && parsed.is_none()),
        search_mode: Cell::new(mode.as_ref().copied().unwrap_or(SearchMode::Off)),
        search,
        probe: search_settings::Probe::default(),
        links,
        continue_button: gtk::Button::with_label("Continuer la réponse"),
        reply_limit,
        cancel: cancel.clone(),
        new_conversation: new_conversation.clone(),
        conversations: conversations.clone(),
        delete_conversation: delete_conversation.clone(),
        archives: archives.clone(),
        archive_action: archive_action.clone(),
        heading,
        details,
        profile,
        block_persona: block_persona.clone(),
        blocked_list,
        rebuilding: Cell::new(false),
        status,
        memory,
        summary_text,
        session: Rc::new(RefCell::new(Session {
            store,
            routes,
            active_id: None,
            drafts: BTreeMap::new(),
            worker: None,
            generation: 0,
            closed: false,
        })),
        engine,
        selection_epoch: Cell::new(0),
        picker,
        models,
        model_scroll,
        refresh_models: refresh_models.clone(),
        model_status,
        #[cfg(test)]
        reset: reset.clone(),
        #[cfg(test)]
        _test_dir: test_dir,
    });
    Picker::connect(&widgets);
    search_settings::connect(&widgets, &settings_panel);
    search_ui::connect(&widgets);
    let links = widgets.links.clone();
    composer.buffer().connect_changed(move |_| {
        links.set_visible(false);
        links.set_text("");
    });
    refresh_models.connect_clicked({
        let weak = Rc::downgrade(&widgets);
        move |_| {
            if let Some(widgets) = weak.upgrade() {
                refresh_model_list(&widgets);
            }
        }
    });
    widgets.continue_button.set_halign(gtk::Align::Start);
    widgets.continue_button.connect_clicked({
        let weak = Rc::downgrade(&widgets);
        move |_| {
            if let Some(widgets) = weak.upgrade() {
                begin_continuation(&widgets);
            }
        }
    });
    web.connect_clicked({
        let weak = Rc::downgrade(&widgets);
        move |_| {
            if let Some(w) = weak.upgrade() {
                search_ui::web(&w);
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
        let window = window.downgrade();
        move |_| {
            if let (Some(widgets), Some(window)) = (widgets.upgrade(), window.upgrade()) {
                choose_persona(&window, &widgets);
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
    block_persona.connect_clicked({
        let weak = Rc::downgrade(&widgets);
        move |_| {
            if let Some(widgets) = weak.upgrade() {
                let persona = widgets.session.borrow().persona();
                if let Some(persona) = persona {
                    widgets.details.popdown();
                    apply_action(&widgets, WorldAction::Block(persona));
                }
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
    Appearance::connect(&window, &widgets);
    refresh_threads(&widgets, None);
    refresh_blocked_list(&widgets);
    describe_thread(&widgets);
    if let Err(error) = mode {
        widgets.status.set_text(&format!("{error} Web désactivé. Faites vérifier le fichier search.json avant de réactiver la recherche."));
    }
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

fn model_name(row: &gtk::ListBoxRow) -> Option<glib::GString> {
    Some(row.child()?.downcast::<gtk::Label>().ok()?.text())
}

fn selected_model(models: &gtk::ListBox) -> Option<glib::GString> {
    model_name(&models.selected_row()?)
}

fn replace_models(models: &gtk::ListBox, names: &[impl AsRef<str>], selected: Option<&str>) {
    while let Some(row) = models.first_child() {
        models.remove(&row);
    }
    for name in names {
        let name = name.as_ref();
        let label = gtk::Label::new(Some(name));
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_tooltip_text(Some(name));
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&label));
        models.append(&row);
        if selected == Some(name) {
            models.select_row(Some(&row));
        }
    }
    let row = gtk::ListBoxRow::new();
    row.add_css_class("iw-codex-luna");
    let label = gtk::Label::new(Some(model_picker::LUNA));
    label.set_xalign(0.0);
    row.set_child(Some(&label));
    models.append(&row);
}

fn show_inventory(widgets: &Widgets, names: &[impl AsRef<str>], selected: Option<&str>) {
    widgets.picker.syncing.set(true);
    replace_models(&widgets.models, names, selected);
    widgets.picker.syncing.set(false);
    widgets.picker.sync(widgets, &widgets.session.borrow());
    // Let GTK measure short lists at the user's font size instead of clipping rows.
    let scroll = &widgets.model_scroll;
    scroll.set_visible(true);
    if names.len() <= 3 {
        scroll.set_min_content_height(-1);
        scroll.set_vscrollbar_policy(gtk::PolicyType::Never);
    } else {
        scroll.set_vscrollbar_policy(gtk::PolicyType::Automatic);
        scroll.set_min_content_height(144);
    }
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
                let selected = selected_model(&widgets.models);
                show_inventory(&widgets, &names, selected.as_deref());
                widgets.model_status.set_text(if names.is_empty() {
                    "Aucun modèle local GGUF trouvé. Luna reste sélectionnable avec Internet et un abonnement compatible."
                } else { "" });
            }
            Err(error) => widgets.model_status.set_text(&error),
        }
        widgets.refresh_models.set_sensitive(true);
        glib::ControlFlow::Break
    });
}

fn begin_send(widgets: &Rc<Widgets>) {
    search_ui::send(widgets);
}

fn begin_web(widgets: &Rc<Widgets>, query: String) {
    if widgets.search_mode.get() != SearchMode::Off && !widgets.search_invalid.get() {
        start_generation(widgets, Pending::Web(query));
    }
}

fn begin_message(widgets: &Rc<Widgets>, action: fn(String) -> Pending) {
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
    let size = text.len();
    let pending = action(text);
    let limit = if matches!(pending, Pending::Web(_)) {
        carnet_echo::community_local::web::MAX_QUESTION_BYTES
    } else {
        MAX_USER_BYTES
    };
    if size > limit {
        widgets.status.set_text(&format!(
            "Message trop long : maximum {limit} octets UTF-8. Votre texte est conservé."
        ));
        return;
    }
    start_generation(widgets, pending);
}

fn begin_continuation(widgets: &Rc<Widgets>) {
    let partial = {
        let state = widgets.session.borrow();
        let Some(thread) = state
            .active_id
            .and_then(|id| state.store.threads().get(&id))
        else {
            return;
        };
        let pairs = thread.history().len() / 2;
        if state.worker.is_some()
            || !can_send(&state)
            || !thread.is_truncated(pairs)
            || thread.web_sources(pairs).is_some()
            || thread
                .summary()
                .is_some_and(|summary| summary.through >= pairs)
        {
            return;
        }
        let Some(answer) = thread.history().last() else {
            return;
        };
        answer.content.clone()
    };
    save_draft(widgets);
    start_generation(widgets, Pending::Continue(partial));
}

fn start_generation(widgets: &Rc<Widgets>, pending: Pending) {
    let mut state = widgets.session.borrow_mut();
    if state.worker.is_some() {
        widgets
            .status
            .set_text("Annulez ou attendez la requête en cours.");
        return;
    }
    let (Some(thread_id), Some(persona)) = (
        state.active_id.filter(|_| can_send(&state)),
        state.persona(),
    ) else {
        return;
    };
    if !matches!(pending, Pending::Continue(_)) && state.history().len() / 2 >= MAX_PAIRS_PER_THREAD
    {
        widgets.status.set_text(&format!(
            "Limite de {MAX_PAIRS_PER_THREAD} échanges atteinte. Commencez une nouvelle conversation."
        ));
        return;
    }
    if !widgets.refresh_models.is_sensitive() {
        widgets
            .status
            .set_text("Attendez la fin de la recherche des modèles.");
        return;
    }
    let Some(route) = Picker::selected(widgets, &state) else {
        widgets
            .status
            .set_text("Choisissez un modèle avant d’envoyer.");
        return;
    };

    let searching = matches!(pending, Pending::Web(_));
    let lookup = match &pending {
        Pending::Web(text) => Some((widgets.search_port.get(), text.clone())),
        _ => None,
    };
    state.generation = state.generation.wrapping_add(1);
    let request_id = state.generation;
    let previous = if searching {
        None
    } else {
        state.store.threads()[&thread_id].summary().cloned()
    };
    let limit = match widgets.reply_limit.selected() {
        0 => ReplyLimit::Short,
        1 => ReplyLimit::Normal,
        3 => ReplyLimit::Extended,
        _ => ReplyLimit::default(),
    };
    let continuing = matches!(pending, Pending::Continue(_));
    let history = match &pending {
        Pending::Web(_) => Vec::new(),
        Pending::Send(text) => {
            let mut messages = state.history().to_vec();
            messages.push(Message {
                role: Role::User,
                content: text.clone(),
            });
            messages
        }
        Pending::Continue(_) => state.history()[state.history().len() - 2..].to_vec(),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let compacting = Arc::new(AtomicBool::new(false));
    let worker_compacting = compacting.clone();
    let engine = widgets.engine.clone();
    let application_hold = widgets.app.hold();
    let (sender, receiver) = mpsc::channel();
    let original = searching.then(|| {
        let b = widgets.composer.buffer();
        b.text(&b.start_iter(), &b.end_iter(), false).to_string()
    });
    let (progress_tx, progress) = mpsc::channel();
    let spawn_result = thread::Builder::new()
        .name("carnet-echo-chat".into())
        .spawn(move || {
            let generate = move || {
                let mut history = history;
                let mut sources = None;
                if let Some((port, question)) = lookup {
                    let research = carnet_echo::community_local::web::retrieve(
                        port,
                        &question,
                        &worker_cancel,
                        || {
                            let _ = progress_tx.send(SearchProgress::Searching);
                        },
                    )?;
                    let _ = progress_tx.send(SearchProgress::Sources(research.sources.clone()));
                    if worker_cancel.load(Ordering::Acquire) {
                        return Err("Recherche annulée.".into());
                    }
                    history.push(Message {
                        role: Role::User,
                        content: research.prompt,
                    });
                    sources = Some(research.sources);
                }
                let mut reply = match route {
                    Route::CodexLuna {} => {
                        let turn = if continuing {
                            CodexTurn::continuation(
                                persona,
                                &history[0].content,
                                &history[1].content,
                            )?
                        } else {
                            let (current, recent) =
                                history.split_last().ok_or("Message absent.")?;
                            CodexTurn::new(persona, recent, &current.content)?
                        };
                        let partial = continuing.then(|| history[1].content.as_str());
                        match engine {
                            Some(fake) => fake
                                .reply(
                                    &[Message {
                                        role: Role::User,
                                        content: turn.preview().to_owned(),
                                    }],
                                    &worker_cancel,
                                )
                                .and_then(|text| turn.reply(text, partial)),
                            None => turn.send(&worker_cancel, partial),
                        }
                    }
                    Route::Ollama { model } => {
                        let local = SelectedOllama::for_persona(&model, persona);
                        let backend = engine.as_deref().unwrap_or(&local);
                        if continuing {
                            continue_answer(
                                backend,
                                &history[0].content,
                                &history[1].content,
                                &worker_cancel,
                                limit,
                            )
                        } else {
                            prepare_reply_with_limit(
                                backend,
                                &history,
                                previous.as_ref(),
                                &worker_cancel,
                                limit,
                                || worker_compacting.store(true, Ordering::Release),
                            )
                        }
                    }
                }?;
                reply.web_sources = sources;
                Ok(reply)
            };
            let _ = sender.send((request_id, generate()));
        });
    let Ok(join) = spawn_result else {
        widgets
            .status
            .set_text("Impossible de démarrer la requête. Votre texte est conservé.");
        return;
    };
    if !continuing {
        state.drafts.remove(&thread_id);
    }
    widgets.links.set_visible(false);
    widgets.links.set_text("");
    state.worker = Some(Worker {
        original,
        progress,
        sources: Vec::new(),
        request_id,
        thread_id,
        pending: Some(pending),
        cancel,
        compacting,
        receiver,
        join,
        _application_hold: application_hold,
    });
    drop(state);
    widgets.refresh_models.set_sensitive(false);
    if continuing {
        update_controls(widgets, &widgets.session.borrow());
        widgets
            .status
            .set_text(&format!("{} prépare la suite…", persona.name()));
    } else {
        render_view(widgets);
        let activity = if searching {
            "prépare la recherche Web"
        } else {
            "prépare une réponse"
        };
        widgets
            .status
            .set_text(&format!("{} {activity}…", persona.name()));
    }
}

fn invalidate(state: &mut Session, preserve_draft: bool) {
    if let Some(worker) = state.worker.as_mut() {
        state.generation = state.generation.wrapping_add(1);
        worker.cancel.store(true, Ordering::Relaxed);
        if let Some(Pending::Send(text) | Pending::Web(text)) =
            worker.pending.take().filter(|_| preserve_draft)
        {
            state
                .drafts
                .insert(worker.thread_id, worker.original.take().unwrap_or(text));
        }
    }
}

fn poll_search(worker: &mut Worker, status: &gtk::Label) {
    for event in worker.progress.try_iter() {
        match event {
            SearchProgress::Searching => status.set_text("Recherche Internet en cours…"),
            SearchProgress::Sources(urls) => {
                status.set_text(&format!(
                    "{} résultat(s) exploitable(s) · Synthèse en cours…",
                    urls.len()
                ));
                worker.sources = urls;
            }
        }
    }
}

fn cancel_request(widgets: &Widgets, message: &str) {
    let mut state = widgets.session.borrow_mut();
    let continuing = matches!(
        state.worker.as_ref().and_then(|w| w.pending.as_ref()),
        Some(Pending::Continue(_))
    );
    let active = state.active_id;
    let links = state
        .worker
        .as_mut()
        .filter(|w| Some(w.thread_id) == active && w.pending.is_some())
        .map(|w| {
            poll_search(w, &widgets.status);
            w.sources.join("\n")
        })
        .unwrap_or_default();
    invalidate(&mut state, true);
    if continuing {
        update_controls(widgets, &state);
    } else {
        drop(state);
        render_view(widgets);
    }
    if !links.is_empty() {
        widgets
            .links
            .set_text(&format!("Liens temporaires non vérifiés :\n{links}"));
        widgets.links.set_visible(true);
    }
    widgets.composer.grab_focus();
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
                Persona::from_id(thread.persona_id()).is_some()
                    && !thread.is_archived()
                    && !state.store.blocked_personas().contains(thread.persona_id())
            })
}

fn render_view(widgets: &Widgets) {
    render_view_at(widgets, None);
}

fn render_profile(widgets: &Widgets, state: &Session) {
    let persona = state.persona();
    let name = persona.map_or_else(
        || {
            if state.active_id.is_some() {
                "Persona indisponible"
            } else {
                "Communauté"
            }
        },
        Persona::name,
    );
    widgets.heading.set_text(name);
    widgets
        .heading
        .set_tooltip_text(persona.map(Persona::description));
    widgets.details.set_visible(persona.is_some());
    let send_label = persona.map_or_else(
        || "Envoyer le message".to_owned(),
        |p| format!("Envoyer le message à {}", p.name()),
    );
    widgets
        .send
        .update_property(&[gtk::accessible::Property::Label(&send_label)]);
    if let Some(persona) = persona {
        let about = format!("À propos de {name}");
        widgets.details.set_tooltip_text(Some(&about));
        widgets
            .details
            .update_property(&[gtk::accessible::Property::Label(&about)]);
        widgets.profile.set_text(persona.description());
        let blocked = state.store.blocked_personas().contains(persona.id());
        widgets.block_persona.set_sensitive(!blocked);
        let label = if blocked {
            format!("{name} : contact bloqué")
        } else {
            format!("Bloquer {name}")
        };
        widgets.block_persona.set_label(&label);
    }
}

fn render_view_at(widgets: &Widgets, reading_position: Option<f64>) {
    widgets
        .selection_epoch
        .set(widgets.selection_epoch.get().wrapping_add(1));
    let state = widgets.session.borrow();
    render_profile(widgets, &state);
    let pending = state
        .worker
        .as_ref()
        .and_then(|worker| match worker.pending.as_ref()? {
            Pending::Send(text) | Pending::Web(text)
                if Some(worker.thread_id) == state.active_id =>
            {
                Some(text.as_str())
            }
            _ => None,
        });
    let draft = state.active_id.and_then(|id| state.drafts.get(&id));
    widgets
        .composer
        .buffer()
        .set_text(draft.map_or("", String::as_str));
    let summary = state
        .active_id
        .and_then(|id| state.store.threads().get(&id))
        .and_then(|thread| thread.summary());
    widgets.memory.popdown();
    widgets.memory.set_visible(summary.is_some());
    widgets.summary_text.set_text(&summary.map_or_else(String::new, |s| format!(
        "{} échanges enregistrés · Échanges 1 à {} résumés.\nRésumé automatique, potentiellement inexact. L’historique original est conservé.\n\n{}",
        state.history().len() / 2, s.through, s.text
    )));
    render_transcript(widgets, state.history(), pending, reading_position);
    update_controls(widgets, &state);
}

fn update_controls(widgets: &Widgets, state: &Session) {
    let idle = state.worker.is_none() && !state.closed;
    let writable = idle && can_send(state);
    let archived = widgets.archives.is_active();
    widgets.composer.set_editable(writable);
    widgets.send.set_sensitive(writable);
    widgets.continue_button.set_sensitive(writable);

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
    widgets.picker.sync(widgets, state);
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
            let name = Persona::from_id(thread.persona_id()).map_or("Indisponible", Persona::name);
            widgets
                .conversations
                .append(Some(&id.to_string()), &format!("{name} · {id}"));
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
        Some(_) if state.persona().is_none() => {
            "Persona indisponible. Conversation en lecture seule."
        }
        Some(_) if widgets.archives.is_active() => "Conversation archivée, en lecture seule.",
        Some(_) if !can_send(&state) => {
            "Conversation en lecture seule. Consultez les personas bloquées dans Paramètres."
        }
        Some(_) if matches!(Picker::selected(widgets, &state), Some(Route::CodexLuna {})) => {
            "Codex · Luna · Messages transmis à OpenAI via Internet ; quota ChatGPT utilisé à chaque envoi."
        }
        Some(_) => "Conversation locale. Aucun envoi automatique.",
    });
}

fn choose_persona(window: &gtk::ApplicationWindow, widgets: &Rc<Widgets>) {
    let dialog = gtk::MessageDialog::builder()
        .application(&widgets.app)
        .transient_for(window)
        .destroy_with_parent(true)
        .modal(true)
        .text("Avec qui souhaitez-vous discuter ?")
        .build();
    dialog.add_button("Annuler", gtk::ResponseType::Cancel);
    dialog.set_default_response(gtk::ResponseType::Cancel);
    let mut profiles = Vec::new();
    for (index, persona) in Persona::ALL.into_iter().enumerate() {
        let blocked = widgets
            .session
            .borrow()
            .store
            .blocked_personas()
            .contains(persona.id());
        let label = format!("Avec {}", persona.name());
        let button = dialog.add_button(&label, gtk::ResponseType::Other(index as u16));
        button.set_sensitive(!blocked);
        let description = if blocked {
            "Contact bloqué. Débloquez-le dans Paramètres."
        } else {
            persona.description()
        };
        profiles.push(format!("{} — {description}", persona.name()));
    }
    dialog.set_secondary_text(Some(&profiles.join("\n\n")));
    let weak = Rc::downgrade(widgets);
    dialog.connect_response(move |dialog, response| {
        dialog.close();
        if let gtk::ResponseType::Other(index) = response {
            if let (Some(widgets), Some(&persona)) =
                (weak.upgrade(), Persona::ALL.get(usize::from(index)))
            {
                create_conversation(&widgets, persona);
            }
        }
    });
    dialog.present();
}

fn create_conversation(widgets: &Widgets, persona: Persona) {
    let result = {
        let mut state = widgets.session.borrow_mut();
        if state.closed
            || state.worker.is_some()
            || widgets.archives.is_active()
            || state.store.blocked_personas().contains(persona.id())
        {
            return;
        }
        state.store.create(persona.id())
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
    Block(Persona),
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
            WorldAction::Block(persona) => state
                .store
                .threads()
                .get(&worker.thread_id)
                .is_some_and(|thread| thread.persona_id() == persona.id()),
            WorldAction::Reset => true,
            _ => false,
        });
        let result = match &action {
            WorldAction::Archive(id) => state.store.archive(*id),
            WorldAction::Restore(id) => state.store.restore(*id),
            WorldAction::Delete(id) => state.store.delete_archived(*id),
            WorldAction::Block(persona) => state.store.block(persona.id()),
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
                state.routes.inherit(*id);
            }
            WorldAction::Reset => {
                state.drafts.clear();
                state.routes.clear_overrides();
            }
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
        WorldAction::Block(persona) => {
            return widgets.status.set_text(&format!(
                "{} est bloqué dans toutes ses conversations.",
                persona.name()
            ))
        }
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
    if blocked.is_empty() {
        widgets
            .blocked_list
            .append(&gtk::Label::new(Some("Aucune")));
    }
    for persona in blocked {
        let name = match Persona::from_id(persona) {
            Some(profile) => profile.name().to_owned(),
            None => format!("contact indisponible ({persona})"),
        };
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

fn save_reply(
    widgets: &Widgets,
    state: &mut Session,
    thread_id: ThreadId,
    pending: Pending,
    reply: ContextReply,
) {
    let summarized = reply.summary.as_ref().map_or(0, |summary| summary.through);
    let text = match pending {
        Pending::Continue(expected) => {
            match state
                .store
                .continue_reply(thread_id, &expected, &reply.text, reply.truncated)
            {
                Ok(()) => widgets.status.set_text(if reply.truncated {
                    "Réponse encore interrompue : limite de génération atteinte. Suite enregistrée."
                } else {
                    "Suite enregistrée dans la même réponse."
                }),
                Err(error) => save_error(widgets, &error),
            }
            return;
        }
        Pending::Send(text) | Pending::Web(text) => text,
    };
    let saved = match reply.web_sources {
        Some(urls) => state
            .store
            .commit_web(thread_id, &text, &reply.text, urls, reply.truncated),
        None => state.store.commit_reply(
            thread_id,
            &text,
            &reply.text,
            reply.summary,
            reply.truncated,
        ),
    };
    if let Err(error) = saved {
        state.drafts.insert(thread_id, text);
        save_error(widgets, &error);
        return;
    }
    let status = if reply.omitted > 0 {
        format!("Réponse enregistrée. Contexte partiel : {} échanges absents de la requête finale, {} récents et {} résumés. Historique conservé.", reply.omitted, reply.recent, summarized)
    } else if summarized > 0 {
        format!(
            "Réponse enregistrée · Contexte : {} échanges résumés et {} récents.",
            summarized, reply.recent
        )
    } else {
        "Réponse enregistrée.".into()
    };
    if reply.truncated {
        widgets.status.set_text(&format!(
            "Réponse interrompue : limite de génération atteinte. {status}"
        ));
    } else {
        widgets.status.set_text(&status);
    }
}

fn poll_worker(widgets: &Widgets) -> glib::ControlFlow {
    let mut state = widgets.session.borrow_mut();
    let Some(worker) = state.worker.as_mut() else {
        return if state.closed {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        };
    };
    if worker.pending.is_some() {
        poll_search(worker, &widgets.status);
    }
    if worker.pending.is_some() && worker.compacting.swap(false, Ordering::AcqRel) {
        widgets
            .status
            .set_text("Résumé des anciens échanges et préparation de la réponse…");
    }
    if !worker.join.is_finished() {
        return glib::ControlFlow::Continue;
    }
    let result = match worker.receiver.try_recv() {
        Ok((id, result)) if id == worker.request_id => result,
        Ok(_) => Err("Résultat devenu obsolète.".into()),
        Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
        Err(mpsc::TryRecvError::Disconnected) => Err("La requête s’est interrompue.".into()),
    };
    let Some(worker) = state.worker.take() else {
        return glib::ControlFlow::Continue;
    };
    let _ = worker.join.join();
    if let Err(error) = &result {
        if error.starts_with("Nettoyage Docker non confirmé") {
            widgets.status.set_text(error);
        }
    }
    if state.closed {
        return glib::ControlFlow::Break;
    }
    let current =
        worker.request_id == state.generation && Some(worker.thread_id) == state.active_id;
    if let Some(pending) = worker.pending.filter(|_| current) {
        let reading_position = matches!(pending, Pending::Continue(_))
            .then(|| widgets.transcript_scroll.vadjustment().value());
        match (pending, result) {
            (pending, Ok(reply)) => {
                save_reply(widgets, &mut state, worker.thread_id, pending, reply)
            }
            (Pending::Continue(_), Err(error)) => widgets.status.set_text(&format!(
                "Impossible de continuer : {error} La réponse initiale est conservée."
            )),
            (Pending::Web(text), Err(error)) => {
                state
                    .drafts
                    .insert(worker.thread_id, worker.original.clone().unwrap_or(text));
                widgets.status.set_text(&format!(
                    "{error} Brouillon conservé. Réglages Web : vérifiez le service si nécessaire."
                ));
            }
            (Pending::Send(text), Err(error)) => {
                state.drafts.insert(worker.thread_id, text);
                widgets.status.set_text(&format!("Impossible d’obtenir une réponse : {error} Votre texte est conservé ; vérifiez la connexion ou choisissez un autre modèle."));
            }
        }
        if let Some(original) = worker.original {
            if let Some(draft) = state.drafts.get_mut(&worker.thread_id) {
                *draft = original;
            }
        }
        drop(state);
        render_view_at(widgets, reading_position);
        widgets.composer.grab_focus();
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

fn message_card(
    role: &Role,
    content: &str,
    markdown: bool,
    persona: Option<Persona>,
) -> (gtk::Grid, gtk::Box) {
    let speaker = persona.map_or("Persona indisponible", Persona::name);
    let (name, class, column) = match role {
        Role::User => ("Vous", "iw-outgoing", 1),
        Role::Assistant => (speaker, "iw-incoming", 0),
    };
    // The viewport can be taller than a short thread; only the viewport should grow.
    let row = gtk::Grid::builder()
        .column_homogeneous(true)
        .valign(gtk::Align::Start)
        .vexpand(false)
        .build();
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .halign(if column == 0 {
            gtk::Align::Start
        } else {
            gtk::Align::End
        })
        .valign(gtk::Align::Start)
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    card.update_property(&[gtk::accessible::Property::Label(name)]);
    match persona {
        Some(persona) if column == 0 => card.add_css_class(&format!("iw-persona-{}", persona.id())),
        None => card.add_css_class("iw-unknown"),
        _ => {}
    }
    card.add_css_class("iw-message");
    card.add_css_class(class);
    let heading = gtk::Label::builder()
        .label(name)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    heading.set_xalign(0.0);
    heading.add_css_class("iw-speaker");
    card.append(&heading);

    let body = gtk::Label::new(None);
    body.set_selectable(true);
    body.set_max_width_chars(72);
    body.set_xalign(0.0);
    body.set_wrap(true);
    body.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    if markdown {
        crate::markdown::render_chat(&body, content);
    } else {
        body.set_text(content);
    }
    card.append(&body);
    row.attach(&card, column, 0, 4, 1);
    row.attach(
        &gtk::Box::new(gtk::Orientation::Horizontal, 0),
        if column == 0 { 4 } else { 0 },
        0,
        1,
        1,
    );
    (row, card)
}

fn render_transcript(
    widgets: &Widgets,
    messages: &[Message],
    pending: Option<&str>,
    reading_position: Option<f64>,
) {
    if let Some(parent) = widgets.continue_button.parent().and_downcast::<gtk::Box>() {
        parent.remove(&widgets.continue_button);
    }
    clear_transcript(&widgets.transcript);
    let state = widgets.session.borrow();
    let thread = state
        .active_id
        .and_then(|id| state.store.threads().get(&id));
    let persona = state.persona();
    let mut anchor = None;
    for (index, message) in messages.iter().enumerate() {
        let (row, card) = message_card(
            &message.role,
            &message.content,
            message.role == Role::Assistant,
            persona,
        );
        if message.role == Role::Assistant {
            let pair = index / 2 + 1;
            if let Some(urls) = thread.and_then(|thread| thread.web_sources(pair)) {
                let links = if urls.is_empty() {
                    "Aucune référence exploitable enregistrée.".to_owned()
                } else {
                    urls.join("\n\n")
                };
                let label = gtk::Label::builder()
                    .label(links)
                    .selectable(true)
                    .wrap(true)
                    .wrap_mode(gtk::pango::WrapMode::Char)
                    .xalign(0.0)
                    .max_width_chars(60)
                    .build();
                let sources = gtk::Expander::builder()
                    .label(format!(
                        "Recherche Web · {} lien(s) non vérifié(s)",
                        urls.len()
                    ))
                    .child(&label)
                    .build();
                card.append(&sources);
            }
            if let Some(thread) = thread.filter(|thread| thread.is_truncated(pair)) {
                let full = MAX_ASSISTANT_BYTES.saturating_sub(message.content.len())
                    < MIN_CONTINUATION_BYTES;
                let web = thread.web_sources(pair).is_some();
                let notice = gtk::Label::new(Some(if web {
                    "Réponse Web interrompue. Les extraits ne sont pas conservés. Lancez une nouvelle recherche pour approfondir."
                } else if full {
                    "Réponse interrompue : espace insuffisant. Demandez la suite dans un nouveau message."
                } else {
                    "Réponse interrompue : limite de génération atteinte."
                }));
                notice.set_xalign(0.0);
                notice.set_max_width_chars(72);
                notice.set_wrap(true);
                card.append(&notice);
                if !web
                    && !full
                    && index + 1 == messages.len()
                    && pending.is_none()
                    && can_send(&state)
                    && thread.summary().is_none_or(|s| s.through < pair)
                {
                    card.append(&widgets.continue_button);
                }
            }
            anchor = Some(row.upcast_ref::<gtk::Widget>().downgrade());
        }
        widgets.appearance.apply(card.upcast_ref());
        widgets.transcript.append(&row);
    }
    if let Some(text) = pending {
        for (role, content) in [
            (Role::User, text),
            (Role::Assistant, "Prépare une réponse…"),
        ] {
            let (row, card) = message_card(&role, content, false, persona);
            if role == Role::User {
                anchor = Some(row.upcast_ref::<gtk::Widget>().downgrade());
            }
            widgets.appearance.apply(card.upcast_ref());
            widgets.transcript.append(&row);
        }
    }
    if let Some(anchor) = anchor {
        position_transcript(widgets, anchor, reading_position, 0.0);
    }
}

fn position_transcript(
    widgets: &Widgets,
    anchor: glib::WeakRef<gtk::Widget>,
    reading_position: Option<f64>,
    offset: f64,
) {
    let adjustment = widgets.transcript_scroll.vadjustment().downgrade();
    // A newly allocated card can reflow after its first frame, changing both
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
                let target = reading_position.unwrap_or(geometry.0 + offset).clamp(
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
    fn compact_bubbles_keep_authors_and_theme_controls_out_of_the_titlebar() {
        let app = test_app("org.carnetecho.LocalAppearance");
        crate::theme::install(&gtk::gdk::Display::default().unwrap());
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        let window = app.windows()[0].clone();
        widgets
            .session
            .borrow_mut()
            .store
            .commit_pair(1, "Oui.", "**Idée**")
            .unwrap();
        render_view(&widgets);
        assert!(
            window
                .titlebar()
                .is_none_or(|bar| find_widget(&bar, &|_: &gtk::DropDown| true).is_none()),
            "the conversation titlebar must not show a theme name"
        );
        let speaker = find_widget(widgets.transcript.upcast_ref(), &|label: &gtk::Label| {
            label.has_css_class("iw-speaker")
        })
        .unwrap();
        assert_eq!(speaker.text(), "Vous");
        assert_eq!(
            speaker.is_visible(),
            crate::theme::needs_visible_names(&widgets.transcript)
        );
        assert_eq!(widgets.heading.text(), "Rook");
        let card = speaker.parent().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while card.width() == 0 {
            assert!(std::time::Instant::now() < deadline);
            while glib::MainContext::default().iteration(false) {}
            thread::sleep(Duration::from_millis(5));
        }
        assert!(card.width() < widgets.transcript.width() / 2);
        assert_eq!(card.halign(), gtk::Align::End);
        assert_eq!(card.accessible_role(), gtk::AccessibleRole::Group);
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn appearance_survives_reopening_without_changing_conversations() {
        let app = test_app("org.carnetecho.AppearanceRestart");
        let dir = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(dir.path()).unwrap();
        store.create(ROOK).unwrap();
        drop(store);
        let world = dir.path().join("community/world.json");
        let before = std::fs::read(&world).unwrap();
        let open = || {
            build_window(
                &app,
                WorldStore::open(dir.path()).unwrap(),
                Some(Arc::new(FakeEngine)),
                None,
            )
        };
        for first in [true, false] {
            let widgets = open();
            let window = app.windows()[0].clone();
            let control = |label: &str| {
                find_widget(window.upcast_ref(), &|l: &gtk::Label| l.text() == label)
                    .unwrap()
                    .mnemonic_widget()
                    .unwrap()
            };
            for (label, value) in [
                ("Thème", 1),
                ("Couleur de vos bulles", 3),
                ("Couleur des bulles de Rook", 2),
                ("Couleur des bulles de Kit", 4),
            ] {
                let choice = control(label).downcast::<gtk::DropDown>().unwrap();
                if first {
                    choice.set_selected(value);
                }
                assert_eq!(choice.selected(), value, "{label}");
            }
            for (label, value) in [
                ("Gauche", 9),
                ("Droite", 21),
                ("Retrait de vos bulles (px)", 32),
            ] {
                let spin = control(label).downcast::<gtk::SpinButton>().unwrap();
                if first {
                    spin.set_value(f64::from(value));
                }
                assert_eq!(spin.value_as_int(), value);
            }
            let names = find_widget(window.upcast_ref(), &|c: &gtk::CheckButton| {
                c.label().as_deref() == Some("Afficher les noms dans les bulles")
            })
            .unwrap();
            if first {
                names.set_active(true);
            }
            assert!(names.is_active());
            close_and_release(&app, widgets);
            assert_eq!(std::fs::read(&world).unwrap(), before);
        }
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn unreadable_appearance_does_not_block_chat_or_overwrite_preferences() {
        let app = test_app("org.carnetecho.AppearanceInvalid");
        let dir = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(dir.path()).unwrap();
        store.create(ROOK).unwrap();
        store.write_appearance(b"{").unwrap();
        let widgets = build_window(&app, store, Some(Arc::new(FakeEngine)), None);
        let window = app.windows()[0].clone();
        assert!(find_widget(window.upcast_ref(), &|label: &gtk::Label| {
            label.text().contains("Préférences illisibles")
        })
        .is_some());
        let names = find_widget(window.upcast_ref(), &|c: &gtk::CheckButton| {
            c.label().as_deref() == Some("Afficher les noms dans les bulles")
        })
        .unwrap();
        names.set_active(true);
        widgets.composer.buffer().set_text("Brouillon");
        assert!(widgets.send.is_sensitive());
        assert_eq!(
            widgets
                .session
                .borrow()
                .store
                .read_appearance()
                .unwrap()
                .unwrap(),
            b"{"
        );
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn appearance_keeps_scrollbars_clear_and_colors_independent() {
        let app = test_app("org.carnetecho.LocalAppearanceColors");
        let widgets = build_with_engine(&app, Arc::new(WaitForCancel));
        let window = app.windows()[0].clone();
        let menu = find_widget(window.upcast_ref(), &|m: &gtk::MenuButton| {
            m.tooltip_text().as_deref() == Some("Paramètres")
        })
        .unwrap();
        menu.popup();
        assert!(!widgets.transcript_scroll.is_overlay_scrolling());
        let control = |label: &str| {
            let caption =
                find_widget(menu.upcast_ref(), &|l: &gtk::Label| l.text() == label).unwrap();
            let scroll = caption
                .ancestor(gtk::ScrolledWindow::static_type())
                .and_downcast::<gtk::ScrolledWindow>()
                .unwrap();
            assert!(!scroll.is_overlay_scrolling());
            caption.mnemonic_widget().unwrap()
        };
        let color = |label| control(label).downcast::<gtk::DropDown>().unwrap();
        let rook = color("Couleur des bulles de Rook");
        let kit = color("Couleur des bulles de Kit");
        let offset = control("Retrait de vos bulles (px)")
            .downcast::<gtk::SpinButton>()
            .unwrap();
        assert_eq!(offset.value_as_int(), 24);
        rook.set_selected(2);
        kit.set_selected(3);
        for (persona, expected) in [
            (Persona::Rook, "iw-vert"),
            (Persona::Kit, "iw-violet"),
            (Persona::Rook, "iw-vert"),
        ] {
            create_conversation(&widgets, persona);
            let id = widgets.session.borrow().active_id.unwrap();
            widgets
                .session
                .borrow_mut()
                .store
                .commit_reply(id, "Question", "Réponse", None, false)
                .unwrap();
            render_view(&widgets);
            let row = widgets.transcript.first_child().unwrap();
            let user = row.first_child().unwrap();
            let reply = row.next_sibling().unwrap().first_child().unwrap();
            assert!(reply.has_css_class(expected));
            assert!(!user.has_css_class(expected));
            offset.set_value(0.0);
            assert_eq!(user.margin_end(), 0);
            offset.set_value(64.0);
            assert_eq!(user.margin_end(), 64);
            assert_eq!(reply.margin_end(), 0);
            assert_eq!(user.first_child().unwrap().margin_end(), 14);
        }
        rook.set_selected(0);
        assert!(!widgets
            .transcript
            .last_child()
            .unwrap()
            .first_child()
            .unwrap()
            .has_css_class("iw-vert"));
        assert_eq!(kit.selected(), 3);
        menu.popdown();
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn bubble_settings_update_existing_and_pending_messages_in_place() {
        let app = test_app("org.carnetecho.LocalAppearanceSettings");
        crate::theme::install(&gtk::gdk::Display::default().unwrap());
        let widgets = with_partial_reply(&app, Arc::new(WaitForCancel));
        let window = app.windows()[0].clone();
        let menu = find_widget(window.upcast_ref(), &|m: &gtk::MenuButton| {
            m.tooltip_text().as_deref() == Some("Paramètres")
        })
        .unwrap();
        let click = |name| {
            find_widget(menu.upcast_ref(), &|b: &gtk::Button| {
                b.label().as_deref() == Some(name)
            })
            .unwrap()
            .emit_clicked()
        };
        menu.popup();
        click("Apparence  →");
        let toggle = find_widget(menu.upcast_ref(), &|c: &gtk::CheckButton| {
            c.label().as_deref() == Some("Afficher les noms dans les bulles")
        })
        .unwrap();
        assert!(!toggle.is_active());
        let theme = find_widget(menu.upcast_ref(), &|d: &gtk::DropDown| {
            d.model().unwrap().n_items() == 3
        })
        .unwrap();
        theme.set_selected(1);
        toggle.set_active(true);
        let inset = |side| {
            find_widget(menu.upcast_ref(), &|l: &gtk::Label| l.text() == side)
                .unwrap()
                .mnemonic_widget()
                .and_downcast::<gtk::SpinButton>()
                .unwrap()
        };
        let left = inset("Gauche");
        let right = inset("Droite");
        let margins = |widget: &gtk::Widget| (widget.margin_start(), widget.margin_end());
        let action = widgets.continue_button.upcast_ref::<gtk::Widget>();
        assert_eq!(margins(action), (14, 14));
        let row = widgets.transcript.first_child().unwrap();
        left.set_value(4.0);
        right.set_value(40.0);
        assert_eq!(margins(action), (4, 40));
        assert_eq!(widgets.transcript.first_child().unwrap(), row);
        let speaker = find_widget(&row, &|l: &gtk::Label| l.has_css_class("iw-speaker")).unwrap();
        assert!(speaker.is_visible());
        assert_eq!(margins(speaker.upcast_ref()), (4, 40));
        assert_retryable_with_draft(&widgets);
        widgets.send.emit_clicked();
        let pending = last_reply(&widgets);
        assert_eq!(margins(pending.upcast_ref()), (4, 40));
        let request = widgets.session.borrow().worker.as_ref().unwrap().request_id;
        left.set_value(40.0);
        right.set_value(4.0);
        assert_eq!(margins(pending.upcast_ref()), (40, 4));
        click("Rétablir les marges");
        assert_eq!(margins(pending.upcast_ref()), (14, 14));
        assert!(toggle.is_active());
        assert_eq!(theme.selected(), 1);
        toggle.set_active(false);
        assert_eq!(
            widgets.session.borrow().worker.as_ref().unwrap().request_id,
            request
        );
        click("←  Retour aux paramètres");
        menu.popdown();
        widgets.cancel.emit_clicked();
        wait_for_worker(&widgets);
        assert_retryable_with_draft(&widgets);
        close_and_release(&app, widgets);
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
            let body = heading.next_sibling().unwrap();
            let text = body.downcast::<gtk::Label>().unwrap().text();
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
        let view = rook.last_child().unwrap().downcast::<gtk::Label>().unwrap();
        assert!(view
            .attributes()
            .unwrap()
            .iterator()
            .get(gtk::pango::AttrType::Weight)
            .is_some());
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

    fn find_widget<T: IsA<gtk::Widget> + Clone + 'static>(
        root: &gtk::Widget,
        matches: &impl Fn(&T) -> bool,
    ) -> Option<T> {
        if let Some(widget) = root.downcast_ref::<T>().filter(|widget| matches(widget)) {
            return Some(widget.clone());
        }
        let mut child = root.first_child();
        while let Some(widget) = child {
            if let Some(found) = find_widget(&widget, matches) {
                return Some(found);
            }
            child = widget.next_sibling();
        }
        None
    }

    fn last_reply(widgets: &Widgets) -> gtk::Label {
        let row = widgets.transcript.last_child().unwrap();
        let card = row.first_child().unwrap();
        card.last_child().and_downcast::<gtk::Label>().unwrap()
    }

    fn zoom_keys(window: &gtk::Window) -> gtk::EventControllerKey {
        let keys = window.observe_controllers();
        (0..keys.n_items())
            .find_map(|i| {
                keys.item(i)
                    .and_downcast::<gtk::EventControllerKey>()
                    .filter(|c| c.propagation_phase() == gtk::PropagationPhase::Capture)
            })
            .unwrap()
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn zoom_reflows_markdown_bubbles_and_keeps_composer_in_view() {
        let app = test_app("org.carnetecho.LocalReflowTest");
        crate::theme::install(&gtk::gdk::Display::default().unwrap());
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        let window = app.windows()[0].clone();
        let item = "1. **Un exemple**\nUne réponse suffisamment longue pour revenir à la ligne plusieurs fois lorsque la fenêtre change de largeur.\n";
        let reply = format!(
            "### Points importants\n\n{}7. **Dernier point**\n\n",
            item.repeat(6)
        );
        widgets
            .session
            .borrow_mut()
            .store
            .commit_pair(1, "Question", &reply)
            .unwrap();
        render_view(&widgets);
        let body = last_reply(&widgets);
        let keys = zoom_keys(&window);
        assert!(body.is_selectable());
        for (width, steps) in [(720, 3i32), (860, -5), (720, 4), (720, 8)] {
            window.set_default_size(width, 650);
            let key = if steps > 0 {
                gtk::gdk::Key::plus
            } else {
                gtk::gdk::Key::minus
            };
            for _ in 0..steps.abs() {
                assert!(keys.emit_by_name::<bool>(
                    "key-pressed",
                    &[&key, &0u32, &gtk::gdk::ModifierType::CONTROL_MASK]
                ));
            }
            let end = std::time::Instant::now() + Duration::from_millis(300);
            while std::time::Instant::now() < end {
                while glib::MainContext::default().iteration(false) {}
                thread::sleep(Duration::from_millis(4));
            }
            assert!(body.text().ends_with("Dernier point"));
            let gap = body.height() - body.layout().pixel_size().1;
            assert!(
                gap.abs() < 8,
                "gap after final line: {gap}px at width {width}"
            );
            for widget in [
                widgets.composer.upcast_ref::<gtk::Widget>(),
                widgets.send.upcast_ref(),
            ] {
                let bounds = widget.compute_bounds(&window).unwrap();
                assert!(
                    bounds.height() > 0.0
                        && bounds.y() >= 0.0
                        && bounds.y() + bounds.height() <= window.height() as f32,
                    "control outside window: {bounds:?}"
                );
            }
            assert!(widgets.transcript_scroll.height() >= 80);
            assert!(widgets
                .send
                .ancestor(gtk::ScrolledWindow::static_type())
                .is_none());
        }
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn text_zoom_updates_settings_and_composer_without_changing_the_draft() {
        let app = test_app("org.carnetecho.LocalZoomTest");
        crate::theme::install(&gtk::gdk::Display::default().unwrap());
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        let window = app.windows()[0].clone();
        let settings = find_widget(window.upcast_ref(), &|menu: &gtk::MenuButton| {
            menu.tooltip_text().as_deref() == Some("Paramètres")
        })
        .unwrap();
        let control = |hint: &str| {
            find_widget(settings.upcast_ref(), &|button: &gtk::Button| {
                button
                    .tooltip_text()
                    .is_some_and(|text| text.starts_with(hint))
            })
            .unwrap_or_else(|| panic!("missing setting: {hint}"))
        };
        let increase = control("Agrandir le texte");
        let decrease = control("Réduire le texte");
        let reset = control("Rétablir");
        let percent = find_widget(settings.upcast_ref(), &|label: &gtk::Label| {
            label.text() == "100 %"
        })
        .unwrap();
        widgets
            .session
            .borrow_mut()
            .store
            .commit_pair(1, "Question", "**Réponse**")
            .unwrap();
        render_view(&widgets);
        let reply = last_reply(&widgets);
        let buffer = widgets.composer.buffer();
        buffer.set_text("Brouillon");
        let sizes = || {
            // GTK recomputes inherited styles during the next frame.
            let end = std::time::Instant::now() + Duration::from_millis(100);
            while std::time::Instant::now() < end {
                while glib::MainContext::default().iteration(false) {}
                thread::sleep(Duration::from_millis(3));
            }
            [widgets.composer.pango_context(), reply.pango_context()]
                .map(|context| context.font_description().unwrap().size())
        };
        let original = sizes();
        let keys = zoom_keys(&window);
        widgets.composer.grab_focus();
        buffer.place_cursor(&buffer.iter_at_offset(3));
        assert!(keys.emit_by_name::<bool>(
            "key-pressed",
            &[
                &gtk::gdk::Key::plus,
                &0u32,
                &gtk::gdk::ModifierType::CONTROL_MASK
            ]
        ));
        assert_eq!(percent.text(), "110 %");
        assert!(sizes()
            .iter()
            .zip(original)
            .all(|(size, base)| *size > base));
        assert!(widgets.composer.has_focus());
        assert_eq!(buffer.cursor_position(), 3);
        settings.popup();
        decrease.emit_clicked();
        assert_eq!(sizes(), original);
        increase.grab_focus();
        for _ in 0..12 {
            increase.emit_clicked();
        }
        assert_eq!(percent.text(), "200 %");
        assert!(sizes()
            .iter()
            .zip(original)
            .all(|(size, base)| *size > base));
        assert!(!increase.is_sensitive());
        assert!(decrease.has_focus());
        for port in [None, Some(8080)] {
            widgets.search_port.set(port);
            widgets.picker.sync(&widgets, &widgets.session.borrow());
            let height = window.measure(gtk::Orientation::Vertical, 720).0;
            assert!(height < 1000, "minimum height {height}, Web port {port:?}");
        }
        reset.grab_focus();
        reset.emit_clicked();
        assert!(increase.has_focus());
        decrease.grab_focus();
        for _ in 0..15 {
            decrease.emit_clicked();
        }
        assert_eq!(percent.text(), "70 %");
        assert!(!decrease.is_sensitive());
        assert!(increase.has_focus());
        assert!(sizes()
            .iter()
            .zip(original)
            .all(|(size, base)| *size < base));
        reset.grab_focus();
        reset.emit_clicked();
        assert_eq!(sizes(), original);
        assert_eq!(percent.text(), "100 %");
        assert!(!reset.is_sensitive());
        assert!(increase.has_focus());
        settings.popdown();
        assert_eq!(
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
            "Brouillon"
        );
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn luna_is_selectable_without_ollama_and_persists_per_persona() {
        let app = test_app("org.carnetecho.LunaChoice");
        let dir = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(dir.path()).unwrap();
        let rook = store.create("rook").unwrap();
        let kit = store.create("kit").unwrap();
        drop(store);
        for first in [true, false] {
            let w = build_window(
                &app,
                WorldStore::open(dir.path()).unwrap(),
                Some(Arc::new(FakeEngine)),
                None,
            );
            switch_conversation(&w, rook);
            if first {
                show_inventory(&w, &[] as &[&str], None);
                let luna = w
                    .models
                    .row_at_index(0)
                    .expect("Luna remains in an empty local inventory");
                w.models.select_row(Some(&luna));
                selection_warning(&app).response(gtk::ResponseType::Accept);
                find_widget(
                    w.model_scroll.parent().unwrap().upcast_ref(),
                    &|button: &gtk::Button| {
                        button.label().as_deref() == Some("Définir comme modèle préféré de Rook")
                    },
                )
                .unwrap()
                .emit_clicked();
            }
            assert_eq!(
                selected_model(&w.models).as_deref(),
                Some("Codex · Luna · Distant")
            );
            show_inventory(&w, &[MODEL, "gpt-6-luna"], None);
            assert_eq!(
                selected_model(&w.models).as_deref(),
                Some("Codex · Luna · Distant")
            );
            switch_conversation(&w, kit);
            assert_eq!(selected_model(&w.models).as_deref(), Some(MODEL));
            assert!(w.session.borrow().worker.is_none());
            close_and_release(&app, w);
        }
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn model_choices_follow_threads_then_personas_across_restart() {
        let app = test_app("org.carnetecho.ModelSelection");
        let dir = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(dir.path()).unwrap();
        let a = store.create(ROOK).unwrap();
        let b = store.create(ROOK).unwrap();
        let kit = store.create("kit").unwrap();
        drop(store);
        let path = dir.path().join("community/world.json");
        let before = std::fs::read(&path).unwrap();
        let open = || {
            build_window(
                &app,
                WorldStore::open(dir.path()).unwrap(),
                Some(Arc::new(FakeEngine)),
                None,
            )
        };
        let w = open();
        let other = "second:14b";
        show_inventory(&w, &[MODEL, other], Some(MODEL));
        w.composer.buffer().set_text("Brouillon privé");
        let choose = |i| {
            w.models
                .select_row(Some(&w.models.row_at_index(i).unwrap()))
        };
        let click = |name| {
            find_widget(
                w.model_scroll.parent().unwrap().upcast_ref(),
                &|button: &gtk::Button| button.label().as_deref() == Some(name),
            )
            .unwrap()
            .emit_clicked()
        };
        choose(1);
        switch_conversation(&w, b);
        assert_eq!(selected_model(&w.models).as_deref(), Some(MODEL));
        switch_conversation(&w, a);
        assert_eq!(selected_model(&w.models).as_deref(), Some(other));
        click("Définir comme modèle préféré de Rook");
        switch_conversation(&w, b);
        assert_eq!(selected_model(&w.models).as_deref(), Some(other));
        choose(0);
        switch_conversation(&w, kit);
        assert_eq!(selected_model(&w.models).as_deref(), Some(MODEL));
        switch_conversation(&w, a);
        assert_eq!(selected_model(&w.models).as_deref(), Some(other));
        let buffer = w.composer.buffer();
        assert_eq!(
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
            "Brouillon privé"
        );
        choose(0);
        click("Utiliser le modèle préféré");
        assert_eq!(selected_model(&w.models).as_deref(), Some(other));
        close_and_release(&app, w);
        let w = open();
        switch_conversation(&w, b);
        assert_eq!(selected_model(&w.models).as_deref(), Some(other));
        show_inventory(&w, &[MODEL], None);
        assert!(selected_model(&w.models).is_none());
        w.composer.buffer().set_text("Ne pas envoyer");
        begin_send(&w);
        assert!(w.session.borrow().worker.is_none());
        assert_eq!(std::fs::read(path).unwrap(), before);
        close_and_release(&app, w);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn model_picker_shows_both_rows_and_reserves_a_scrollbar_for_long_lists() {
        let app = test_app("org.carnetecho.LocalModelLayoutTest");
        crate::theme::install(&gtk::gdk::Display::default().unwrap());
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        let window = app.windows()[0].clone();
        let opener = find_widget(window.upcast_ref(), &|button: &gtk::ToggleButton| {
            button
                .child()
                .and_downcast::<gtk::Label>()
                .is_some_and(|label| label.text().starts_with("Local · "))
        })
        .unwrap();
        opener.emit_clicked();
        let scroll = &widgets.model_scroll;
        show_inventory(&widgets, &[MODEL, "second:14b"], Some(MODEL));
        let height = |widget: &gtk::Widget| widget.measure(gtk::Orientation::Vertical, 440).0;
        assert!(
            height(scroll.upcast_ref()) >= height(widgets.models.upcast_ref()),
            "both rows must fit even at minimum window height"
        );
        let many: Vec<_> = (0..20).map(|id| format!("model:{id}")).collect();
        show_inventory(&widgets, &many, None);
        assert!(height(scroll.upcast_ref()) < height(widgets.models.upcast_ref()));
        assert_eq!(scroll.vscrollbar_policy(), gtk::PolicyType::Automatic);
        assert!(!scroll.is_overlay_scrolling());
        assert!(selected_model(&widgets.models).is_none());
        show_inventory(&widgets, &[MODEL, "second:14b"], Some(MODEL));
        assert_eq!(scroll.vscrollbar_policy(), gtk::PolicyType::Never);
        assert!(height(scroll.upcast_ref()) >= height(widgets.models.upcast_ref()));
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display"]
    fn web_assisted_preview_and_ephemeral_sources() {
        let app = test_app("org.carnetecho.WebPreview");
        let w = build_with_engine(&app, Arc::new(WaitForCancel));
        serve_search(&w, SEARCH_RESULT);
        w.search_mode.set(SearchMode::Assisted);
        let draft = "Regarde sur internet quelle est la derniere version de python";
        let b = w.composer.buffer();
        b.set_text(draft);
        assert!(w.search.root.is_visible());
        w.search.query.buffer().set_text("Python");
        w.search.cancel.emit_clicked();
        w.web.emit_clicked();
        assert!(w.session.borrow().worker.is_none());
        assert!(w.search.root.is_visible());
        w.search.query.buffer().set_text("Python");
        w.web.emit_clicked();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !w.status.text().contains("Synthèse") && std::time::Instant::now() < deadline {
            let _ = poll_worker(&w);
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            matches!(w.session.borrow().worker.as_ref().and_then(|v|v.pending.as_ref()),Some(Pending::Web(q)) if q=="Python")
        );
        w.cancel.emit_clicked();
        wait_for_worker(&w);
        assert!(w.links.text().contains("https://example.org/ref"));
        assert_eq!(b.text(&b.start_iter(), &b.end_iter(), false), draft);
        assert!(w.session.borrow().history().is_empty());
        b.set_text("Autre question");
        assert!(w.links.text().is_empty());
        close_and_release(&app, w);
    }

    #[test]
    #[ignore = "requires a GTK display"]
    fn web_failure_and_cancel_keep_the_question_without_saving_a_turn() {
        let app = test_app("org.carnetecho.WebCancel");
        for cancel in [true, false] {
            let engine: Arc<dyn ChatEngine> = if cancel {
                Arc::new(WaitForCancel)
            } else {
                Arc::new(ContextLimitEngine)
            };
            let w = build_with_engine(&app, engine);
            w.models.select_row(w.models.row_at_index(1).as_ref());
            selection_warning(&app).response(gtk::ResponseType::Accept);
            let buffer = w.composer.buffer();
            serve_search(&w, SEARCH_RESULT);
            buffer.set_text("Question Web");
            w.web.emit_clicked();
            assert!(w.session.borrow().worker.is_some());
            if cancel {
                w.cancel.emit_clicked();
            }
            wait_for_worker(&w);
            assert_eq!(
                buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
                "Question Web"
            );
            assert!(w.session.borrow().history().is_empty());
            close_and_release(&app, w);
        }
    }

    #[test]
    #[ignore = "requires a GTK display"]
    fn web_truncation_cannot_be_extended_without_search_context() {
        let app = test_app("org.carnetecho.WebPartial");
        let w = build_with_engine(&app, Arc::new(FakeEngine));
        w.session
            .borrow_mut()
            .store
            .commit_web(
                1,
                "Q",
                "Début",
                vec!["https://example.org/ref".into()],
                true,
            )
            .unwrap();
        render_view(&w);
        assert!(w.continue_button.parent().is_none());
        w.continue_button.emit_clicked();
        assert!(w.session.borrow().worker.is_none());
        close_and_release(&app, w);
    }

    #[test]
    #[ignore = "requires a GTK display"]
    fn web_empty_search_keeps_draft_without_a_model_reply() {
        let app = test_app("org.carnetecho.WebEmpty");
        let w = build_with_engine(&app, Arc::new(FakeEngine));
        w.search_port.set(None);
        render_view(&w);
        assert!(w.web.is_sensitive());
        serve_search(&w, r#"{"results":[]}"#);
        let buffer = w.composer.buffer();
        buffer.set_text(&"é".repeat(513));
        w.web.emit_clicked();
        assert!(w.session.borrow().worker.is_none());
        assert!(w.status.text().contains("1 024"));
        buffer.set_text("Question Web");
        w.web.emit_clicked();
        wait_for_worker(&w);
        assert!(w.status.text().contains("Aucun extrait"));
        assert!(w.session.borrow().history().is_empty());
        assert_eq!(
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
            "Question Web"
        );
        close_and_release(&app, w);
    }

    fn serve_search(w: &Widgets, response: &'static str) {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        w.search_port.set(Some(server.local_addr().unwrap().port()));
        render_view(w);
        server.set_nonblocking(true).unwrap();
        thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            for (status, response) in [
                ("200 OK", "ok"),
                ("400 Bad Request", r#"{"error":"No query"}"#),
                ("200 OK", response),
            ] {
                let mut client = loop {
                    if let Ok((client, _)) = server.accept() {
                        break client;
                    }
                    if std::time::Instant::now() >= deadline {
                        return;
                    }
                    thread::sleep(Duration::from_millis(5));
                };
                client
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut reader = std::io::BufReader::new(&client);
                use std::io::BufRead;
                let mut length = 0;
                for line in reader.by_ref().lines() {
                    let Ok(line) = line else { return };
                    if line.is_empty() {
                        break;
                    }
                    if let Some(size) = line.strip_prefix("Content-Length: ") {
                        length = size.parse::<usize>().unwrap();
                    }
                }
                if length > 4096 || reader.read_exact(&mut vec![0; length]).is_err() {
                    return;
                }
                let _ = write!(
                    client,
                    "HTTP/1.1 {status}\r\nConnection: close\r\n\r\n{response}"
                );
            }
        });
    }

    const SEARCH_RESULT: &str =
        r#"{"results":[{"url":"https://example.org/ref","content":"Extrait public"}]}"#;

    #[test]
    #[ignore = "requires a GTK display"]
    fn web_question_uses_selected_model_without_history_or_implicit_search() {
        let app = test_app("org.carnetecho.WebRoutes");
        let w = build_with_engine(&app, Arc::new(FakeEngine));
        w.session
            .borrow_mut()
            .store
            .commit_pair(1, "Privé", "Secret")
            .unwrap();
        for remote in [false, true] {
            if remote {
                w.models.select_row(w.models.row_at_index(1).as_ref());
                selection_warning(&app).response(gtk::ResponseType::Accept);
            }
            serve_search(&w, SEARCH_RESULT);
            assert!(w.web.is_visible() && w.web.is_sensitive());
            w.composer.buffer().set_text("Question publique");
            w.web.emit_clicked();
            assert!(!w.web.is_sensitive());
            wait_for_worker(&w);
            let state = w.session.borrow();
            let h = state.history();
            assert_eq!(h[h.len() - 2].content, "Question publique");
            let text = &h.last().unwrap().content;
            assert!(text.contains("Extrait public") && text.contains("Question publique"));
            assert_eq!(text.contains("Message actuel :"), remote);
            assert!(
                !text.contains("Privé")
                    && !text.contains("Secret")
                    && !text.contains("example.org")
            );
            assert_eq!(
                state.store.threads()[&1].web_sources(h.len() / 2).unwrap(),
                ["https://example.org/ref"]
            );
            assert!(
                find_widget(w.transcript.upcast_ref(), &|e: &gtk::Expander| e
                    .label()
                    .is_some_and(|s| s.starts_with("Recherche Web")))
                .is_some()
            );
        }
        w.search_port.set(None);
        w.composer.buffer().set_text("Suite normale");
        w.send.emit_clicked();
        wait_for_worker(&w);
        assert!(w.session.borrow().history()[7]
            .content
            .contains("Message actuel : Suite normale"));
        close_and_release(&app, w);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn luna_warns_when_selected_then_sends_without_per_turn_confirmation() {
        let app = test_app("org.carnetecho.CodexSelectionWarning");
        let w = build_with_engine(&app, Arc::new(FakeEngine));
        w.models.select_row(w.models.row_at_index(1).as_ref());
        let dialog = selection_warning(&app);
        let disclosure = dialog
            .content_area()
            .first_child()
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap()
            .text();
        for expected in [
            "Luna utilise votre quota ChatGPT",
            "Pour le Web, OpenAI reçoit la question et les extraits sans historique",
            "Pour un envoi ordinaire, OpenAI reçoit votre message et jusqu’à trois échanges récents",
            "Le choix du modèle seul ne transmet rien",
        ] {
            assert!(disclosure.contains(expected), "{disclosure}");
        }
        dialog.response(gtk::ResponseType::Accept);
        drop(dialog);
        assert!(matches!(
            Picker::selected(&w, &w.session.borrow()),
            Some(Route::CodexLuna {})
        ));
        w.composer.buffer().set_text("Question");
        begin_send(&w);
        assert!(w.session.borrow().worker.is_some());
        wait_for_worker(&w);
        assert_eq!(w.session.borrow().history().len(), 2);
        assert!(w.session.borrow().history()[1].content.contains("Question"));
        w.composer.buffer().set_text("Deuxième message");
        begin_send(&w);
        assert!(w.session.borrow().worker.is_some(), "{}", w.status.text());
        wait_for_worker(&w);
        let state = w.session.borrow();
        assert_eq!(state.history().len(), 4);
        let reply = &state.history()[3].content;
        assert_eq!(reply.matches("Utilisateur : Question").count(), 1);
        assert_eq!(reply.matches("Deuxième message").count(), 1);
        drop(state);
        assert!(app
            .windows()
            .iter()
            .all(|window| !window.is::<gtk::Dialog>()));
        assert!(find_widget(
            w.composer.root().unwrap().upcast_ref(),
            &|label: &gtk::Label| label.is_visible()
                && label.text().contains("échanges récents, même locaux")
        )
        .is_some());
        close_and_release(&app, w);
    }
    fn selection_warning(app: &gtk::Application) -> gtk::Dialog {
        app.windows()
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Dialog>().ok())
            .unwrap()
    }
    #[test]
    #[ignore = "requires a GTK display"]
    fn cancelling_luna_selection_keeps_the_local_route() {
        let app = test_app("org.carnetecho.LunaSelectionCancel");
        let w = build_with_engine(&app, Arc::new(FakeEngine));
        w.models.select_row(w.models.row_at_index(1).as_ref());
        let dialog = selection_warning(&app);
        dialog.response(gtk::ResponseType::Cancel);
        dialog.response(gtk::ResponseType::Accept);
        drop(dialog);
        assert_eq!(
            Picker::selected(&w, &w.session.borrow()),
            Some(Route::Ollama {
                model: MODEL.into()
            })
        );
        assert_eq!(selected_model(&w.models).as_deref(), Some(MODEL));
        close_and_release(&app, w);
    }

    #[test]
    #[ignore = "requires a GTK display"]
    fn luna_continuation_sends_without_per_turn_confirmation_and_keeps_draft() {
        struct Tail;
        impl ChatEngine for Tail {
            fn reply(&self, h: &[Message], _: &AtomicBool) -> Result<String, String> {
                assert_eq!(h.len(), 1);
                assert!(h[0].content.contains("Question initiale : Question"));
                assert!(!h[0].content.contains("Privé"));
                Ok(" puis la fin.".into())
            }
        }
        let app = test_app("org.carnetecho.LunaContinuation");
        let w = with_partial_reply(&app, Arc::new(Tail));
        let b = w.composer.buffer();
        b.set_text("Privé");
        w.models.select_row(w.models.row_at_index(1).as_ref());
        selection_warning(&app).response(gtk::ResponseType::Accept);
        w.continue_button.emit_clicked();
        wait_for_worker(&w);
        assert_eq!(w.session.borrow().history().len(), 2);
        assert_eq!(
            w.session.borrow().history()[1].content,
            "Début puis la fin."
        );
        assert_eq!(b.text(&b.start_iter(), &b.end_iter(), false), "Privé");
        close_and_release(&app, w);
    }
    #[test]
    #[ignore = "requires a GTK display"]
    fn model_picker_can_close_without_choosing() {
        let app = test_app("org.carnetecho.LocalModelPickerTest");
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        let window = app.windows()[0].clone();
        let panel = widgets.model_scroll.parent().unwrap();
        let close = find_widget(&panel, &|button: &gtk::Button| {
            button.label().as_deref() == Some("Fermer")
        })
        .expect("model picker has an explicit Fermer action");
        let opener = find_widget(window.upcast_ref(), &|button: &gtk::ToggleButton| {
            button
                .child()
                .and_downcast::<gtk::Label>()
                .is_some_and(|label| label.text().starts_with("Local · "))
        })
        .expect("model picker opener");
        let label = opener.child().and_downcast::<gtk::Label>().unwrap();
        let controllers = panel
            .ancestor(gtk::ScrolledWindow::static_type())
            .unwrap()
            .parent()
            .unwrap()
            .observe_controllers();
        let keys = (0..controllers.n_items())
            .find_map(|index| {
                controllers
                    .item(index)
                    .and_downcast::<gtk::EventControllerKey>()
            })
            .expect("model picker Escape controller");
        for model in [MODEL, "test-model:1b"] {
            if model != MODEL {
                replace_models(&widgets.models, &[MODEL, model], Some(MODEL));
                assert_eq!(selected_model(&widgets.models).as_deref(), Some(MODEL));
                opener.emit_clicked();
                let row = widgets.models.row_at_index(1).unwrap();
                widgets.models.select_row(Some(&row));
                widgets.models.select_row(Some(&row));
                assert!(panel.is_visible());
                close.emit_clicked();
            }
            assert_eq!(label.text(), format!("Local · {model}"));
            assert_eq!(opener.child().as_ref(), Some(label.upcast_ref()));
            assert!(!panel.is_visible());
            opener.emit_clicked();
            assert!(panel.is_visible());
            assert!(widgets.models.selected_row().unwrap().has_focus());
            opener.emit_clicked();
            assert!(!panel.is_visible());
            opener.emit_clicked();
            close.emit_clicked();
            assert!(!panel.is_visible());
            assert!(!opener.is_active());
            assert!(opener.has_focus());
            assert_eq!(selected_model(&widgets.models).as_deref(), Some(model));
            opener.emit_clicked();
            assert!(keys.emit_by_name::<bool>(
                "key-pressed",
                &[
                    &gtk::gdk::Key::Escape,
                    &0u32,
                    &gtk::gdk::ModifierType::empty()
                ],
            ));
            assert!(!panel.is_visible());
            assert!(opener.has_focus());
            assert_eq!(selected_model(&widgets.models).as_deref(), Some(model));
        }
        close_and_release(&app, widgets);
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
    fn contact_chooser_cancels_without_writing_and_respects_blocks() {
        let app = test_app("org.carnetecho.LocalContactChooserTest");
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        let choose = || {
            widgets.new_conversation.emit_clicked();
            app.windows()
                .into_iter()
                .find_map(|w| w.downcast::<gtk::MessageDialog>().ok())
                .unwrap()
        };
        widgets.composer.buffer().set_text("Brouillon");
        choose().response(gtk::ResponseType::Cancel);
        assert_eq!(widgets.composer.buffer().char_count(), 9);
        assert_eq!(widgets.session.borrow().store.threads().len(), 1);
        choose().response(gtk::ResponseType::Other(1));
        assert_eq!(widgets.heading.text(), "Kit");
        assert_eq!(
            widgets.block_persona.label().as_deref(),
            Some("Bloquer Kit")
        );
        assert_eq!(widgets.composer.buffer().char_count(), 0);
        assert!(widgets.session.borrow().history().is_empty());
        widgets.block_persona.emit_clicked();
        let dialog = choose();
        assert!(!dialog
            .widget_for_response(gtk::ResponseType::Other(1))
            .unwrap()
            .is_sensitive());
        dialog.response(gtk::ResponseType::Other(1));
        drop(dialog);
        assert_eq!(widgets.session.borrow().store.threads().len(), 2);
        switch_conversation(&widgets, 1);
        assert_eq!(widgets.heading.text(), "Rook");
        assert!(widgets.send.is_sensitive());
        assert_eq!(widgets.composer.buffer().char_count(), 9);
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn kit_and_rook_keep_separate_drafts_speakers_and_blocks() {
        let app = test_app("org.carnetecho.LocalContactsTest");
        let dir = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(dir.path()).unwrap();
        let rook = store.create("rook").unwrap();
        let kit = store.create("kit").unwrap();
        let unknown = store.create("unavailable").unwrap();
        store
            .commit_pair(unknown, "Ancienne question", "Ancienne réponse")
            .unwrap();
        let widgets = build_window(&app, store, Some(Arc::new(FakeEngine)), None);
        let buffer = widgets.composer.buffer();
        buffer.set_text("Brouillon privé");
        switch_conversation(&widgets, kit);
        assert!(widgets.send.is_sensitive());
        assert_eq!(buffer.char_count(), 0);
        buffer.set_text("Une idée");
        widgets.send.emit_clicked();
        assert!(widgets.status.text().starts_with("Kit prépare"));
        wait_for_worker(&widgets);
        assert_eq!(
            transcript_text(&widgets.transcript),
            "Vous\nUne idée\n\nKit\nRéponse à Une idée"
        );
        switch_conversation(&widgets, rook);
        assert_eq!(
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
            "Brouillon privé"
        );
        widgets.block_persona.emit_clicked();
        assert!(!widgets.send.is_sensitive());
        switch_conversation(&widgets, kit);
        assert!(widgets.send.is_sensitive());
        switch_conversation(&widgets, unknown);
        assert!(!widgets.send.is_sensitive());
        let text = transcript_text(&widgets.transcript);
        assert!(text.contains("Ancienne réponse") && !text.contains("Rook"));
        close_and_release(&app, widgets);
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
        create_conversation(&widgets, Persona::Rook);
        widgets.composer.buffer().set_text("Premier échange");
        widgets.send.emit_clicked();
        wait_for_worker(&widgets);
        create_conversation(&widgets, Persona::Rook);
        widgets.composer.buffer().set_text("Second échange");
        widgets.send.emit_clicked();
        wait_for_worker(&widgets);
        widgets.composer.buffer().set_text("Brouillon de session");
        widgets.archive_action.emit_clicked();
        widgets.block_persona.emit_clicked();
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
    fn blocking_kit_during_continuation_rejects_late_reply_after_unblock() {
        let app = test_app("org.carnetecho.KitLateContinuation");
        let release = Arc::new(AtomicBool::new(false));
        let widgets = build_with_engine(&app, Arc::new(GatedEngine(release.clone())));
        widgets.composer.buffer().set_text("Brouillon Rook");
        create_conversation(&widgets, Persona::Kit);
        widgets
            .session
            .borrow_mut()
            .store
            .commit_reply(2, "Question Kit", "Début Kit", None, true)
            .unwrap();
        render_view(&widgets);
        widgets.composer.buffer().set_text("Brouillon Kit");
        widgets.continue_button.emit_clicked();
        assert_eq!(widgets.status.text(), "Kit prépare la suite…");
        widgets.block_persona.emit_clicked();
        apply_action(&widgets, WorldAction::Unblock("kit".into()));
        release.store(true, Ordering::Release);
        wait_for_worker(&widgets);
        let state = widgets.session.borrow();
        assert_eq!(state.history()[1].content, "Début Kit");
        assert!(state.store.threads()[&2].is_truncated(1));
        assert!(state.store.threads()[&1].history().is_empty());
        assert_eq!(state.drafts[&1], "Brouillon Rook");
        assert_eq!(state.drafts[&2], "Brouillon Kit");
        assert!(widgets.continue_button.is_sensitive());
        drop(state);
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn delayed_reply_stays_invalid_after_restore_and_unblock() {
        let app = test_app("org.carnetecho.LocalInvalidationTest");
        for action in [WorldAction::Archive(1), WorldAction::Block(Persona::Rook)] {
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
                WorldAction::Block(_) => apply_action(&widgets, WorldAction::Unblock(ROOK.into())),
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
            assert!(
                matches!(&worker.pending, Some(Pending::Send(text)) if text == "Message retardé")
            );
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
        create_conversation(&widgets, Persona::Rook);
        widgets.composer.buffer().set_text("Texte temporaire");
        begin_send(&widgets);
        assert!(!widgets.conversations.is_sensitive());
        assert!(!widgets.new_conversation.is_sensitive());
        assert!(!widgets.delete_conversation.is_visible());
        assert!(widgets.archive_action.is_sensitive());
        switch_conversation(&widgets, 1);
        create_conversation(&widgets, Persona::Rook);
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
        create_conversation(&widgets, Persona::Rook);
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
        create_conversation(&widgets, Persona::Rook);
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

    fn with_partial_reply(app: &gtk::Application, engine: Arc<dyn ChatEngine>) -> Rc<Widgets> {
        let widgets = build_with_engine(app, engine);
        widgets
            .session
            .borrow_mut()
            .store
            .commit_reply(1, "Question", "Début", None, true)
            .unwrap();
        render_view(&widgets);
        assert!(widgets.continue_button.parent().is_some());
        widgets.composer.buffer().set_text("Brouillon");
        widgets
    }

    fn assert_retryable_with_draft(widgets: &Widgets) {
        let state = widgets.session.borrow();
        assert_eq!(state.history().len(), 2);
        assert_eq!(state.history()[1].content, "Début");
        assert!(state.store.threads()[&1].is_truncated(1));
        assert!(widgets.continue_button.parent().is_some());
        assert!(widgets.continue_button.is_sensitive());
        assert!(widgets.composer.is_editable());
        let draft = widgets.composer.buffer();
        assert_eq!(
            draft.text(&draft.start_iter(), &draft.end_iter(), false),
            "Brouillon"
        );
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn continuation_preserves_reading_position_in_long_reply() {
        let app = test_app("org.carnetecho.ContinuationScrollTest");
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        let partial = "Paragraphe.\n\n".repeat(100);
        widgets
            .session
            .borrow_mut()
            .store
            .commit_reply(1, "Question", &partial, None, true)
            .unwrap();
        let settle = || {
            let deadline = std::time::Instant::now() + Duration::from_millis(500);
            while std::time::Instant::now() < deadline {
                while glib::MainContext::default().iteration(false) {}
                thread::sleep(Duration::from_millis(5));
            }
        };
        render_view(&widgets);
        settle();
        let adjustment = widgets.transcript_scroll.vadjustment();
        let position = (adjustment.upper() - adjustment.page_size()) / 2.0;
        assert!(position > 200.0);
        adjustment.set_value(position);
        widgets.continue_button.emit_clicked();
        wait_for_worker(&widgets);
        settle();
        assert!(!widgets.session.borrow().store.threads()[&1].is_truncated(1));
        assert!((adjustment.value() - position).abs() <= 2.0);
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn cancelled_continuation_keeps_partial_reply_and_draft() {
        let app = test_app("org.carnetecho.CancelContinuationTest");
        let widgets = with_partial_reply(&app, Arc::new(WaitForCancel));
        widgets.continue_button.emit_clicked();
        assert!(widgets.cancel.is_sensitive());
        widgets.cancel.emit_clicked();
        assert!(!widgets.continue_button.is_sensitive());
        wait_for_worker(&widgets);
        assert!(widgets.status.text().contains("annulée"));
        assert_retryable_with_draft(&widgets);
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn failed_continuation_keeps_partial_reply_and_draft() {
        let app = test_app("org.carnetecho.FailedContinuationTest");
        let widgets = with_partial_reply(&app, Arc::new(FailsAfterOneExchange));
        widgets.continue_button.emit_clicked();
        wait_for_worker(&widgets);
        assert!(widgets.status.text().contains("Impossible de continuer"));
        assert_retryable_with_draft(&widgets);
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn new_turn_makes_older_partial_reply_ineligible_for_continuation() {
        let app = test_app("org.carnetecho.NewTurnTest");
        let widgets = with_partial_reply(&app, Arc::new(FakeEngine));
        widgets.send.emit_clicked();
        assert!(widgets.continue_button.parent().is_none());
        wait_for_worker(&widgets);
        assert!(widgets.continue_button.parent().is_none());
        widgets.continue_button.emit_clicked();
        let state = widgets.session.borrow();
        assert!(state.worker.is_none());
        assert!(state.store.threads()[&1].is_truncated(1));
        assert_eq!(state.history().len(), 4);
        assert_eq!(state.history()[3].content, "Réponse à Brouillon");
        drop(state);
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn length_stop_continues_in_place_without_sending_the_draft() {
        struct Limited;
        impl ChatEngine for Limited {
            fn reply(&self, _: &[Message], _: &AtomicBool) -> Result<String, String> {
                unreachable!()
            }
            fn generate(
                &self,
                messages: &[Message],
                _: &AtomicBool,
                limit: ReplyLimit,
            ) -> Result<carnet_echo::community_local::GeneratedReply, String> {
                assert_eq!(messages[0].content, "Question");
                assert!(messages.iter().all(|m| !m.content.contains("Brouillon")));
                let (text, truncated, expected_limit) =
                    match messages.get(1).map(|m| m.content.as_str()) {
                        None => ("Voici :\n-", true, ReplyLimit::Detailed),
                        Some("Voici :\n-") => ("une **suite**", true, ReplyLimit::Short),
                        Some("Voici :\n- une **suite**") => (" finale", false, ReplyLimit::Short),
                        other => panic!("unexpected partial reply: {other:?}"),
                    };
                assert_eq!(limit, expected_limit);
                Ok(carnet_echo::community_local::GeneratedReply {
                    text: text.into(),
                    truncated,
                })
            }
        }
        let app = test_app("org.carnetecho.LocalContinuationTest");
        let widgets = build_with_engine(&app, Arc::new(Limited));
        let draft = widgets.composer.buffer();
        draft.set_text("Question");
        widgets.send.emit_clicked();
        wait_for_worker(&widgets);
        assert!(widgets.session.borrow().store.threads()[&1].is_truncated(1));
        assert!(widgets.status.text().contains("interrompue"));
        assert!(widgets.continue_button.parent().is_some());
        widgets.reply_limit.set_selected(0);
        draft.set_text("Brouillon");
        widgets.continue_button.emit_clicked();
        assert!(!widgets.reply_limit.is_sensitive());
        wait_for_worker(&widgets);
        assert!(widgets.status.text().contains("interrompue"));
        assert!(widgets.session.borrow().store.threads()[&1].is_truncated(1));
        assert!(widgets.continue_button.parent().is_some());
        assert!(widgets.continue_button.is_sensitive());
        widgets.continue_button.emit_clicked();
        wait_for_worker(&widgets);
        assert!(!widgets.status.text().contains("interrompue"));
        let state = widgets.session.borrow();
        assert_eq!(state.history().len(), 2);
        assert_eq!(
            state.history()[1].content,
            "Voici :\n- une **suite** finale"
        );
        assert!(!state.store.threads()[&1].is_truncated(1));
        assert!(widgets.continue_button.parent().is_none());
        assert_eq!(
            draft.text(&draft.start_iter(), &draft.end_iter(), false),
            "Brouillon"
        );
        drop(state);
        close_and_release(&app, widgets);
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
    fn long_thread_saves_and_displays_only_its_own_summary() {
        let app = test_app("org.carnetecho.LocalSummaryTest");
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        for i in 0..12 {
            widgets
                .session
                .borrow_mut()
                .store
                .commit_pair(1, &format!("Question {i}"), &"réponse ".repeat(120))
                .unwrap();
        }
        render_view(&widgets);
        widgets.composer.buffer().set_text("Et ensuite ?");
        widgets.send.emit_clicked();
        wait_for_worker(&widgets);
        let state = widgets.session.borrow();
        assert_eq!(state.history().len(), 26);
        let summary = state.store.threads()[&1]
            .summary()
            .expect("summary of earlier exchanges");
        assert!(summary.through > 0 && summary.through < 12);
        let text = summary.text.clone();
        drop(state);
        let window = app.windows()[0].clone();
        let viewer = find_widget(window.upcast_ref(), &|button: &gtk::MenuButton| {
            button
                .label()
                .is_some_and(|label| label.starts_with("Mémoire"))
        })
        .expect("thread memory viewer");
        assert!(viewer.is_visible());
        viewer.popup();
        assert!(find_widget(viewer.upcast_ref(), &|label: &gtk::Label| label
            .text()
            .contains(&text))
        .is_some());
        viewer.popdown();
        create_conversation(&widgets, Persona::Rook);
        assert!(!viewer.is_visible());
        assert!(find_widget(viewer.upcast_ref(), &|label: &gtk::Label| label
            .text()
            .contains(&text))
        .is_none());
        assert!(widgets.session.borrow().worker.is_none());
        close_and_release(&app, widgets);
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn full_store_keeps_all_exchanges_and_the_unsent_draft() {
        let app = test_app("org.carnetecho.LocalFullContextTest");
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        for _ in 0..MAX_PAIRS_PER_THREAD {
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
        assert_eq!(
            widgets.session.borrow().history().len(),
            MAX_PAIRS_PER_THREAD * 2
        );
        assert_eq!(transcript_text(&widgets.transcript), prior);
        assert_eq!(
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
            "Ne pas tronquer"
        );
        assert!(widgets
            .status
            .text()
            .contains(&format!("{MAX_PAIRS_PER_THREAD} échanges")));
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
