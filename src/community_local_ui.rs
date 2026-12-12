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

#[derive(Default)]
struct Session {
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
    transcript: gtk::TextView,
    composer: gtk::TextView,
    send: gtk::Button,
    cancel: gtk::Button,
    new_conversation: gtk::Button,
    status: gtk::Label,
    session: Rc<RefCell<Session>>,
    engine: Arc<dyn ChatEngine>,
}

pub(crate) fn build(app: &gtk::Application) {
    build_with_engine(app, Arc::new(Ollama));
}

fn build_with_engine(app: &gtk::Application, engine: Arc<dyn ChatEngine>) -> Rc<Widgets> {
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

    let heading = gtk::Label::new(Some("Rook — rituel du quotidien"));
    heading.set_xalign(0.0);
    heading.add_css_class("title-2");
    layout.append(&heading);
    let disclosure = gtk::Label::new(Some(&format!(
        "Rook est une persona artificielle, pas une personne réelle. Modèle local : {MODEL} via Ollama. Cette conversation reste en mémoire de session et sera perdue à la fermeture. Aucune bibliothèque Carnet Echo ni aucun fournisseur distant n’est utilisé. Rien n’est envoyé avant que vous choisissiez Envoyer."
    )));
    disclosure.set_wrap(true);
    disclosure.set_xalign(0.0);
    layout.append(&disclosure);
    let interest = gtk::Label::new(Some(
        "Rook s’intéresse aux petits rituels du quotidien ; vous pouvez écrire librement.",
    ));
    interest.set_xalign(0.0);
    layout.append(&interest);

    let transcript_label = gtk::Label::new(Some("Conversation"));
    transcript_label.set_xalign(0.0);
    layout.append(&transcript_label);
    let transcript = gtk::TextView::new();
    transcript.set_editable(false);
    transcript.set_cursor_visible(false);
    transcript.set_wrap_mode(gtk::WrapMode::WordChar);
    transcript.update_property(&[gtk::accessible::Property::Label(
        "Transcription de la conversation",
    )]);
    layout.append(&scroll(&transcript, 250));

    let composer_label = gtk::Label::new(Some("Votre message"));
    composer_label.set_xalign(0.0);
    layout.append(&composer_label);
    let composer = gtk::TextView::new();
    composer.set_wrap_mode(gtk::WrapMode::WordChar);
    composer.set_accepts_tab(false);
    composer.update_property(&[gtk::accessible::Property::Label("Composer un message")]);
    layout.append(&scroll(&composer, 110));

    let status = gtk::Label::new(Some("Votre message n’a pas été envoyé."));
    status.set_wrap(true);
    status.set_xalign(0.0);
    layout.append(&status);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let send = gtk::Button::with_label("Envoyer");
    send.update_property(&[gtk::accessible::Property::Label(
        "Envoyer le message à Rook",
    )]);
    let cancel = gtk::Button::with_label("Annuler");
    cancel.update_property(&[gtk::accessible::Property::Label(
        "Annuler la génération en cours",
    )]);
    cancel.set_sensitive(false);
    let new_conversation = gtk::Button::with_label("Nouvelle conversation");
    new_conversation.update_property(&[gtk::accessible::Property::Label(
        "Effacer et commencer une nouvelle conversation",
    )]);
    let quit = gtk::Button::with_label("Quitter");
    quit.update_property(&[gtk::accessible::Property::Label("Quitter Carnet Echo")]);
    actions.append(&send);
    actions.append(&cancel);
    actions.append(&new_conversation);
    actions.append(&quit);
    layout.append(&actions);
    window.set_child(Some(&layout));

    let widgets = Rc::new(Widgets {
        app: app.clone(),
        transcript,
        composer: composer.clone(),
        send: send.clone(),
        cancel: cancel.clone(),
        new_conversation: new_conversation.clone(),
        status,
        session: Rc::new(RefCell::new(Session::default())),
        engine,
    });
    send.connect_clicked({
        let widgets = Rc::downgrade(&widgets);
        move |_| {
            if let Some(widgets) = widgets.upgrade() {
                begin_send(&widgets);
            }
        }
    });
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
                clear_session(&widgets);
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
    window.present();
    widgets
}

fn scroll(child: &impl IsA<gtk::Widget>, height: i32) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(child)
        .vexpand(true)
        .min_content_height(height)
        .build()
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
    state.generation = state.generation.wrapping_add(1);
    let request_id = state.generation;
    state.pending = Some(text.clone());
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
            let result = engine.reply(&history, &worker_cancel);
            let _ = sender.send((request_id, result));
        });
    if spawn_result.is_err() {
        widgets
            .status
            .set_text("Impossible de démarrer la requête locale. Votre texte est conservé.");
        return;
    }
    state.worker = Some(Worker {
        request_id,
        cancel,
        receiver,
        _application_hold: application_hold,
    });
    widgets.composer.set_editable(false);
    widgets.send.set_sensitive(false);
    widgets.cancel.set_sensitive(true);
    widgets.new_conversation.set_sensitive(false);
    widgets.status.set_text("Rook prépare une réponse locale…");
}

