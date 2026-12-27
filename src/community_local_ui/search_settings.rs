use super::*;
use carnet_echo::community_local::{
    search_mode::{self, SearchMode},
    web,
};

const PROVIDER: &str = "SearXNG est un métamoteur local : il transmet votre question à des moteurs de recherche externes, sans votre historique. Ce n’est ni votre persona ni le modèle qui rédige la réponse.";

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

    let running = Rc::new(RefCell::new(None::<Arc<AtomicBool>>));
    let cancellation = running.clone();
    window.connect_hide(move |_| {
        if let Some(cancel) = cancellation.borrow().as_ref() {
            cancel.store(true, Ordering::Release);
        }
    });
    let busy = w.session.borrow().worker.is_some();
    modes.set_sensitive(!busy);
    test.set_sensitive(!busy && can_test(w.search_mode.get(), w.search_invalid.get()));
    if busy {
        status.set_label("Une opération est en cours. Rouvrez ces réglages après sa fin.");
    }
    modes.connect_changed({
        let widgets = Rc::downgrade(w);
        let running = running.clone();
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
            if running.borrow().is_some() || w.session.borrow().worker.is_some() {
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
            if let Some(cancel) = running.borrow().as_ref() {
                cancel.store(true, Ordering::Release);
                button.set_sensitive(false);
                status.set_label("Annulation en cours…");
                return;
            }
            let (Some(w), Some(modes)) = (widgets.upgrade(), modes.upgrade()) else { return };
            if w.session.borrow().worker.is_some() || !can_test(w.search_mode.get(), w.search_invalid.get()) {
                return;
            }
            let port = w.search_port.get();
            let cancel = Arc::new(AtomicBool::new(false));
            let flag = cancel.clone();
            let Ok(worker) = thread::Builder::new().spawn(move || web::probe(port, &flag)) else {
                status.set_label("Impossible de démarrer le test. Réessayez plus tard.");
                return;
            };
            running.replace(Some(cancel.clone()));
            modes.set_sensitive(false);
            button.set_label("Annuler le test");
            status.set_label("Vérification de SearXNG en cours…");
            let hold=w.app.hold();
            let main_status=w.status.downgrade();
            let mut worker = Some(worker);
            let running = running.clone();
            let button = button.downgrade();
            let status = status.downgrade();
            let modes = modes.downgrade();
            glib::timeout_add_local(POLL_INTERVAL, move || {
                if worker.as_ref().is_some_and(|job| !job.is_finished()) {
                    return glib::ControlFlow::Continue;
                }
                let _hold=&hold;
                let result = worker.take().and_then(|job| job.join().ok());
                running.take();
                if let Some(Err(error))=&result {
                    if error.starts_with("Nettoyage Docker non confirmé") {
                        if let Some(label)=main_status.upgrade(){label.set_text(error);}
                        if let Some(label)=status.upgrade(){label.set_label(error);}
                        if let Some(button)=button.upgrade(){button.set_sensitive(true);button.set_label("Tester le service local");}
                        if let Some(modes)=modes.upgrade(){modes.set_sensitive(true);}
                        return glib::ControlFlow::Break;
                    }
                }
                if let (Some(button), Some(status), Some(modes)) = (button.upgrade(), status.upgrade(), modes.upgrade()) {
                    modes.set_sensitive(true);
                    button.set_sensitive(true);
                    button.set_label("Tester le service local");
                    if cancel.load(Ordering::Acquire) {
                        status.set_label("Test annulé.");
                    } else {
                        match result {
                            Some(Ok(())) => status.set_label("Test réussi : SearXNG a répondu localement. Accès Internet non vérifié."),
                            Some(Err(message)) => status.set_label(&format!("Service indisponible : {message} Consultez l’aide ci-dessous puis réessayez.")),
                            None => status.set_label("Test interrompu. Réessayez."),
                        }
                    }
                }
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

    #[test]
    fn disabled_or_invalid_search_never_allows_a_probe() {
        assert!(!can_test(SearchMode::Off, false));
        for mode in [SearchMode::Manual, SearchMode::Assisted] {
            assert!(!can_test(mode, true));
            assert!(can_test(mode, false));
        }
    }
}
