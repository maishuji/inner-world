use super::*;
use carnet_echo::community_local::{
    search_mode::{self, SearchMode},
    web,
};

const PROVIDER: &str = "SearXNG est un métamoteur local : il transmet votre question à des moteurs de recherche externes, sans votre historique. Ce n’est ni votre persona ni le modèle qui rédige la réponse.";

#[cfg(test)]
type MockRequest = (Arc<AtomicBool>, std::sync::mpsc::Sender<Result<(), String>>);

#[derive(Default)]
pub(super) struct Probe {
    running: RefCell<Option<Arc<AtomicBool>>>,
    modes: glib::WeakRef<gtk::ComboBoxText>,
    test: glib::WeakRef<gtk::Button>,
    status: glib::WeakRef<gtk::Label>,
    #[cfg(test)]
    mock: RefCell<Option<std::sync::mpsc::Sender<MockRequest>>>,
}

const CANCELLING: &str = "Annulation du test en cours…";

impl Probe {
    fn cancel(&self) -> bool {
        let running = self.running.borrow();
        let Some(flag) = running.as_ref() else {
            return false;
        };
        flag.store(true, Ordering::Release);
        true
    }

    fn finish(&self, w: &Widgets, message: &str) {
        self.running.take();
        let busy = w.session.borrow().worker.is_some();
        if let Some(modes) = self.modes.upgrade() {
            modes.set_sensitive(!busy);
        }
        if let Some(test) = self.test.upgrade() {
            test.set_label("Tester le service local");
            test.set_sensitive(!busy && can_test(w.search_mode.get(), w.search_invalid.get()));
        }
        if let Some(status) = self.status.upgrade() {
            status.set_label(message);
        }
    }

    fn job(
        &self,
        port: Option<u16>,
        flag: Arc<AtomicBool>,
    ) -> impl FnOnce() -> Result<(), String> + Send + 'static {
        #[cfg(test)]
        let mock = self.mock.borrow().clone();
        move || {
            #[cfg(test)]
            if let Some(mock) = mock {
                let (tx, rx) = std::sync::mpsc::channel();
                mock.send((flag, tx)).unwrap();
                return rx.recv_timeout(Duration::from_secs(10)).unwrap();
            }
            web::probe(port, &flag)
        }
    }
}

pub(super) fn connect(w: &Rc<Widgets>, panel: &gtk::Box) {
    let button = gtk::Button::with_label("Recherche Internet…");
    button.set_tooltip_text(Some(PROVIDER));
    let widgets = Rc::downgrade(w);
    button.connect_clicked(move |button| {
        if let Some(popover) = button
            .ancestor(gtk::Popover::static_type())
            .and_downcast::<gtk::Popover>()
        {
            popover.popdown();
        }
        if let Some(w) = widgets.upgrade() {
            open(&w);
        }
    });
    panel.append(&button);
}

fn paragraph(panel: &gtk::Box, text: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .xalign(0.0)
        .build();
    panel.append(&label);
    label
}

fn can_test(mode: SearchMode, invalid: bool) -> bool {
    !matches!(mode, SearchMode::Off) && !invalid
}

fn mode_index(mode: SearchMode) -> u32 {
    match mode {
        SearchMode::Off => 0,
        SearchMode::Manual => 1,
        SearchMode::Assisted => 2,
    }
}

fn idle_status(w: &Widgets) -> &'static str {
    if matches!(w.search_mode.get(), SearchMode::Off) {
        "Recherche et test désactivés. Choisissez Manuel ou Assisté pour les réactiver."
    } else if w.search_invalid.get() {
        "Port local incorrect. Faites corriger ou retirer CARNET_ECHO_SEARXNG_PORT puis relancez l’application."
    } else {
        "Service local non testé."
    }
}