fn cancel_request(widgets: &Widgets, message: &str) {
    let state = &mut *widgets.session.borrow_mut();
    if let Some(worker) = &state.worker {
        worker.cancel.store(true, Ordering::Relaxed);
        state.generation = state.generation.wrapping_add(1);
        widgets.status.set_text(message);
        widgets.cancel.set_sensitive(false);
        widgets.new_conversation.set_sensitive(false);
    }
}

fn close_session(widgets: &Widgets) {
    let mut state = widgets.session.borrow_mut();
    state.closed = true;
    state.generation = state.generation.wrapping_add(1);
    state.messages.clear();
    state.pending = None;
    if let Some(worker) = &state.worker {
        worker.cancel.store(true, Ordering::Relaxed);
    }
    widgets.transcript.buffer().set_text("");
    widgets.composer.buffer().set_text("");
    widgets.composer.set_editable(false);
    widgets.send.set_sensitive(false);
    widgets.cancel.set_sensitive(false);
    widgets.new_conversation.set_sensitive(false);
}

fn clear_session(widgets: &Widgets) {
    let mut state = widgets.session.borrow_mut();
    state.messages.clear();
    state.pending = None;
    state.generation = state.generation.wrapping_add(1);
    if let Some(worker) = &state.worker {
        worker.cancel.store(true, Ordering::Relaxed);
    }
    widgets.transcript.buffer().set_text("");
    widgets.composer.buffer().set_text("");
    widgets.status.set_text(if state.worker.is_some() {
        "Conversation effacée ; attente de l’arrêt de la requête avant un nouvel envoi."
    } else {
        "Nouvelle conversation. Rien n’a été envoyé."
    });
    widgets.send.set_sensitive(state.worker.is_none());
    widgets.cancel.set_sensitive(false);
    widgets
        .new_conversation
        .set_sensitive(state.worker.is_none());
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
                    state.messages.push(Message { role: Role::User, content: user_text });
                    state.messages.push(Message { role: Role::Assistant, content: reply });
                    render_transcript(&widgets.transcript, &state.messages);
                    widgets.composer.buffer().set_text("");
                    widgets.status.set_text("Réponse locale terminée. Cette session n’est pas enregistrée.");
                }
            }
            Err(error) => widgets.status.set_text(&format!(
                "Impossible d’obtenir une réponse locale : {error}. Votre texte est conservé ; corrigez le problème ou commencez une nouvelle conversation."
            )),
        }
    }
    let idle = state.worker.is_none();
    widgets.composer.set_editable(idle && !state.closed);
    widgets.send.set_sensitive(idle && !state.closed);
    widgets.cancel.set_sensitive(false);
    widgets
        .new_conversation
        .set_sensitive(idle && !state.closed);
    if state.closed {
        glib::ControlFlow::Break
    } else {
        glib::ControlFlow::Continue
    }
}

fn render_transcript(view: &gtk::TextView, messages: &[Message]) {
    let rendered = messages
        .iter()
        .map(|message| {
            let speaker = match message.role {
                Role::User => "Vous",
                Role::Assistant => "Rook",
            };
            format!("{speaker} : {}", message.content)
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    view.buffer().set_text(&rendered);
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn explicit_send_displays_only_the_completed_user_and_assistant_pair() {
        let app = test_app("org.carnetecho.LocalSendTest");
        let widgets = build_with_engine(&app, Arc::new(FakeEngine));
        widgets.composer.buffer().set_text("Mon rituel du matin");
        begin_send(&widgets);
        assert!(widgets.session.borrow().messages.is_empty());
        wait_for_worker(&widgets);
        let state = widgets.session.borrow();
        assert_eq!(state.messages.len(), 2);
        assert_eq!(state.messages[0].content, "Mon rituel du matin");
        assert_eq!(state.messages[1].content, "Réponse à Mon rituel du matin");
        assert!(widgets
            .transcript
            .buffer()
            .text(
                &widgets.transcript.buffer().start_iter(),
                &widgets.transcript.buffer().end_iter(),
                false,
            )
            .contains("Rook : Réponse à Mon rituel du matin"));
    }

    #[test]
    #[ignore = "requires a GTK display; run individually with DISPLAY available"]
    fn clear_cancels_worker_and_discards_its_late_reply() {
        let app = test_app("org.carnetecho.LocalClearTest");
        let widgets = build_with_engine(&app, Arc::new(WaitForCancel));
        widgets.composer.buffer().set_text("Texte temporaire");
        begin_send(&widgets);
        clear_session(&widgets);
        wait_for_worker(&widgets);
        let state = widgets.session.borrow();
        assert!(state.messages.is_empty());
        assert!(state.pending.is_none());
        assert_eq!(
            widgets.composer.buffer().text(
                &widgets.composer.buffer().start_iter(),
                &widgets.composer.buffer().end_iter(),
                false,
            ),
            ""
        );
        assert_eq!(
            widgets.transcript.buffer().text(
                &widgets.transcript.buffer().start_iter(),
                &widgets.transcript.buffer().end_iter(),
                false,
            ),
            ""
        );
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
    fn cancel_button_discards_queued_success_then_new_conversation_clears_session() {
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
        let buffer = widgets.transcript.buffer();
        let previous = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        widgets.composer.buffer().set_text("Brouillon à préserver");
        widgets.send.emit_clicked();
        wait_for_worker(&widgets);
        assert_eq!(widgets.session.borrow().messages.len(), 2);
        assert_eq!(
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
            previous
        );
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