pub(super) fn open(w: &Rc<Widgets>) {
    let Some(parent) = w.composer.root().and_downcast::<gtk::Window>() else {
        return;
    };
    let window = gtk::Window::builder()
        .title("Recherche Internet")
        .transient_for(&parent)
        .destroy_with_parent(true)
        .modal(true)
        .default_width(510)
        .default_height(590)
        .build();
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 10);
    panel.set_margin_top(16);
    panel.set_margin_bottom(16);
    panel.set_margin_start(16);
    panel.set_margin_end(16);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&panel)
        .build();
    window.set_child(Some(&scroll));
    let mut ancestor = w.composer.parent();
    while let Some(widget) = ancestor {
        if let Some(class) = widget
            .css_classes()
            .iter()
            .find(|c| c.starts_with("iw-zoom-"))
        {
            panel.add_css_class(class);
            break;
        }
        ancestor = widget.parent();
    }

    let modes = gtk::ComboBoxText::new();
    for name in ["Désactivé", "Manuel", "Assisté"] {
        modes.append_text(name);
    }
    modes.set_active(Some(mode_index(w.search_mode.get())));
    let caption = paragraph(&panel, "Mode de recherche");
    caption.set_mnemonic_widget(Some(&modes));
    modes.update_property(&[gtk::accessible::Property::Label("Mode de recherche")]);
    panel.append(&modes);
    let status = paragraph(&panel, idle_status(w));
    status.set_accessible_role(gtk::AccessibleRole::Status);
    let test = gtk::Button::with_label("Tester le service local");
    panel.append(&test);
    paragraph(&panel, "Le test vérifie le service local et sa réponse JSON à une requête vide, sans question ni appel au modèle. Il ne vérifie pas l’accès à Internet.");
    paragraph(&panel, PROVIDER).set_tooltip_text(Some(PROVIDER));
    paragraph(&panel, "Manuel (par défaut) : cliquez sur Web pour rechercher. Si vous envoyez une demande de recherche, vous pouvez encore choisir un envoi ordinaire.");
    paragraph(&panel, "Assisté : pendant la saisie, une demande reconnue prépare une question modifiable. Seul un clic sur Web lance la recherche.");
    paragraph(&panel, "Désactivé : aucune recherche ni aucun test. Ce réglage ne désactive pas Luna : un envoi ordinaire peut transmettre l’historique à un modèle distant.");
    if let Some(port) = w.search_port.get().filter(|_| !w.search_invalid.get()) {
        paragraph(&panel, &format!("SearXNG sur cet ordinateur, port {port}. En cas d’échec, vérifiez que le service fonctionne sur ce port et autorise le format JSON, puis relancez le test."));
    } else if !w.search_invalid.get() {
        paragraph(&panel, "SearXNG démarre à la demande dans un conteneur Docker temporaire. Une fois installé, utilisez Web ou le test directement, même après un redémarrage. Aucun téléchargement automatique.");
        paragraph(&panel, "Si le service manque : sous Debian, faites installer Docker (paquet docker.io), démarrer son service et vérifier les droits de votre compte. Si l’image manque, demandez à la personne qui gère cet ordinateur d’installer dans Docker la version exacte de l’image SearXNG prévue pour cette application. Relancez ensuite le test.");
        let command = paragraph(&panel, "Commande à vérifier puis à exécuter manuellement par la personne autorisée (téléchargement depuis Docker Hub) :\ndocker pull searxng/searxng@sha256:56b2e6d3c3d1ba7dc91d85404a84fadf9138e7ccb88bdd55571f2840390354e6");
        command.set_selectable(true);
    }
    let close = gtk::Button::with_label("Fermer");
    panel.append(&close);
    let weak_window = window.downgrade();
    close.connect_clicked(move |_| {
        if let Some(window) = weak_window.upgrade() {
            window.close();
        }
    });

    w.probe.modes.set(Some(&modes));
    w.probe.test.set(Some(&test));
    w.probe.status.set(Some(&status));
    let widgets = Rc::downgrade(w);
    window.connect_close_request(move |_| {
        if let Some(w) = widgets.upgrade() {
            w.probe.cancel();
        }
        glib::Propagation::Proceed
    });
    let widgets = Rc::downgrade(w);
    window.connect_unmap(move |_| {
        if let Some(w) = widgets.upgrade() {
            w.probe.cancel();
        }
    });
    let cancelling = w.probe.running.borrow().is_some();
    let busy = cancelling || w.session.borrow().worker.is_some();
    modes.set_sensitive(!busy);
    test.set_sensitive(!busy && can_test(w.search_mode.get(), w.search_invalid.get()));
    if cancelling {
        status.set_label(CANCELLING);
    } else if busy {
        status.set_label("Une opération est en cours. Rouvrez ces réglages après sa fin.");
    }
    modes.connect_changed({
        let widgets = Rc::downgrade(w);
        let status = status.clone();
        let test = test.clone();
        move |combo| {
            let Some(w) = widgets.upgrade() else { return };
            let previous = mode_index(w.search_mode.get());
            if combo.active() == Some(previous) {
                return;
            }
            let mode = match combo.active() {
                Some(0) => SearchMode::Off,
                Some(1) => SearchMode::Manual,
                Some(2) => SearchMode::Assisted,
                _ => return,
            };
            if w.probe.running.borrow().is_some() || w.session.borrow().worker.is_some() {
                combo.set_active(Some(previous));
                return;
            }
            if search_mode::save(&w.session.borrow().store, mode).is_err() {
                combo.set_active(Some(previous));
                status.set_label("Enregistrement impossible. Mode précédent conservé. Vérifiez les droits d’écriture et l’espace disponible.");
                return;
            }
            w.search_mode.set(mode);
            test.set_sensitive(can_test(mode, w.search_invalid.get()));
            status.set_label(idle_status(&w));
            super::search_ui::mode_changed(&w);
        }
    });
    test.connect_clicked({
        let widgets = Rc::downgrade(w);
        let modes = modes.downgrade();
        move |button| {
            let (Some(w), Some(modes)) = (widgets.upgrade(), modes.upgrade()) else { return };
            if w.probe.cancel() {
                button.set_sensitive(false);
                status.set_label(CANCELLING);
                return;
            }
            if w.session.borrow().worker.is_some() || !can_test(w.search_mode.get(), w.search_invalid.get()) {
                return;
            }
            let port = w.search_port.get();
            let cancel = Arc::new(AtomicBool::new(false));
            let flag = cancel.clone();
            let Ok(worker) = thread::Builder::new().spawn(w.probe.job(port, flag)) else {
                status.set_label("Impossible de démarrer le test. Réessayez plus tard.");
                return;
            };
            w.probe.running.replace(Some(cancel.clone()));
            modes.set_sensitive(false);
            button.set_label("Annuler le test");
            status.set_label("Vérification de SearXNG en cours…");
            let hold = w.app.hold();
            let main_status = w.status.downgrade();
            let mut worker = Some(worker);
            let widgets = widgets.clone();
            glib::timeout_add_local(POLL_INTERVAL, move || {
                if worker.as_ref().is_some_and(|job| !job.is_finished()) {
                    return glib::ControlFlow::Continue;
                }
                let _hold = &hold;
                let result = worker.take().and_then(|job| job.join().ok());
                let message = match result {
                    Some(Err(error)) if error.starts_with("Nettoyage Docker non confirmé") => {
                        if let Some(label) = main_status.upgrade() { label.set_text(&error); }
                        error
                    }
                    None => "Test interrompu. Réessayez.".to_owned(),
                    _ if cancel.load(Ordering::Acquire) => "Test annulé.".to_owned(),
                    Some(Ok(())) => "Test réussi : SearXNG a répondu localement. Accès Internet non vérifié.".to_owned(),
                    Some(Err(error)) => format!("Service indisponible : {error} Consultez l’aide ci-dessous puis réessayez."),
                };
                if let Some(w) = widgets.upgrade() { w.probe.finish(&w, &message); }
                glib::ControlFlow::Break
            });
        }
    });
    let keys = gtk::EventControllerKey::new();
    let weak = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
    window.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Offline;
    impl ChatEngine for Offline {
        fn reply(&self, _: &[Message], _: &AtomicBool) -> Result<String, String> {
            panic!("a service test must not call the model")
        }
    }

    fn dialog(
        w: &Rc<Widgets>,
    ) -> (
        gtk::Window,
        gtk::ComboBoxText,
        gtk::Label,
        gtk::Button,
        gtk::Button,
    ) {
        open(w);
        let window = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|v| v.downcast::<gtk::Window>().ok())
            .find(|v| v.is_visible() && v.title().as_deref() == Some("Recherche Internet"))
            .unwrap();
        let scroll = window
            .child()
            .unwrap()
            .downcast::<gtk::ScrolledWindow>()
            .unwrap();
        let panel = scroll.child().unwrap().first_child().unwrap();
        assert!(panel.has_css_class("iw-zoom-150"));
        let modes = panel
            .first_child()
            .unwrap()
            .next_sibling()
            .unwrap()
            .downcast::<gtk::ComboBoxText>()
            .unwrap();
        let status = modes
            .next_sibling()
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(status.accessible_role(), gtk::AccessibleRole::Status);
        let test = status.next_sibling().unwrap().downcast().unwrap();
        let close = panel.last_child().unwrap().downcast().unwrap();
        (window, modes, status, test, close)
    }

    #[test]
    #[ignore = "requires GTK display; run individually"]
    fn reopening_waits_for_cleanup_then_allows_retry() {
        gtk::init().unwrap();
        let app = gtk::Application::builder()
            .application_id("org.carnetecho.ProbeTest")
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gtk::gio::Cancellable>).unwrap();
        let w = build_with_engine(&app, Arc::new(Offline));
        w.search_mode.set(SearchMode::Manual);
        w.search_invalid.set(false);
        w.composer.parent().unwrap().add_css_class("iw-zoom-150");
        let (tx, rx) = std::sync::mpsc::channel();
        w.probe.mock.replace(Some(tx));
        let (mut window, mut modes, mut status, mut test, mut close) = dialog(&w);
        let warning = "Nettoyage Docker non confirmé : vérifiez le service.";
        for (i, expected) in [
            "Test annulé.",
            warning,
            "Test réussi",
            "Service indisponible : panne",
            "Test annulé.",
        ]
        .into_iter()
        .enumerate()
        {
            test.emit_clicked();
            let (flag, finish) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(!modes.is_sensitive());
            if i < 2 {
                close.emit_clicked();
                assert!(!window.is_visible());
                assert!(flag.load(Ordering::Acquire));
                (window, modes, status, test, close) = dialog(&w);
            } else if i == 4 {
                test.emit_clicked();
                assert!(flag.load(Ordering::Acquire));
            }
            if i < 2 || i == 4 {
                assert_eq!(status.text(), "Annulation du test en cours…");
                assert!(!test.is_sensitive() && !modes.is_sensitive() && close.is_sensitive());
                modes.set_active(Some(0));
                assert_eq!(modes.active(), Some(1));
                test.emit_clicked();
            }
            if i == 0 {
                let controllers = window.observe_controllers();
                assert!((0..controllers.n_items())
                    .filter_map(|i| controllers
                        .item(i)
                        .and_downcast::<gtk::EventControllerKey>())
                    .any(|keys| keys.emit_by_name::<bool>(
                        "key-pressed",
                        &[
                            &gtk::gdk::Key::Escape,
                            &0u32,
                            &gtk::gdk::ModifierType::empty()
                        ]
                    )));
                assert!(!window.is_visible());
                (window, modes, status, test, close) = dialog(&w);
                assert_eq!(status.text(), "Annulation du test en cours…");
                assert!(!test.is_sensitive() && !modes.is_sensitive());
            }
            assert!(close.grab_focus());
            finish
                .send(match i {
                    1 => Err(warning.into()),
                    3 => Err("panne".into()),
                    _ => Ok(()),
                })
                .unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while !modes.is_sensitive() {
                assert!(std::time::Instant::now() < deadline);
                glib::MainContext::default().iteration(false);
                thread::sleep(Duration::from_millis(2));
            }
            assert!(status.text().starts_with(expected), "{}", status.text());
            if i == 1 {
                assert_eq!(w.status.text(), warning);
            }
            assert!(test.is_sensitive() && close.is_focus());
            assert!(rx.try_recv().is_err());
        }
        close.emit_clicked();
        drop((window, modes, status, test, close));
        app.windows()[0].close();
    }

    #[test]
    fn disabled_or_invalid_search_never_allows_a_probe() {
        assert!(!can_test(SearchMode::Off, false));
        for mode in [SearchMode::Manual, SearchMode::Assisted] {
            assert!(!can_test(mode, true));
            assert!(can_test(mode, false));
        }
    }
}
