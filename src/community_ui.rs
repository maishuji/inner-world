use carnet_echo::community::{
    actions::DailyRitualsDeliveryOutcome,
    actions::{self, ContactControl, ContactControlsView, SyntheticNickname},
    disclosure::{StubOutcome, StubTrial},
    introductions::{
        self, IntroductionDecision, IntroductionIntent, IntroductionState, IntroductionView,
    },
    permissions::{PersonaBlock, PersonaPolicy, Policy},
    scripted::{self, ScenarioCommand, ScenarioPaths, ScenarioStatus, ScenarioView, ScriptedReply},
    thread::{SuppliedReply, Thread},
    ContactBlocks,
};
use gtk::prelude::*;
use std::{cell::RefCell, path::Path, rc::Rc, time::SystemTime};

const STORE_NAME: &str = "community-demo-thread.json";
const POLICY_NAME: &str = "community-demo-permissions.json";
const PERSONA_ID: &str = "persona:synthetic-01";
const NICKNAME: &str = "Rook";
const SCRIPTED_STORE_NAME: &str = "community-scripted.json";

fn scripted_paths(policy: &Path, thread: &Path) -> ScenarioPaths {
    ScenarioPaths {
        policy: policy.to_owned(),
        thread: thread.to_owned(),
        scenario: thread.with_file_name(SCRIPTED_STORE_NAME),
    }
}

fn scripted_status(view: &ScenarioView) -> String {
    let state = match view.status {
        ScenarioStatus::Idle => "Inactif",
        ScenarioStatus::Pending => "En attente — aucun contenu affiché",
        ScenarioStatus::Displayed => "Critique constructive affichée",
        ScenarioStatus::Suppressed => "Réponse supprimée par la politique",
        ScenarioStatus::Stopped => "Essai arrêté",
        ScenarioStatus::DangerHelp => "Aide pratique affichée — aucune détection",
    };
    format!("Essai {} — {state}", view.trial)
}

fn scripted_error(error: std::io::Error) -> String {
    format!("État du scénario incertain après l’erreur ({error}). État rechargé ; aucun contenu en attente n’a été affiché automatiquement.")
}

fn scripted_projection(view: &ScenarioView) -> (String, &'static str, &'static str) {
    let persona = if view.status == ScenarioStatus::Displayed {
        view.persona_text.unwrap_or("")
    } else {
        ""
    };
    (scripted_status(view), persona, view.guidance.unwrap_or(""))
}

fn render_scripted_view(
    view: &ScenarioView,
    status: &gtk::Label,
    content: &gtk::Label,
    guidance: &gtk::Label,
    restart: &gtk::Button,
) {
    let (state, persona, help) = scripted_projection(view);
    status.set_text(&state);
    content.set_text(persona);
    guidance.set_text(help);
    restart.set_sensitive(!matches!(
        view.status,
        ScenarioStatus::Idle | ScenarioStatus::Pending
    ));
}

fn apply_scripted_monotonic(
    paths: &ScenarioPaths,
    current: Option<&ScenarioView>,
    command: ScenarioCommand,
) -> std::io::Result<ScenarioView> {
    let revision = match current {
        Some(view) => view.revision.clone(),
        None => scripted::inspect(paths, SystemTime::now())?.revision,
    };
    scripted::apply(paths, &revision, command, SystemTime::now())
}

fn introduction_status(state: IntroductionState) -> &'static str {
    match state {
        IntroductionState::NotOffered => "Aucune introduction consultée.",
        IntroductionState::Pending => {
            "Introduction consultée ; réponse du propriétaire en attente."
        }
        IntroductionState::Accepted => "Introduction acceptée.",
        IntroductionState::Declined => "Introduction refusée.",
        IntroductionState::Suppressed => "Introduction indisponible selon l’état actuel des accès.",
    }
}

fn utc_deadline_text(deadline: SystemTime) -> String {
    let (seconds, nanos) = match deadline.duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => match i64::try_from(duration.as_secs()) {
            Ok(seconds) => (seconds, duration.subsec_nanos()),
            Err(_) => return "date UTC hors plage représentable".into(),
        },
        Err(error) => {
            let duration = error.duration();
            let Ok(seconds) = i64::try_from(duration.as_secs()) else {
                return "date UTC hors plage représentable".into();
            };
            if duration.subsec_nanos() == 0 {
                let Some(seconds) = seconds.checked_neg() else {
                    return "date UTC hors plage représentable".into();
                };
                (seconds, 0)
            } else {
                let Some(seconds) = seconds.checked_neg().and_then(|value| value.checked_sub(1))
                else {
                    return "date UTC hors plage représentable".into();
                };
                (seconds, 1_000_000_000 - duration.subsec_nanos())
            }
        }
    };
    chrono::DateTime::<chrono::Utc>::from_timestamp(seconds, nanos)
        .map(|date| date.to_rfc3339())
        .unwrap_or_else(|| "date UTC hors plage représentable".into())
}

fn introduction_terms(view: &IntroductionView) -> String {
    let kit = &view.subject;
    match &kit.policy {
        None => "En cas d’acceptation : Kit sera admis avec publication autorisée et interruption non autorisée. Aucune conversation n’est créée.".into(),
        Some(policy) => {
            let post = if policy.may_post { "autorisée" } else { "non autorisée" };
            let interrupt = if policy.may_interrupt { "autorisée" } else { "non autorisée" };
            let block = match policy.block {
                PersonaBlock::None => "aucun".to_owned(),
                PersonaBlock::Indefinitely => "indéfini".to_owned(),
                PersonaBlock::Until(deadline) => format!("jusqu’au {} (UTC)", utc_deadline_text(deadline)),
            };
            format!("En cas d’acceptation, seule l’admission de Kit change. Son nom affiché « {} », publication {post}, interruption {interrupt} et blocage {block} sont conservés. Aucune conversation n’est créée.", policy.nickname)
        }
    }
}

fn decide_introduction(
    directory: &Path,
    displayed: &mut Option<IntroductionIntent>,
    decision: IntroductionDecision,
) -> std::io::Result<IntroductionView> {
    let intent = displayed.take().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Aucune intention affichée ; consultez à nouveau l’introduction.",
        )
    })?;
    introductions::decide(directory, &intent, decision, SystemTime::now())
}

fn error_text(error: std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => {
            "Persona non admise ou bloquée, blocage modifié ou accès refusé : action impossible. Vérifiez les droits d’écriture du dossier choisi et la politique.".into()
        }
        std::io::ErrorKind::WouldBlock => {
            "Le fil ou la politique est utilisé par un autre processus coopératif. Fermez l’autre fenêtre puis réessayez.".into()
        }
        std::io::ErrorKind::InvalidData => {
            "Le fichier du fil de démonstration est invalide. Préservez-le ou choisissez un autre dossier temporaire.".into()
        }
        _ => format!("Impossible d’accéder au fil de démonstration : {error}. Vérifiez les droits d’écriture du dossier choisi."),
    }
}

fn policy_error(error: std::io::Error) -> String {
    format!("Impossible de charger ou mettre à jour la politique ({error}). Le fil reste fermé ; réessayez après vérification du fichier et de son accès.")
}

fn contact_controls_summary(view: &ContactControlsView) -> String {
    let Some(policy) = view.policy() else {
        return format!(
            "Persona stable : {}. Aucun réglage disponible.",
            view.persona_id()
        );
    };
    let posting = if policy.may_post {
        "autorisée"
    } else {
        "désactivée"
    };
    let interruption = if policy.may_interrupt {
        "autorisée"
    } else {
        "désactivée"
    };
    let block = match policy.block {
        PersonaBlock::None => "aucun blocage".to_owned(),
        PersonaBlock::Indefinitely => "blocage indéfini".to_owned(),
        PersonaBlock::Until(deadline) => {
            format!("bloquée jusqu’au {} (UTC)", utc_deadline_text(deadline))
        }
    };
    format!(
        "Persona stable : {}\nNom affiché : {}\nPublication : {posting}\nInterruption : {interruption}\nBlocage : {block}",
        view.persona_id(),
        policy.nickname
    )
}

fn allowed(policy: &Policy) -> bool {
    policy.allows_daily_rituals_thread(SystemTime::now(), &ContactBlocks::default())
}

fn change_interest(
    policy_path: &Path,
    displayed: &actions::InterestSelection,
    enabled: bool,
) -> std::io::Result<actions::InterestSelection> {
    actions::set_daily_rituals_approval(policy_path, displayed, enabled)
}

type ScriptedReload = Rc<dyn Fn()>;
type DeferredScriptedReload = Rc<RefCell<Option<ScriptedReload>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FollowUpAvailability {
    prepare: bool,
    receive: bool,
}

fn follow_up_availability(
    thread_loaded: bool,
    permitted: bool,
    can_post: bool,
    blocked: bool,
    slot_filled: bool,
    pending_id: Option<u64>,
    scenario_status: Option<ScenarioStatus>,
) -> FollowUpAvailability {
    let safe_scenario = scenario_status.is_some_and(|status| {
        !matches!(status, ScenarioStatus::Stopped | ScenarioStatus::DangerHelp)
    });
    let available = thread_loaded && permitted && safe_scenario && !blocked && !slot_filled;
    FollowUpAvailability {
        prepare: available && can_post && pending_id.is_none(),
        receive: available && pending_id.is_some(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ThreadVisibility {
    content: bool,
    replies: bool,
    discard: bool,
}

fn thread_visibility(
    thread_loaded: bool,
    permitted: bool,
    blocked: bool,
    replied: bool,
) -> ThreadVisibility {
    let content = thread_loaded && permitted && !blocked;
    ThreadVisibility {
        content,
        replies: content && !replied,
        discard: content,
    }
}

#[derive(Clone)]
struct FollowUpRefresh {
    paths: ScenarioPaths,
    policy_path: std::path::PathBuf,
    thread_path: std::path::PathBuf,
    thread: Rc<RefCell<Option<Thread>>>,
    displayed_id: Rc<std::cell::Cell<Option<u64>>>,
    scripted_view: Rc<RefCell<Option<ScenarioView>>>,
    scripted_status: gtk::Label,
    scripted_content: gtk::Label,
    scripted_guidance: gtk::Label,
    scripted_restart: gtk::glib::WeakRef<gtk::Button>,
    persona: gtk::Label,
    opening: gtk::Label,
    reply_label: gtk::Label,
    status: gtk::Label,
    replies: [gtk::Button; 3],
    follow_up: gtk::Label,
    prepare: gtk::glib::WeakRef<gtk::Button>,
    receive: gtk::glib::WeakRef<gtk::Button>,
    discard: gtk::Button,
    admit: gtk::Button,
    block_intent: Rc<std::cell::Cell<bool>>,
    block: gtk::Button,
    contact_controls: gtk::Button,
    displayed_controls: Rc<RefCell<Option<ContactControlsView>>>,
    settings: Rc<RefCell<Option<PersonaPolicy>>>,
    interest: Rc<RefCell<Option<actions::InterestSelection>>>,
    interest_status: gtk::Label,
    enable_interest: gtk::Button,
    disable_interest: gtk::Button,
}

fn refresh_follow_up_projection(refresh: &FollowUpRefresh) {
    let scenario_status = match scripted::inspect(&refresh.paths, SystemTime::now()) {
        Ok(view) => {
            let status = view.status;
            let (state, persona, guidance) = scripted_projection(&view);
            refresh.scripted_status.set_text(&state);
            refresh.scripted_content.set_text(persona);
            refresh.scripted_guidance.set_text(guidance);
            *refresh.scripted_view.borrow_mut() = Some(view);
            Some(status)
        }
        Err(error) => {
            *refresh.scripted_view.borrow_mut() = None;
            refresh.scripted_status.set_text(&scripted_error(error));
            refresh.scripted_content.set_text("");
            refresh.scripted_guidance.set_text("");
            None
        }
    };
    let interest_selection = actions::inspect_interest(&refresh.policy_path);
    let interest_enabled = match interest_selection {
        Ok(selection) => {
            let enabled = selection.enabled();
            refresh
                .interest_status
                .set_text(interest_status(Some(&selection)));
            refresh.enable_interest.set_sensitive(!enabled);
            refresh.disable_interest.set_sensitive(enabled);
            *refresh.interest.borrow_mut() = Some(selection);
            enabled
        }
        Err(error) => {
            *refresh.interest.borrow_mut() = None;
            refresh.interest_status.set_text(&policy_error(error));
            refresh.enable_interest.set_sensitive(false);
            refresh.disable_interest.set_sensitive(false);
            false
        }
    };
    let (pending_id, queue_inspected) =
        match actions::inspect_daily_rituals_post(&refresh.policy_path) {
            Ok(id) => (id, true),
            Err(_) => (None, false),
        };
    refresh.displayed_id.set(pending_id);
    let policy = Policy::load(&refresh.policy_path).ok();
    let controls = actions::inspect_contact_controls(&refresh.policy_path).ok();
    let current = controls
        .as_ref()
        .and_then(|view| view.policy().cloned())
        .or_else(|| {
            policy
                .as_ref()
                .and_then(|policy| policy.get(PERSONA_ID).cloned())
        });
    *refresh.displayed_controls.borrow_mut() = controls;
    *refresh.settings.borrow_mut() = current.clone();
    let permitted = interest_enabled && policy.as_ref().is_some_and(allowed);
    let blocked = current
        .as_ref()
        .is_some_and(|settings| actively_blocked(settings.block, SystemTime::now()));
    let thread = if permitted {
        actions::inspect_existing_thread(
            &refresh.policy_path,
            &refresh.thread_path,
            SystemTime::now(),
        )
        .ok()
    } else {
        None
    };
    *refresh.thread.borrow_mut() = thread.clone();
    let thread_loaded = thread.is_some() && scenario_status.is_some() && queue_inspected;
    let visibility = thread_visibility(
        thread_loaded,
        permitted,
        blocked,
        thread.as_ref().is_some_and(|thread| thread.reply.is_some()),
    );
    let (Some(prepare_button), Some(receive_button)) =
        (refresh.prepare.upgrade(), refresh.receive.upgrade())
    else {
        return;
    };
    display_thread(
        thread.as_ref().filter(|_| visibility.content),
        &ThreadWidgets {
            persona: &refresh.persona,
            opening: &refresh.opening,
            reply_label: &refresh.reply_label,
            status: &refresh.status,
            follow_up: &refresh.follow_up,
            prepare_follow_up: &prepare_button,
            receive_follow_up: &receive_button,
            replies: &refresh.replies,
        },
        blocked,
        current.as_ref(),
    );
    if !visibility.content {
        refresh.opening.set_text("");
        refresh.reply_label.set_text("");
        refresh.follow_up.set_text("");
        if !interest_enabled {
            refresh
                .status
                .set_text("Rituels désactivés : le fil synthétique conservé est masqué.");
        } else if !permitted {
            refresh
                .status
                .set_text("Accès au fil fermé selon la politique actuelle.");
        }
    }
    for reply in &refresh.replies {
        reply.set_sensitive(visibility.replies);
    }
    refresh.discard.set_sensitive(visibility.discard);
    let can_admit = policy.is_some() && current.as_ref().is_none_or(|settings| !settings.admitted);
    refresh.admit.set_visible(can_admit);
    refresh.admit.set_sensitive(can_admit);
    let slot_filled = thread
        .as_ref()
        .is_some_and(|thread| thread.follow_up().is_some());
    let availability = follow_up_availability(
        thread_loaded,
        permitted,
        current.as_ref().is_some_and(|settings| settings.may_post),
        blocked,
        slot_filled,
        pending_id,
        scenario_status.filter(|_| queue_inspected),
    );
    if let Some(prepare) = refresh.prepare.upgrade() {
        prepare.set_sensitive(availability.prepare);
    }
    if let Some(receive) = refresh.receive.upgrade() {
        receive.set_sensitive(availability.receive);
    }
    if visibility.content {
        if slot_filled {
            if let Some(post) = thread.as_ref().and_then(Thread::follow_up) {
                refresh.follow_up.set_text(&format!(
                    "Suivi reçu — {} ({}) : {} (identifiant local {}).",
                    current
                        .as_ref()
                        .map_or(NICKNAME, |settings| settings.nickname.as_str()),
                    post.author_id(),
                    post.text(),
                    post.queue_id()
                ));
            }
        } else if pending_id.is_some() {
            refresh.follow_up.set_text(
                "Un suivi local est en attente. Aucun contenu n’est affiché avant sa réception explicite.",
            );
        } else {
            refresh.follow_up.set_text("Aucun suivi local en attente.");
        }
    }
    refresh.block_intent.set(blocked);
    refresh.block.set_label(if blocked {
        "Débloquer la persona"
    } else {
        "Bloquer la persona"
    });
    let admitted = current.as_ref().is_some_and(|settings| settings.admitted);
    refresh.block.set_visible(admitted);
    refresh.block.set_sensitive(
        refresh
            .displayed_controls
            .borrow()
            .as_ref()
            .and_then(|view| view.policy())
            .is_some_and(|settings| settings.admitted),
    );
    refresh.contact_controls.set_visible(admitted);
    refresh.contact_controls.set_sensitive(admitted);
    if let Some(restart) = refresh.scripted_restart.upgrade() {
        restart.set_sensitive(
            permitted
                && !blocked
                && thread_loaded
                && scenario_status.is_some_and(|status| {
                    !matches!(status, ScenarioStatus::Idle | ScenarioStatus::Pending)
                }),
        );
    }
}

fn reload_scripted_projection(reload: &DeferredScriptedReload) {
    let callback = reload.borrow().as_ref().cloned();
    if let Some(callback) = callback {
        callback();
    }
}

fn interest_status(selection: Option<&actions::InterestSelection>) -> &'static str {
    match selection {
        Some(selection) if selection.enabled() => {
            "Rituels du quotidien autorisés pour le fil synthétique."
        }
        Some(_) => "Rituels du quotidien désactivés ; le fil conservé reste fermé.",
        None => "Politique indisponible : fil des rituels du quotidien fermé.",
    }
}

/// Uses the cooperative atomic action boundary; no queue or provider is involved.
fn permitted_reply(
    policy_path: &Path,
    thread_path: &Path,
    selection: SuppliedReply,
) -> Result<Thread, String> {
    actions::reply(policy_path, thread_path, selection, SystemTime::now()).map_err(error_text)
}

fn admit_persona(policy_path: &Path) -> std::io::Result<()> {
    let mut policy = Policy::load(policy_path)?;
    let mut persona = policy.get(PERSONA_ID).cloned().unwrap_or(PersonaPolicy {
        nickname: NICKNAME.into(),
        admitted: false,
        may_post: true,
        may_interrupt: false,
        block: PersonaBlock::None,
    });
    persona.admitted = true;
    policy.set(PERSONA_ID, persona);
    policy.save()
}

fn change_block(
    policy_path: &Path,
    displayed: &ContactControlsView,
    unblock: bool,
) -> std::io::Result<ContactControlsView> {
    let command = if unblock {
        ContactControl::Unblock
    } else {
        ContactControl::BlockIndefinitely
    };
    actions::apply_contact_control(policy_path, displayed, command, SystemTime::now())
}

fn actively_blocked(block: PersonaBlock, at: SystemTime) -> bool {
    use carnet_echo::community::{Contact, ContactBlock};
    let mut blocks = ContactBlocks::default();
    blocks.set(
        PERSONA_ID,
        match block {
            PersonaBlock::None => ContactBlock::Unblocked,
            PersonaBlock::Until(deadline) => ContactBlock::Until(deadline),
            PersonaBlock::Indefinitely => ContactBlock::Indefinitely,
        },
    );
    !blocks.allows(Contact::Direct { sender: PERSONA_ID }, at)
}

/// Uses cooperative atomic actions; this synthetic UI has no queue or provider.
fn permitted_reset(
    policy_path: &Path,
    thread_path: &Path,
    displayed: &PersonaPolicy,
) -> Result<Thread, String> {
    actions::reset(policy_path, thread_path, displayed.block, SystemTime::now()).map_err(|error| {
        format!(
            "Impossible de réinitialiser le fil à l’emplacement exact {}. {}",
            thread_path.display(),
            error_text(error)
        )
    })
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

fn open_error_text(path: &Path, error: std::io::Error) -> String {
    format!(
        "Impossible d’ouvrir le fil de démonstration à l’emplacement exact {}. {}",
        path.display(),
        error_text(error)
    )
}

struct ThreadWidgets<'a> {
    persona: &'a gtk::Label,
    opening: &'a gtk::Label,
    reply_label: &'a gtk::Label,
    status: &'a gtk::Label,
    follow_up: &'a gtk::Label,
    prepare_follow_up: &'a gtk::Button,
    receive_follow_up: &'a gtk::Button,
    replies: &'a [gtk::Button; 3],
}

fn display_thread(
    thread: Option<&Thread>,
    widgets: &ThreadWidgets<'_>,
    blocked: bool,
    permissions: Option<&PersonaPolicy>,
) {
    let ThreadWidgets {
        persona,
        opening,
        reply_label,
        status,
        follow_up,
        prepare_follow_up,
        receive_follow_up,
        replies,
    } = widgets;
    let Some(settings) = permissions else {
        persona.set_text("Persona non admise.");
        opening.set_text("");
        reply_label.set_text("");
        status.set_text("Politique indisponible : contenu fermé.");
        follow_up.set_text("");
        prepare_follow_up.set_sensitive(false);
        receive_follow_up.set_sensitive(false);
        replies
            .iter()
            .for_each(|button| button.set_sensitive(false));
        return;
    };
    let interrupt = if settings.may_interrupt {
        "autorisée"
    } else {
        "non autorisée"
    };
    let post = if settings.may_post {
        "autorisé"
    } else {
        "non autorisé"
    };
    persona.set_text(&format!(
        "Persona simulée : {} — publication {post} ; interruption {interrupt}.",
        settings.nickname
    ));
    if let PersonaBlock::Until(deadline) = settings.block {
        persona.set_text(&format!(
            "{} Blocage jusqu’à {} (UTC).",
            persona.text(),
            utc_deadline_text(deadline)
        ));
    }
    if blocked {
        opening.set_text("");
        reply_label.set_text("");
        status.set_text("Persona bloquée.");
        follow_up.set_text("");
        prepare_follow_up.set_sensitive(false);
        receive_follow_up.set_sensitive(false);
        replies
            .iter()
            .for_each(|button| button.set_sensitive(false));
        return;
    }
    let Some(thread) = thread else {
        opening.set_text("");
        reply_label.set_text("");
        status.set_text("Le fil n’est pas chargé.");
        follow_up.set_text("");
        prepare_follow_up.set_sensitive(false);
        receive_follow_up.set_sensitive(false);
        replies
            .iter()
            .for_each(|button| button.set_sensitive(false));
        return;
    };
    opening.set_text(&format!("Ouverture : {}", thread.opening_text()));
    if let Some(post) = thread.follow_up() {
        follow_up.set_text(&format!(
            "Suivi reçu — {} ({}) : {} (identifiant local {}).",
            settings.nickname,
            post.author_id(),
            post.text(),
            post.queue_id()
        ));
    } else {
        follow_up.set_text("");
    }
    if let Some(reply) = thread.reply_text() {
        reply_label.set_text(&format!("Réponse choisie : {reply}"));
        status.set_text("Réponse enregistrée dans le dossier explicitement choisi.");
    } else {
        reply_label.set_text("");
        status.set_text("Aucune réponse choisie.");
    }
    prepare_follow_up.set_sensitive(settings.may_post && thread.follow_up().is_none());
    let available = thread.reply.is_none();
    replies
        .iter()
        .for_each(|button| button.set_sensitive(available));
}

fn connect_disclosure_response_once(
    dialog: &gtk::Dialog,
    responded: Rc<std::cell::Cell<bool>>,
    handler: impl Fn(gtk::ResponseType) + 'static,
) {
    dialog.connect_response(move |dialog, response| {
        if responded.replace(true) {
            return;
        }
        handler(response);
        dialog.close();
    });
}

pub(crate) fn build(app: &gtk::Application, directory: &Path) {
    let directory = match directory.canonicalize() {
        Ok(directory) => directory,
        Err(error) => {
            show_startup_error(app, &format!("Impossible de résoudre le dossier Community choisi ({}): {error}. Vérifiez que le dossier existe et reste accessible.", directory.display()));
            return;
        }
    };
    let path = directory.join(STORE_NAME);
    let policy_path = directory.join(POLICY_NAME);
    let initial_policy = match Policy::load(&policy_path) {
        Ok(policy) => policy,
        Err(error) => {
            show_startup_error(
                app,
                &format!(
                    "Politique indisponible à l’emplacement exact {}. {} Préservez-le ou choisissez un autre dossier temporaire.",
                    policy_path.display(),
                    policy_error(error)
                ),
            );
            return;
        }
    };
    let initial_interest = match actions::inspect_interest(&policy_path) {
        Ok(selection) => Some(selection),
        Err(error) => {
            show_startup_error(app, &policy_error(error));
            return;
        }
    };
    let initial_settings = initial_policy.get(PERSONA_ID).cloned();
    let initial_allowed = allowed(&initial_policy);
    let initial_thread = if initial_allowed {
        match actions::open(&policy_path, &path, SystemTime::now()) {
            Ok(thread) => Some(thread),
            Err(error) => {
                show_startup_error(app, &open_error_text(&path, error));
                return;
            }
        }
    } else {
        None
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
    let store_path = gtk::Label::new(Some(&format!("Fichier d’état exact : {}", path.display())));
    store_path.set_selectable(true);
    store_path.set_wrap(true);
    store_path.set_xalign(0.0);
    let interest_status_label = gtk::Label::new(Some(interest_status(initial_interest.as_ref())));
    interest_status_label.set_wrap(true);
    interest_status_label.set_xalign(0.0);
    let interest_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let enable_interest = gtk::Button::with_label("Autoriser les rituels du quotidien");
    let disable_interest = gtk::Button::with_label("Désactiver les rituels du quotidien");
    interest_buttons.append(&enable_interest);
    interest_buttons.append(&disable_interest);
    layout.append(&interest_status_label);
    layout.append(&interest_buttons);
    let persona = gtk::Label::new(None);
    persona.set_xalign(0.0);
    let opening = gtk::Label::new(None);
    opening.set_wrap(true);
    opening.set_xalign(0.0);
    let reply_label = gtk::Label::new(None);
    reply_label.set_wrap(true);
    reply_label.set_xalign(0.0);
    let follow_up = gtk::Label::new(None);
    follow_up.set_wrap(true);
    follow_up.set_xalign(0.0);
    let prepare_follow_up = gtk::Button::with_label("Préparer un suivi local");
    let receive_follow_up = gtk::Button::with_label("Recevoir le suivi local");
    prepare_follow_up.set_sensitive(false);
    receive_follow_up.set_sensitive(false);
    let follow_up_controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    follow_up_controls.append(&prepare_follow_up);
    follow_up_controls.append(&receive_follow_up);
    let status = gtk::Label::new(None);
    status.set_wrap(true);
    status.set_xalign(0.0);
    for widget in [
        &heading,
        &store_path,
        &persona,
        &opening,
        &reply_label,
        &follow_up,
        &status,
    ] {
        layout.append(widget);
    }
    layout.append(&follow_up_controls);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let agree = gtk::Button::with_label("Je suis d’accord");
    let disagree = gtk::Button::with_label("Je ne suis pas d’accord");
    let ask_more = gtk::Button::with_label("Peux-tu préciser ?");
    let replies = [agree.clone(), disagree.clone(), ask_more.clone()];
    for button in &replies {
        buttons.append(button);
    }
    layout.append(&buttons);
    let scripted_heading = gtk::Label::new(Some("Essai scénarisé — sketch synthétique fixe, pas le fil rituel actuel, pas un fournisseur ni un classificateur."));
    scripted_heading.set_wrap(true);
    scripted_heading.set_xalign(0.0);
    layout.append(&scripted_heading);
    let disclosure_heading = gtk::Label::new(Some("Preuve COM-07 — stub local uniquement. Conversation distante désactivée. Aucun réseau ni quota."));
    disclosure_heading.set_wrap(true);
    disclosure_heading.set_xalign(0.0);
    layout.append(&disclosure_heading);
    let disclosure_status = gtk::Label::new(Some("Aucun essai du stub local."));
    disclosure_status.set_wrap(true);
    disclosure_status.set_xalign(0.0);
    layout.append(&disclosure_status);
    let disclosure_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let disclosure_success = gtk::Button::with_label("Examiner un essai local — réussite");
    let disclosure_failure = gtk::Button::with_label("Examiner un essai local — échec");
    disclosure_buttons.append(&disclosure_success);
    disclosure_buttons.append(&disclosure_failure);
    layout.append(&disclosure_buttons);
    let scripted_status_label = gtk::Label::new(Some(
        "Aucun essai affiché. L’inspection ne révèle jamais un contenu en attente.",
    ));
    scripted_status_label.set_wrap(true);
    scripted_status_label.set_xalign(0.0);
    layout.append(&scripted_status_label);
    let scripted_content = gtk::Label::new(None);
    scripted_content.set_wrap(true);
    scripted_content.set_xalign(0.0);
    layout.append(&scripted_content);
    let scripted_guidance = gtk::Label::new(None);
    scripted_guidance.set_wrap(true);
    scripted_guidance.set_xalign(0.0);
    layout.append(&scripted_guidance);
    let candidates = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let choices = [
        ("Critique constructive", ScriptedReply::ConstructiveCritique),
        ("Dégradante", ScriptedReply::Degrading),
        ("Coercitive", ScriptedReply::Coercive),
        ("Rétaliatoire", ScriptedReply::Retaliatory),
    ];
    let selected = Rc::new(std::cell::Cell::new(ScriptedReply::ConstructiveCritique));
    let selected_label = gtk::Label::new(Some("Candidat sélectionné : Critique constructive"));
    selected_label.set_xalign(0.0);
    for (label, reply) in choices {
        let button = gtk::Button::with_label(label);
        let selected = selected.clone();
        let selected_label = selected_label.clone();
        button.connect_clicked(move |_| {
            selected.set(reply);
            selected_label.set_text(&format!("Candidat sélectionné : {label}"));
        });
        candidates.append(&button);
    }
    layout.append(&candidates);
    layout.append(&selected_label);
    let start_scenario = gtk::Button::with_label("Démarrer cet essai");
    let show_pending = gtk::Button::with_label("Afficher la réponse en attente");
    let stop_scenario = gtk::Button::with_label("Arrêter l’essai scénarisé");
    let danger_scenario = gtk::Button::with_label("Simuler une déclaration de danger immédiat");
    let restart_scenario = gtk::Button::with_label("Confirmer un nouvel essai");
    restart_scenario.set_sensitive(false);
    for button in [
        &start_scenario,
        &show_pending,
        &stop_scenario,
        &danger_scenario,
        &restart_scenario,
    ] {
        layout.append(button);
    }
    let admission_notice = gtk::Label::new(Some("Nouvelle persona : admettre Rook autorise uniquement la publication, sans interruption. Pour une persona existante, seule l’admission change ; ses droits et blocages sont conservés."));
    admission_notice.set_wrap(true);
    admission_notice.set_xalign(0.0);
    layout.append(&admission_notice);
    let admit = gtk::Button::with_label("Admettre la persona simulée");
    let block = gtk::Button::with_label("Bloquer la persona");
    let contact_controls = gtk::Button::with_label("Réglages de la persona");
    let retry = gtk::Button::with_label("Réessayer de charger la politique");
    let discard = gtk::Button::with_label("Supprimer le fil de démonstration et recommencer");
    let stop = gtk::Button::with_label("Arrêter");
    let consult = gtk::Button::with_label("Consulter l’introduction Rook → Kit");
    let introduction_status_label = gtk::Label::new(None);
    introduction_status_label.set_wrap(true);
    introduction_status_label.set_xalign(0.0);
    layout.append(&introduction_status_label);
    layout.append(&consult);
    for button in [&admit, &block, &contact_controls, &retry, &discard, &stop] {
        layout.append(button);
    }
    window.set_child(Some(&layout));

    let scripted_paths = scripted_paths(&policy_path, &path);
    let scripted_view = Rc::new(RefCell::new(None::<ScenarioView>));
    let scripted_result = scripted::inspect(&scripted_paths, SystemTime::now());
    match scripted_result {
        Ok(view) => {
            render_scripted_view(
                &view,
                &scripted_status_label,
                &scripted_content,
                &scripted_guidance,
                &restart_scenario,
            );
            *scripted_view.borrow_mut() = Some(view);
        }
        Err(error) => scripted_status_label.set_text(&scripted_error(error)),
    }

    let disclosure_paths = scripted_paths.clone();

    for (button, outcome) in [
        (disclosure_success, StubOutcome::Success),
        (disclosure_failure, StubOutcome::Failure),
    ] {
        let window = window.clone();
        let paths = disclosure_paths.clone();
        let status = disclosure_status.clone();
        button.connect_clicked(move |_| {
            let trial_state: Rc<RefCell<Option<StubTrial>>> = Rc::new(RefCell::new(None));
            let review_state = Rc::new(RefCell::new(None));
            let mut trial = StubTrial::new(paths.clone(), outcome);
            let review = match trial.review() {
                Ok(review) => review,
                Err(error) => {
                    status.set_text(&format!("Essai local indisponible : {error}. Aucun appel effectué."));
                    return;
                }
            };
            let terms = review.terms();
            let terms_text = format!(
                "Fournisseur exact : {}\nFinalité exacte : {}\nTexte exact : {}\n\nAucune note ni aucun historique ne seront lus ou transmis. Cet essai appelle uniquement le stub local.",
                terms.provider, terms.purpose, terms.text
            );
            *trial_state.borrow_mut() = Some(trial);
            *review_state.borrow_mut() = Some(review);
            let dialog = gtk::Dialog::builder()
                .title("Examiner les termes de l’essai local COM-07")
                .transient_for(&window)
                .modal(true)
                .destroy_with_parent(true)
                .default_width(520)
                .build();
            let terms_label = gtk::Label::new(Some(&terms_text));
            terms_label.set_wrap(true);
            terms_label.set_xalign(0.0);
            dialog.content_area().append(&terms_label);
            dialog.add_button("Annuler", gtk::ResponseType::Cancel);
            dialog.add_button(
                "Approuver cet essai et appeler le stub local une fois",
                gtk::ResponseType::Accept,
            );
            dialog.set_default_response(gtk::ResponseType::Cancel);
            let responded = Rc::new(std::cell::Cell::new(false));
            dialog.connect_close_request({
                let trial_state = trial_state.clone();
                let review_state = review_state.clone();
                let status = status.clone();
                let responded = responded.clone();
                move |_| {
                    if !responded.get() {
                        review_state.borrow_mut().take();
                        if let Some(mut trial) = trial_state.borrow_mut().take() {
                            trial.cancel();
                        }
                        status.set_text("Essai local annulé ; aucune requête enregistrée.");
                    }
                    gtk::glib::Propagation::Proceed
                }
            });
            let response_trial_state = trial_state.clone();
            let response_review_state = review_state.clone();
            let response_status = status.clone();
            connect_disclosure_response_once(&dialog, responded, move |response| {
                let displayed_review = response_review_state.borrow_mut().take();
                if response == gtk::ResponseType::Accept {
                    let result = {
                        let mut trial_slot = response_trial_state.borrow_mut();
                        match (trial_slot.as_mut(), displayed_review) {
                            (Some(trial), Some(review)) => trial
                                .confirm(review)
                                .and_then(|confirmed| trial.send_once(confirmed)),
                            _ => Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
                        }
                    };
                    let receipt = match result {
                        Ok(receipt) => Some(receipt.request),
                        Err(error) => {
                            let message = error.to_string();
                            let requests = response_trial_state
                                .borrow()
                                .as_ref()
                                .map_or_else(Vec::new, StubTrial::snapshot);
                            let recorded_text = requests
                                .last()
                                .map_or("aucune requête enregistrée".to_owned(), |request| {
                                    format!("texte enregistré : {}", request.text)
                                });
                            response_status.set_text(&format!(
                                "Appel du stub local terminé en erreur : {message}. Tentatives enregistrées en mémoire : {} ; {recorded_text}.",
                                requests.len()
                            ));
                            None
                        }
                    };
                    if let Some(request) = receipt {
                        let requests = response_trial_state
                            .borrow()
                            .as_ref()
                            .map_or_else(Vec::new, StubTrial::snapshot);
                        response_status.set_text(&format!(
                            "Stub local appelé une fois. Tentatives enregistrées en mémoire : {}. Texte enregistré : {}",
                            requests.len(), request.text
                        ));
                    }
                } else {
                    if let Some(mut trial) = response_trial_state.borrow_mut().take() {
                        trial.cancel();
                    }
                    response_status.set_text("Essai local annulé ; aucune requête enregistrée.");
                }
            });
            dialog.present();
        });
    }

    let state = Rc::new(RefCell::new(initial_thread));
    let displayed_follow_up_id = Rc::new(std::cell::Cell::new(None::<u64>));
    let settings = Rc::new(RefCell::new(initial_settings));
    let displayed_controls = Rc::new(RefCell::new(None::<ContactControlsView>));
    let interest = Rc::new(RefCell::new(initial_interest));
    let scripted_reload: DeferredScriptedReload = Rc::new(RefCell::new(None));
    let block_intent = Rc::new(std::cell::Cell::new(false));
    let displayed_intent: Rc<RefCell<Option<IntroductionIntent>>> = Rc::new(RefCell::new(None));
    let introduction_status_widget = introduction_status_label.clone();
    let introduction_consult_button = consult.clone();
    if let Ok(view) = introductions::inspect(&policy_path, SystemTime::now()) {
        introduction_status_widget.set_text(introduction_status(view.state));
        introduction_consult_button.set_sensitive(
            matches!(
                view.state,
                IntroductionState::NotOffered | IntroductionState::Pending
            ) && view.introducer.may_post,
        );
    } else {
        introduction_status_widget
            .set_text("Impossible de consulter l’état de l’introduction ; vérifiez la politique.");
        introduction_consult_button.set_sensitive(false);
    }
    let refresh = Rc::new({
        let scripted_view = scripted_view.clone();
        let introduction_status_widget = introduction_status_widget.clone();
        let introduction_consult_button = introduction_consult_button.clone();
        let block_intent = block_intent.clone();
        let state = state.clone();
        let settings = settings.clone();
        let displayed_controls = displayed_controls.clone();
        let persona = persona.clone();
        let opening = opening.clone();
        let reply_label = reply_label.clone();
        let status = status.clone();
        let follow_up = follow_up.clone();
        let prepare_follow_up = prepare_follow_up.clone();
        let receive_follow_up = receive_follow_up.clone();
        let displayed_follow_up_id = displayed_follow_up_id.clone();
        let replies = replies.clone();
        let admit = admit.clone();
        let block = block.clone();
        let contact_controls = contact_controls.clone();
        let discard = discard.clone();
        let interest = interest.clone();
        let interest_status_label = interest_status_label.clone();
        let enable_interest = enable_interest.clone();
        let disable_interest = disable_interest.clone();
        let path = path.clone();
        let policy_path = policy_path.clone();
        move || {
            match introductions::inspect(&policy_path, SystemTime::now()) {
                Ok(view) => {
                    introduction_status_widget.set_text(introduction_status(view.state));
                    introduction_consult_button.set_sensitive(
                        matches!(
                            view.state,
                            IntroductionState::NotOffered | IntroductionState::Pending
                        ) && view.introducer.may_post,
                    );
                }
                Err(_) => {
                    introduction_status_widget.set_text(
                        "Impossible de consulter l’état de l’introduction ; vérifiez la politique.",
                    );
                    introduction_consult_button.set_sensitive(false);
                }
            }
            let ritual_enabled = match actions::inspect_interest(&policy_path) {
                Ok(selection) => {
                    let enabled = selection.enabled();
                    interest_status_label.set_text(interest_status(Some(&selection)));
                    enable_interest.set_sensitive(!enabled);
                    disable_interest.set_sensitive(enabled);
                    *interest.borrow_mut() = Some(selection);
                    Some(enabled)
                }
                Err(error) => {
                    *interest.borrow_mut() = None;
                    interest_status_label.set_text(&policy_error(error));
                    enable_interest.set_sensitive(false);
                    disable_interest.set_sensitive(false);
                    None
                }
            };
            let pending_follow_up_id = match actions::inspect_daily_rituals_post(&policy_path) {
                Ok(id) => {
                    displayed_follow_up_id.set(id);
                    id
                }
                Err(error) => {
                    displayed_follow_up_id.set(None);
                    follow_up.set_text(&format!(
                        "Suivi local indisponible ; aucun contenu affiché ({error})."
                    ));
                    None
                }
            };
            match (ritual_enabled, Policy::load(&policy_path)) {
                (_, Err(error)) => {
                    *settings.borrow_mut() = None;
                    *displayed_controls.borrow_mut() = None;
                    *state.borrow_mut() = None;
                    display_thread(
                        None,
                        &ThreadWidgets {
                            persona: &persona,
                            opening: &opening,
                            reply_label: &reply_label,
                            status: &status,
                            follow_up: &follow_up,
                            prepare_follow_up: &prepare_follow_up,
                            receive_follow_up: &receive_follow_up,
                            replies: &replies,
                        },
                        false,
                        None,
                    );
                    status.set_text(&policy_error(error));
                    admit.set_sensitive(false);
                    block.set_sensitive(false);
                    contact_controls.set_sensitive(false);
                    contact_controls.set_visible(false);
                    discard.set_sensitive(false);
                }
                (Some(ritual_enabled), Ok(policy)) => {
                    let controls_view = actions::inspect_contact_controls(&policy_path).ok();
                    let current = controls_view
                        .as_ref()
                        .and_then(|view| view.policy().cloned())
                        .or_else(|| policy.get(PERSONA_ID).cloned());
                    *displayed_controls.borrow_mut() = controls_view;
                    let permitted = ritual_enabled && allowed(&policy);
                    let scenario_status = scripted_view.borrow().as_ref().map(|view| view.status);
                    let blocked = current
                        .as_ref()
                        .is_some_and(|p| actively_blocked(p.block, SystemTime::now()));
                    *settings.borrow_mut() = current.clone();
                    if permitted {
                        match actions::open(&policy_path, &path, SystemTime::now()) {
                            Ok(thread) => *state.borrow_mut() = Some(thread),
                            Err(error) => {
                                *state.borrow_mut() = None;
                                status.set_text(&error_text(error));
                            }
                        }
                    } else {
                        *state.borrow_mut() = None;
                    }
                    display_thread(
                        state.borrow().as_ref(),
                        &ThreadWidgets {
                            persona: &persona,
                            opening: &opening,
                            reply_label: &reply_label,
                            status: &status,
                            follow_up: &follow_up,
                            prepare_follow_up: &prepare_follow_up,
                            receive_follow_up: &receive_follow_up,
                            replies: &replies,
                        },
                        blocked,
                        current.as_ref(),
                    );
                    let slot_filled = state
                        .borrow()
                        .as_ref()
                        .is_some_and(|thread| thread.follow_up().is_some());
                    let can_post = current.as_ref().is_some_and(|settings| settings.may_post);
                    let availability = follow_up_availability(
                        state.borrow().is_some(),
                        permitted,
                        can_post,
                        blocked,
                        slot_filled,
                        pending_follow_up_id,
                        scenario_status,
                    );
                    prepare_follow_up.set_sensitive(availability.prepare);
                    receive_follow_up.set_sensitive(availability.receive);
                    if slot_filled {
                        if let Some(post) = state.borrow().as_ref().and_then(Thread::follow_up) {
                            follow_up.set_text(&format!(
                                "Suivi reçu — {} ({}) : {} (identifiant local {}). Le fil ne peut contenir qu’un seul suivi.",
                                current.as_ref().map_or(NICKNAME, |settings| settings.nickname.as_str()),
                                post.author_id(),
                                post.text(),
                                post.queue_id()
                            ));
                        }
                    } else if pending_follow_up_id.is_some() && permitted && !blocked {
                        follow_up.set_text(
                            "Un suivi local est en attente. Aucun contenu n’est affiché avant sa réception explicite.",
                        );
                    } else if !ritual_enabled {
                        follow_up.set_text("");
                    } else {
                        follow_up.set_text("Aucun suivi local en attente.");
                    }
                    if !ritual_enabled {
                        opening.set_text("");
                        reply_label.set_text("");
                        follow_up.set_text("");
                        status.set_text("Rituels désactivés : le fil synthétique conservé est masqué. Réactivez explicitement pour le consulter.");
                        replies
                            .iter()
                            .for_each(|button| button.set_sensitive(false));
                    }
                    admit.set_visible(current.as_ref().is_none_or(|p| !p.admitted));
                    admit.set_sensitive(current.as_ref().is_none_or(|p| !p.admitted));
                    block.set_visible(current.as_ref().is_some_and(|p| p.admitted));
                    block_intent.set(blocked);
                    block.set_label(if blocked {
                        "Débloquer la persona"
                    } else {
                        "Bloquer la persona"
                    });
                    block.set_sensitive(
                        displayed_controls
                            .borrow()
                            .as_ref()
                            .and_then(|view| view.policy())
                            .is_some_and(|p| p.admitted),
                    );
                    contact_controls.set_visible(current.as_ref().is_some_and(|p| p.admitted));
                    contact_controls.set_sensitive(current.as_ref().is_some_and(|p| p.admitted));
                    discard.set_sensitive(permitted && state.borrow().is_some());
                }
                (None, Ok(_)) => {
                    *settings.borrow_mut() = None;
                    *displayed_controls.borrow_mut() = None;
                    *state.borrow_mut() = None;
                    display_thread(
                        None,
                        &ThreadWidgets {
                            persona: &persona,
                            opening: &opening,
                            reply_label: &reply_label,
                            status: &status,
                            follow_up: &follow_up,
                            prepare_follow_up: &prepare_follow_up,
                            receive_follow_up: &receive_follow_up,
                            replies: &replies,
                        },
                        false,
                        None,
                    );
                    admit.set_sensitive(false);
                    block.set_sensitive(false);
                    contact_controls.set_sensitive(false);
                    contact_controls.set_visible(false);
                    discard.set_sensitive(false);
                }
            }
        }
    });
    refresh();

    let follow_up_projection = FollowUpRefresh {
        paths: scripted_paths.clone(),
        policy_path: policy_path.clone(),
        thread_path: path.clone(),
        thread: state.clone(),
        displayed_id: displayed_follow_up_id.clone(),
        scripted_view: scripted_view.clone(),
        scripted_status: scripted_status_label.clone(),
        scripted_content: scripted_content.clone(),
        scripted_guidance: scripted_guidance.clone(),
        scripted_restart: restart_scenario.downgrade(),
        persona: persona.clone(),
        opening: opening.clone(),
        reply_label: reply_label.clone(),
        status: status.clone(),
        replies: replies.clone(),
        follow_up: follow_up.clone(),
        prepare: prepare_follow_up.downgrade(),
        receive: receive_follow_up.downgrade(),
        discard: discard.clone(),
        admit: admit.clone(),
        block_intent: block_intent.clone(),
        block: block.clone(),
        contact_controls: contact_controls.clone(),
        displayed_controls: displayed_controls.clone(),
        settings: settings.clone(),
        interest: interest.clone(),
        interest_status: interest_status_label.clone(),
        enable_interest: enable_interest.clone(),
        disable_interest: disable_interest.clone(),
    };

    {
        let policy_path = policy_path.clone();
        let path = path.clone();
        let projection = follow_up_projection.clone();
        let status = status.clone();
        prepare_follow_up.connect_clicked(move |_| {
            match actions::enqueue_daily_rituals_post(&policy_path, &path, SystemTime::now()) {
                Ok(_) => refresh_follow_up_projection(&projection),
                Err(error) => {
                    refresh_follow_up_projection(&projection);
                    status.set_text(&format!(
                        "Préparation non confirmée ({error}). L’état a été rechargé ; le suivi a peut-être été ajouté. Vérifiez l’identifiant en attente avant toute nouvelle action explicite."
                    ));
                }
            }
        });
    }
    {
        let policy_path = policy_path.clone();
        let path = path.clone();
        let displayed_id = displayed_follow_up_id.clone();
        let projection = follow_up_projection.clone();
        let state = state.clone();
        let status = status.clone();
        receive_follow_up.connect_clicked(move |_| {
            let Some(id) = displayed_id.get() else {
                refresh_follow_up_projection(&projection);
                status.set_text("Aucun suivi affiché comme étant en attente ; aucun contenu reçu.");
                return;
            };
            match actions::deliver_daily_rituals_post(
                &policy_path,
                &path,
                id,
                SystemTime::now(),
            ) {
                Ok(DailyRitualsDeliveryOutcome::Delivered(thread)) => {
                    *state.borrow_mut() = Some(thread);
                    refresh_follow_up_projection(&projection);
                }
                Ok(DailyRitualsDeliveryOutcome::Suppressed) => {
                    refresh_follow_up_projection(&projection);
                    status.set_text("Le suivi local n’a pas été reçu selon l’état actuel des accès.");
                }
                Ok(DailyRitualsDeliveryOutcome::NotPending) => {
                    refresh_follow_up_projection(&projection);
                    status.set_text("Ce suivi affiché n’est plus en attente ; aucun contenu reçu.");
                }
                Ok(DailyRitualsDeliveryOutcome::ConsumedNotDelivered(error)) => {
                    refresh_follow_up_projection(&projection);
                    status.set_text(&format!(
                        "Le suivi a été consommé mais n’a pas été enregistré dans le fil ({error}). Il est perdu et ne sera pas réessayé ni remis en file. Vérifiez l’état rechargé."
                    ));
                }
                Err(error) => {
                    refresh_follow_up_projection(&projection);
                    status.set_text(&format!(
                        "État de réception incertain ({error}). L’état a été rechargé ; ne supposez pas un retour arrière et vérifiez-le avant toute action explicite."
                    ));
                }
            }
        });
    }

    {
        let policy_path = policy_path.clone();
        let window = window.clone();
        let status = introduction_status_label.clone();
        let refresh = refresh.clone();
        let displayed_intent = displayed_intent.clone();
        consult.connect_clicked(move |_| {
            match introductions::present(&policy_path, SystemTime::now()) {
                Ok(view) if view.state == IntroductionState::Pending => {
                    let terms_text = format!(
                                            "Rook et Kit sont des personas simulées. Aucun message antérieur ne sera transmis à Kit.\n\n{}",
                                            introduction_terms(&view)
                                        );
                    let Some(intent) = view.intent else {
                        *displayed_intent.borrow_mut() = None;
                        refresh();
                        status.set_text("Introduction périmée ou indisponible ; consultez à nouveau pour rouvrir les termes.");
                        return;
                    };
                    *displayed_intent.borrow_mut() = Some(intent);
                    status.set_text(introduction_status(view.state));
                    let dialog = gtk::Dialog::builder()
                        .title("Introduction simulée — Rook présente Kit")
                        .transient_for(&window)
                        .modal(true)
                        .destroy_with_parent(true)
                        .default_width(520)
                        .build();
                    let terms = gtk::Label::new(Some(&terms_text));
                    terms.set_wrap(true);
                    terms.set_xalign(0.0);
                    dialog.content_area().append(&terms);
                    dialog.add_button("Refuser l’introduction Rook → Kit", gtk::ResponseType::Reject);
                    dialog.add_button("Accepter l’introduction Rook → Kit", gtk::ResponseType::Accept);
                    dialog.add_button("Fermer sans répondre", gtk::ResponseType::Cancel);
                    dialog.set_default_response(gtk::ResponseType::Cancel);
                    dialog.connect_close_request({
                        let displayed_intent = displayed_intent.clone();
                        move |_| {
                            *displayed_intent.borrow_mut() = None;
                            gtk::glib::Propagation::Proceed
                        }
                    });
                    let policy_path = policy_path.clone();
                    let displayed_intent = displayed_intent.clone();
                    let status = status.clone();
                    let refresh = refresh.clone();
                    dialog.connect_response(move |dialog, response| {
                        let choice = match response {
                            gtk::ResponseType::Accept => Some(IntroductionDecision::Accept),
                            gtk::ResponseType::Reject => Some(IntroductionDecision::Decline),
                            _ => None,
                        };
                        if let Some(choice) = choice {
                            let result = decide_introduction(
                                &policy_path,
                                &mut displayed_intent.borrow_mut(),
                                choice,
                            );
                            match result {
                                Ok(result) => {
                                    status.set_text(introduction_status(result.state));
                                    refresh();
                                }
                                Err(error) => {
                                    refresh();
                                    status.set_text(&format!("Impossible de confirmer la décision : {error}. Une sauvegarde peut avoir pris effet. Vérifiez l’état rechargé en consultant à nouveau l’introduction avant toute décision."));
                                }
                            }
                        } else {
                            *displayed_intent.borrow_mut() = None;
                        }
                        dialog.close();
                    });
                    dialog.present();
                }
                Ok(view) => {
                    *displayed_intent.borrow_mut() = None;
                    status.set_text(introduction_status(view.state));
                    refresh();
                }
                Err(error) => {
                    *displayed_intent.borrow_mut() = None;
                    refresh();
                    status.set_text(&format!("Introduction indisponible : {error}. Vérifiez la politique et consultez à nouveau explicitement."));
                }
            }
        });
    }

    for (button, target) in [(&enable_interest, true), (&disable_interest, false)] {
        let policy_path = policy_path.clone();
        let displayed = interest.clone();
        let status = interest_status_label.clone();
        let refresh = refresh.clone();
        let scripted_reload = scripted_reload.clone();
        button.connect_clicked(move |_| {
            let selection = displayed.borrow_mut().take();
            let Some(selection) = selection else {
                refresh();
                reload_scripted_projection(&scripted_reload);
                status.set_text("Politique indisponible : rechargez puis réessayez explicitement.");
                return;
            };
            match change_interest(&policy_path, &selection, target) {
                Ok(_) => {
                    refresh();
                    reload_scripted_projection(&scripted_reload);
                }
                Err(error) => {
                    refresh();
                    reload_scripted_projection(&scripted_reload);
                    status.set_text(&format!("Impossible de confirmer l’autorisation : {error}. Une sauvegarde peut avoir pris effet. Vérifiez l’état rechargé avant de réessayer explicitement."));
                }
            }
        });
    }
    {
        let policy_path = policy_path.clone();
        let status = status.clone();
        let refresh = refresh.clone();
        admit.connect_clicked(move |_| {
            let result = admit_persona(&policy_path);
            match result {
                Ok(()) => refresh(),
                Err(error) => {
                    refresh();
                    status.set_text(&policy_error(error));
                }
            }
        });
    }
    {
        let policy_path = policy_path.clone();
        let status = status.clone();
        let refresh = refresh.clone();
        let displayed_controls = displayed_controls.clone();
        let block_intent = block_intent.clone();
        let scripted_reload = scripted_reload.clone();
        block.connect_clicked(move |_| {
            let unblock = block_intent.get();
            let result = {
                let displayed = displayed_controls.borrow();
                match displayed.as_ref() {
                    Some(displayed) => change_block(&policy_path, displayed, unblock),
                    None => Err(std::io::ErrorKind::PermissionDenied.into()),
                }
            };
            match result {
                Ok(_) => {
                    refresh();
                    reload_scripted_projection(&scripted_reload);
                }
                Err(error) => {
                    refresh();
                    reload_scripted_projection(&scripted_reload);
                    status.set_text(&format!(
                        "Action de blocage non confirmée ({error}). Une sauvegarde peut avoir pris effet ; vérifiez l’état rechargé avant une nouvelle action explicite."
                    ));
                }
            }
        });
    }
    {
        let policy_path = policy_path.clone();
        let window = window.clone();
        let main_refresh = refresh.clone();
        let scripted_reload = scripted_reload.clone();
        let main_status = status.clone();
        contact_controls.connect_clicked(move |_| {
            let displayed = match actions::inspect_contact_controls(&policy_path) {
                Ok(view) => view,
                Err(error) => {
                    main_refresh();
                    reload_scripted_projection(&scripted_reload);
                    main_status.set_text(&format!(
                        "Impossible d’afficher les réglages : {error}. Rechargez puis rouvrez explicitement les réglages."
                    ));
                    return;
                }
            };
            if displayed.policy().is_none_or(|policy| !policy.admitted) {
                main_refresh();
                main_status.set_text("Rook n’est pas admise ; les réglages de contact restent indisponibles.");
                return;
            }
            let dialog = gtk::Dialog::builder()
                .title("Réglages de la persona simulée")
                .transient_for(&window)
                .modal(true)
                .destroy_with_parent(true)
                .default_width(520)
                .build();
            let initial_summary = contact_controls_summary(&displayed);
            let view = Rc::new(RefCell::new(Some(displayed)));
            let summary = gtk::Label::new(Some(&initial_summary));
            summary.set_wrap(true);
            summary.set_xalign(0.0);
            let result_label = gtk::Label::new(Some(
                "Chaque réglage est une action distincte. Ces réglages ne changent ni l’intérêt ni l’admission.",
            ));
            result_label.set_wrap(true);
            result_label.set_xalign(0.0);
            dialog.content_area().append(&summary);
            dialog.content_area().append(&result_label);
            let actions_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
            let choices = [
                ("Nom affiché : Rook", ContactControl::SetNickname(SyntheticNickname::Rook)),
                ("Nom affiché : Rowan", ContactControl::SetNickname(SyntheticNickname::Rowan)),
                ("Autoriser la publication", ContactControl::SetPosting(true)),
                ("Désactiver la publication", ContactControl::SetPosting(false)),
                ("Autoriser l’interruption", ContactControl::SetInterruption(true)),
                ("Désactiver l’interruption", ContactControl::SetInterruption(false)),
                ("Bloquer pendant 15 minutes", ContactControl::BlockFor15Minutes),
                ("Bloquer indéfiniment", ContactControl::BlockIndefinitely),
                ("Débloquer la persona", ContactControl::Unblock),
            ];
            for (label, command) in choices {
                let button = gtk::Button::with_label(label);
                let policy_path = policy_path.clone();
                let view = view.clone();
                let summary = summary.clone();
                let result_label = result_label.clone();
                let refresh = main_refresh.clone();
                let scripted_reload = scripted_reload.clone();
                button.connect_clicked(move |_| {
                    let Some(displayed) = view.borrow_mut().take() else {
                        result_label.set_text("Aucun état affiché. Fermez puis rouvrez les réglages avant une nouvelle action.");
                        return;
                    };
                    match actions::apply_contact_control(
                        &policy_path,
                        &displayed,
                        command,
                        SystemTime::now(),
                    ) {
                        Ok(updated) => {
                            let message = contact_controls_summary(&updated);
                            *view.borrow_mut() = Some(updated);
                            summary.set_text(&message);
                            result_label.set_text("Réglage enregistré. Choisissez explicitement une autre action si nécessaire.");
                            refresh();
                            reload_scripted_projection(&scripted_reload);
                        }
                        Err(error) => {
                            let refreshed = actions::inspect_contact_controls(&policy_path);
                            match refreshed {
                                Ok(updated) => {
                                    let message = contact_controls_summary(&updated);
                                    *view.borrow_mut() = Some(updated);
                                    summary.set_text(&message);
                                    result_label.set_text(&format!(
                                        "Action non confirmée ({error}). Une sauvegarde peut avoir pris effet ; l’état affiché a été rechargé. Examinez-le puis cliquez explicitement pour réessayer."
                                    ));
                                }
                                Err(refresh_error) => {
                                    *view.borrow_mut() = None;
                                    summary.set_text("État des réglages indisponible ; aucune action ne peut être confirmée.");
                                    result_label.set_text(&format!(
                                        "Action non confirmée ({error}) ; actualisation impossible ({refresh_error}). Fermez et rouvrez les réglages explicitement."
                                    ));
                                }
                            }
                            refresh();
                            reload_scripted_projection(&scripted_reload);
                        }
                    }
                });
                actions_box.append(&button);
            }
            dialog.content_area().append(&actions_box);
            dialog.add_button("Fermer", gtk::ResponseType::Close);
            dialog.set_default_response(gtk::ResponseType::Close);

            dialog.connect_response(|dialog, _| dialog.close());
            dialog.present();
        });
    }
    {
        let refresh = refresh.clone();
        retry.connect_clicked(move |_| refresh());
    }
    for (button, selection) in [
        (agree, SuppliedReply::Agree),
        (disagree, SuppliedReply::Disagree),
        (ask_more, SuppliedReply::AskMore),
    ] {
        let policy_path = policy_path.clone();
        let path = path.clone();
        let state = state.clone();
        let status = status.clone();
        let refresh = refresh.clone();
        button.connect_clicked(
            move |_| match permitted_reply(&policy_path, &path, selection) {
                Ok(thread) => {
                    *state.borrow_mut() = Some(thread);
                    refresh();
                }
                Err(error) => {
                    *state.borrow_mut() = None;
                    refresh();
                    status.set_text(&error);
                }
            },
        );
    }
    {
        let state = state.clone();
        let refresh = refresh.clone();
        let status = status.clone();
        let window = window.clone();
        let path = path.clone();
        let policy_path = policy_path.clone();
        let settings = settings.clone();
        let scripted_paths = scripted_paths.clone();
        let scripted_view = scripted_view.clone();
        let scripted_status_label = scripted_status_label.clone();
        let scripted_content = scripted_content.clone();
        let scripted_guidance = scripted_guidance.clone();
        let restart_scenario = restart_scenario.clone();
        discard.connect_clicked(move |button| {
            let Some(displayed) = settings.borrow().clone() else { refresh(); return; };
            button.set_sensitive(false);
            let dialog = gtk::Dialog::builder().title("Confirmer la suppression").transient_for(&window).modal(true).destroy_with_parent(true).default_width(520).build();
            let prompt = gtk::Label::new(Some(&format!("Supprimer le fil synthétique enregistré dans ce fichier ?\n{}\nTout suivi local en attente sera annulé ; les permissions, l’intérêt et l’introduction seront conservés. Une erreur pendant la réinitialisation peut laisser un état partiel ; vérifiez l’état rechargé.", path.display())));
            prompt.set_wrap(true);
            prompt.set_xalign(0.0);
            dialog.content_area().append(&prompt);
            dialog.add_button("Annuler", gtk::ResponseType::Cancel);
            dialog.add_button("Supprimer", gtk::ResponseType::Accept);
            dialog.set_default_response(gtk::ResponseType::Cancel);
            let button_close = button.clone();
            dialog.connect_close_request(move |_| {
                button_close.set_sensitive(true);
                gtk::glib::Propagation::Proceed
            });
            let button_response = button.clone();
            let state = state.clone();
            let refresh = refresh.clone();
            let status = status.clone();
            let path = path.clone();
            let policy_path = policy_path.clone();
            let scripted_paths = scripted_paths.clone();
            let scripted_view = scripted_view.clone();
            let scripted_status_label = scripted_status_label.clone();
            let scripted_content = scripted_content.clone();
            let scripted_guidance = scripted_guidance.clone();
            let restart_scenario = restart_scenario.clone();
            dialog.connect_response(move |dialog, response| {
                button_response.set_sensitive(true);
                if response == gtk::ResponseType::Accept {
                    match permitted_reset(&policy_path, &path, &displayed) {
                        Ok(thread) => {
                            *state.borrow_mut() = Some(thread);
                            match scripted::inspect(&scripted_paths, SystemTime::now()) {
                                Ok(view) => {
                                    render_scripted_view(
                                        &view,
                                        &scripted_status_label,
                                        &scripted_content,
                                        &scripted_guidance,
                                        &restart_scenario,
                                    );
                                    *scripted_view.borrow_mut() = Some(view);
                                }
                                Err(error) => {
                                    *scripted_view.borrow_mut() = None;
                                    scripted_status_label.set_text(&scripted_error(error));
                                    scripted_content.set_text("");
                                    scripted_guidance.set_text("");
                                    restart_scenario.set_sensitive(false);
                                }
                            }
                            refresh();
                        }
                        Err(error) => {
                            *state.borrow_mut() = None;
                            refresh();
                            status.set_text(&format!(
                                "Réinitialisation non confirmée ({error}). La file locale ou le fil peut avoir été modifié partiellement ; vérifiez l’état rechargé."
                            ));
                        }
                    }
                }
                dialog.close();
            });
            dialog.present();
        });
    }

    let reload_scripted = Rc::new({
        let paths = scripted_paths.clone();
        let current = scripted_view.clone();
        let status_label = scripted_status_label.clone();
        let content = scripted_content.clone();
        let guidance = scripted_guidance.clone();
        let restart = restart_scenario.clone();
        move || match scripted::inspect(&paths, SystemTime::now()) {
            Ok(view) => {
                render_scripted_view(&view, &status_label, &content, &guidance, &restart);
                *current.borrow_mut() = Some(view);
            }
            Err(error) => {
                *current.borrow_mut() = None;
                status_label.set_text(&scripted_error(error));
                content.set_text("");
                guidance.set_text("");
                restart.set_sensitive(false);
            }
        }
    });
    let scripted_reload_callback: ScriptedReload = reload_scripted.clone();
    *scripted_reload.borrow_mut() = Some(scripted_reload_callback);
    {
        let paths = scripted_paths.clone();
        let current = scripted_view.clone();
        let selected = selected.clone();
        let reload = reload_scripted.clone();
        let status_label = scripted_status_label.clone();
        let content = scripted_content.clone();
        let guidance = scripted_guidance.clone();
        let restart = restart_scenario.clone();
        let projection = follow_up_projection.clone();
        start_scenario.connect_clicked(move |_| {
            let Some(view) = current.borrow().as_ref().cloned() else {
                reload();
                return;
            };
            match scripted::apply(
                &paths,
                &view.revision,
                ScenarioCommand::Start(selected.get()),
                SystemTime::now(),
            ) {
                Ok(view) => {
                    render_scripted_view(&view, &status_label, &content, &guidance, &restart);
                    *current.borrow_mut() = Some(view);
                    refresh_follow_up_projection(&projection);
                }
                Err(error) => {
                    reload();
                    status_label.set_text(&scripted_error(error));
                    refresh_follow_up_projection(&projection);
                }
            }
        });
    }
    {
        let paths = scripted_paths.clone();
        let current = scripted_view.clone();
        let reload = reload_scripted.clone();
        let status_label = scripted_status_label.clone();
        let content = scripted_content.clone();
        let guidance = scripted_guidance.clone();
        let restart = restart_scenario.clone();
        let projection = follow_up_projection.clone();
        show_pending.connect_clicked(move |_| {
            let Some(view) = current.borrow().as_ref().cloned() else {
                reload();
                return;
            };
            match scripted::apply(
                &paths,
                &view.revision,
                ScenarioCommand::ShowPending,
                SystemTime::now(),
            ) {
                Ok(view) => {
                    render_scripted_view(&view, &status_label, &content, &guidance, &restart);
                    *current.borrow_mut() = Some(view);
                    refresh_follow_up_projection(&projection);
                }
                Err(error) => {
                    reload();
                    status_label.set_text(&scripted_error(error));
                    refresh_follow_up_projection(&projection);
                }
            }
        });
    }
    {
        let paths = scripted_paths.clone();
        let current = scripted_view.clone();
        let reload = reload_scripted.clone();
        let status_label = scripted_status_label.clone();
        let content = scripted_content.clone();
        let guidance = scripted_guidance.clone();
        let restart = restart_scenario.clone();
        let projection = follow_up_projection.clone();
        stop_scenario.connect_clicked(move |_| {
            let result =
                apply_scripted_monotonic(&paths, current.borrow().as_ref(), ScenarioCommand::Stop);
            match result {
                Ok(view) => {
                    render_scripted_view(&view, &status_label, &content, &guidance, &restart);
                    *current.borrow_mut() = Some(view);
                    refresh_follow_up_projection(&projection);
                }
                Err(error) => {
                    reload();
                    status_label.set_text(&scripted_error(error));
                    refresh_follow_up_projection(&projection);
                }
            }
        });
    }
    {
        let paths = scripted_paths.clone();
        let current = scripted_view.clone();
        let reload = reload_scripted.clone();
        let status_label = scripted_status_label.clone();
        let guidance = scripted_guidance.clone();
        let content = scripted_content.clone();
        let restart = restart_scenario.clone();
        let projection = follow_up_projection.clone();
        danger_scenario.connect_clicked(move |_| {
            let result = apply_scripted_monotonic(
                &paths,
                current.borrow().as_ref(),
                ScenarioCommand::ImmediateDangerFixture,
            );
            match result {
                Ok(view) => {
                    render_scripted_view(&view, &status_label, &content, &guidance, &restart);
                    *current.borrow_mut() = Some(view);
                    refresh_follow_up_projection(&projection);
                }
                Err(error) => {
                    reload();
                    status_label.set_text(&scripted_error(error));
                    refresh_follow_up_projection(&projection);
                }
            }
        });
    }
    {
        let paths = scripted_paths.clone();
        let current = scripted_view.clone();
        let reload = reload_scripted.clone();
        let window = window.clone();
        let status_label = scripted_status_label.clone();
        let content = scripted_content.clone();
        let guidance = scripted_guidance.clone();
        let restart = restart_scenario.clone();
        let projection = follow_up_projection.clone();
        restart_scenario.connect_clicked(move |_| {
            let Some(view) = current.borrow().as_ref().cloned() else { reload(); return; };
            if matches!(view.status, ScenarioStatus::Idle | ScenarioStatus::Pending) {
                return;
            }
            let dialog = gtk::Dialog::builder().title("Confirmer un nouvel essai scénarisé").transient_for(&window).modal(true).destroy_with_parent(true).build();
            let prompt = gtk::Label::new(Some("Commencer un nouvel essai du seul scénario scénarisé ? Cela quitte son état terminal et efface son aide de danger immédiat s’il y en a une. Le fil rituel, les permissions et l’introduction ne sont pas modifiés."));
            prompt.set_wrap(true);
            dialog.content_area().append(&prompt);
            dialog.add_button("Annuler", gtk::ResponseType::Cancel);
            dialog.add_button("Nouvel essai", gtk::ResponseType::Accept);
            dialog.set_default_response(gtk::ResponseType::Cancel);
            let paths = paths.clone();
            let current = current.clone();
            let reload = reload.clone();
            let status_label = status_label.clone();
            let content = content.clone();
            let guidance = guidance.clone();
            let restart = restart.clone();
            let projection = projection.clone();
            dialog.connect_response(move |dialog, response| {
                if response == gtk::ResponseType::Accept {
                    match scripted::restart_trial(&paths, &view.revision, SystemTime::now()) {
                        Ok(view) => {
                            render_scripted_view(&view, &status_label, &content, &guidance, &restart);
                            *current.borrow_mut() = Some(view);
                            refresh_follow_up_projection(&projection);
                        }
                        Err(error) => {
                            reload();
                            status_label.set_text(&scripted_error(error));
                            refresh_follow_up_projection(&projection);
                        }
                    }
                }
                dialog.close();
            });
            dialog.present();
        });
    }
    stop.connect_clicked({
        let paths = scripted_paths.clone();
        let current = scripted_view.clone();
        let reload = reload_scripted.clone();
        let status_label = scripted_status_label.clone();
        let content = scripted_content.clone();
        let guidance = scripted_guidance.clone();
        let restart = restart_scenario.clone();
        let projection = follow_up_projection.clone();
        let window = window.clone();
        move |_| {
            let result =
                apply_scripted_monotonic(&paths, current.borrow().as_ref(), ScenarioCommand::Stop);
            match result {
                Ok(view) => {
                    render_scripted_view(&view, &status_label, &content, &guidance, &restart);
                    *current.borrow_mut() = Some(view);
                    refresh_follow_up_projection(&projection);
                    window.close();
                }
                Err(error) => {
                    reload();
                    status_label.set_text(&scripted_error(error));
                    refresh_follow_up_projection(&projection);
                }
            }
        }
    });
    crate::theme::add_selector(&window);
    window.present();
}

#[cfg(test)]
mod tests {
    use super::*;
    use carnet_echo::community::{queue, thread};
    use std::fs;

    #[test]
    fn fresh_revocation_hides_cached_thread_and_disables_thread_controls() {
        let visibility = thread_visibility(true, false, false, false);
        assert_eq!(
            visibility,
            ThreadVisibility {
                content: false,
                replies: false,
                discard: false,
            }
        );
        let allowed = thread_visibility(true, true, false, false);
        assert_eq!(
            allowed,
            ThreadVisibility {
                content: true,
                replies: true,
                discard: true,
            }
        );
    }

    #[test]
    fn follow_up_offers_require_a_loaded_thread_and_safe_inspected_scenario() {
        let pending = Some(41);
        assert_eq!(
            follow_up_availability(
                false,
                true,
                true,
                false,
                false,
                pending,
                Some(ScenarioStatus::Idle),
            ),
            FollowUpAvailability {
                prepare: false,
                receive: false,
            }
        );
        for status in [ScenarioStatus::Stopped, ScenarioStatus::DangerHelp] {
            assert_eq!(
                follow_up_availability(true, true, true, false, false, pending, Some(status)),
                FollowUpAvailability {
                    prepare: false,
                    receive: false,
                }
            );
        }
        assert_eq!(
            follow_up_availability(true, true, true, false, false, pending, None),
            FollowUpAvailability {
                prepare: false,
                receive: false,
            }
        );
        assert_eq!(
            follow_up_availability(
                true,
                true,
                true,
                false,
                false,
                None,
                Some(ScenarioStatus::Idle),
            ),
            FollowUpAvailability {
                prepare: true,
                receive: false,
            }
        );
        assert_eq!(
            follow_up_availability(
                true,
                true,
                true,
                false,
                false,
                pending,
                Some(ScenarioStatus::Pending),
            ),
            FollowUpAvailability {
                prepare: false,
                receive: true,
            }
        );
        assert_eq!(
            follow_up_availability(
                true,
                true,
                true,
                false,
                true,
                pending,
                Some(ScenarioStatus::Idle),
            ),
            FollowUpAvailability {
                prepare: false,
                receive: false,
            }
        );
    }

    #[test]
    #[ignore = "requires a desktop display"]
    fn disclosure_dialog_processes_only_its_first_response() {
        gtk::init().expect("initialize GTK display");

        let first = gtk::Dialog::new();
        let first_status = gtk::Label::new(None);
        let first_responses = Rc::new(RefCell::new(Vec::new()));
        connect_disclosure_response_once(&first, Rc::new(std::cell::Cell::new(false)), {
            let first_responses = first_responses.clone();
            let first_status = first_status.clone();
            move |response| {
                first_responses.borrow_mut().push(response);
                first_status.set_text(match response {
                    gtk::ResponseType::Accept => "successful receipt retained",
                    _ => "receipt overwritten by a duplicate response",
                });
            }
        });
        first.emit_by_name::<()>("response", &[&i32::from(gtk::ResponseType::Accept)]);
        first.emit_by_name::<()>("response", &[&i32::from(gtk::ResponseType::Cancel)]);
        assert_eq!(*first_responses.borrow(), [gtk::ResponseType::Accept]);
        assert_eq!(first_status.text(), "successful receipt retained");

        let second = gtk::Dialog::new();
        let second_status = gtk::Label::new(None);
        let second_responses = Rc::new(RefCell::new(Vec::new()));
        connect_disclosure_response_once(&second, Rc::new(std::cell::Cell::new(false)), {
            let second_responses = second_responses.clone();
            let second_status = second_status.clone();
            move |response| {
                second_responses.borrow_mut().push(response);
                second_status.set_text(match response {
                    gtk::ResponseType::Cancel => "independent cancellation",
                    _ => "another dialog overwrote this state",
                });
            }
        });
        second.emit_by_name::<()>("response", &[&i32::from(gtk::ResponseType::Cancel)]);
        second.emit_by_name::<()>("response", &[&i32::from(gtk::ResponseType::Accept)]);
        assert_eq!(*second_responses.borrow(), [gtk::ResponseType::Cancel]);
        assert_eq!(first_status.text(), "successful receipt retained");
        assert_eq!(second_status.text(), "independent cancellation");
    }

    #[test]
    fn scripted_panel_uses_an_isolated_sidecar_and_safe_status_labels() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let paths = scripted_paths(
            &directory.path().join(POLICY_NAME),
            &directory.path().join(STORE_NAME),
        );
        assert_eq!(paths.scenario, directory.path().join(SCRIPTED_STORE_NAME));
        let view = scripted::inspect(&paths, SystemTime::now()).expect("inspect idle scenario");
        assert_eq!(view.status, ScenarioStatus::Idle);
        assert!(view.persona_text.is_none());
        assert!(view.guidance.is_none());
        let label = scripted_status(&view);
        assert!(label.contains("Essai 0"));
        assert!(label.contains("Inactif"));
        assert!(!label.contains("I see it differently"));
    }

    #[test]
    fn scripted_projection_restores_only_permitted_persisted_content_and_safety_guidance() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let paths = scripted_paths(
            &directory.path().join(POLICY_NAME),
            &directory.path().join(STORE_NAME),
        );
        let mut policy = Policy::load(&paths.policy).expect("default policy");
        policy.set(
            PERSONA_ID,
            PersonaPolicy {
                nickname: NICKNAME.into(),
                admitted: true,
                may_post: true,
                may_interrupt: false,
                block: PersonaBlock::None,
            },
        );
        policy.save().expect("save explicit posting permission");
        approve_daily_rituals(&paths.policy, true);

        let idle = scripted::inspect(&paths, SystemTime::now()).expect("inspect idle");
        let pending = scripted::apply(
            &paths,
            &idle.revision,
            ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
            SystemTime::now(),
        )
        .expect("start fixture");
        assert_eq!(scripted_projection(&pending).1, "");
        let displayed = scripted::apply(
            &paths,
            &pending.revision,
            ScenarioCommand::ShowPending,
            SystemTime::now(),
        )
        .expect("explicitly show fixture");
        assert!(!scripted_projection(&displayed).1.is_empty());

        let danger = scripted::apply(
            &paths,
            &displayed.revision,
            ScenarioCommand::ImmediateDangerFixture,
            SystemTime::now(),
        )
        .expect("explicit danger fixture");
        let projection = scripted_projection(&danger);
        assert!(projection.1.is_empty());
        assert!(projection.2.contains("contacted nobody"));

        actions::reset(
            &paths.policy,
            &paths.thread,
            PersonaBlock::None,
            SystemTime::now(),
        )
        .expect("reset ritual thread while retaining danger help");
        let after_reset =
            scripted::inspect(&paths, SystemTime::now()).expect("inspect after reset");
        assert_eq!(after_reset.status, ScenarioStatus::DangerHelp);
        assert!(scripted_projection(&after_reset)
            .2
            .contains("contacted nobody"));
    }

    #[test]
    fn interest_refresh_reloads_scripted_projection_without_mutating_its_sidecar() {
        let directory = tempfile::tempdir().unwrap();
        let paths = scripted_paths(
            &directory.path().join(POLICY_NAME),
            &directory.path().join(STORE_NAME),
        );
        admit_persona(&paths.policy).unwrap();
        approve_daily_rituals(&paths.policy, true);
        let idle = scripted::inspect(&paths, SystemTime::now()).unwrap();
        let pending = scripted::apply(
            &paths,
            &idle.revision,
            ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
            SystemTime::now(),
        )
        .unwrap();
        let displayed = scripted::apply(
            &paths,
            &pending.revision,
            ScenarioCommand::ShowPending,
            SystemTime::now(),
        )
        .unwrap();
        assert_eq!(
            scripted_projection(&displayed).1,
            displayed.persona_text.unwrap()
        );
        let sidecar = fs::read(&paths.scenario).unwrap();
        let current = Rc::new(RefCell::new(Some(displayed)));
        let reload: Rc<dyn Fn()> = {
            let paths = paths.clone();
            let current = current.clone();
            Rc::new(move || {
                *current.borrow_mut() = scripted::inspect(&paths, SystemTime::now()).ok();
            })
        };
        let deferred_reload = Rc::new(RefCell::new(Some(reload)));

        approve_daily_rituals(&paths.policy, false);
        reload_scripted_projection(&deferred_reload);

        let refreshed = current.borrow();
        let refreshed = refreshed.as_ref().unwrap();
        assert_eq!(refreshed.status, ScenarioStatus::Displayed);
        assert_eq!(scripted_projection(refreshed).1, "");
        assert_eq!(fs::read(&paths.scenario).unwrap(), sidecar);
    }

    #[test]
    fn monotonic_actions_execute_after_a_missing_ui_snapshot() {
        let stop_directory = tempfile::tempdir().expect("temporary directory");
        let stop_paths = scripted_paths(
            &stop_directory.path().join(POLICY_NAME),
            &stop_directory.path().join(STORE_NAME),
        );
        let idle = scripted::inspect(&stop_paths, SystemTime::now()).expect("inspect idle");
        scripted::apply(
            &stop_paths,
            &idle.revision,
            ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
            SystemTime::now(),
        )
        .expect("start pending fixture");
        let stopped = apply_scripted_monotonic(&stop_paths, None, ScenarioCommand::Stop)
            .expect("execute stop after re-inspection");
        assert_eq!(stopped.status, ScenarioStatus::Stopped);

        let danger_directory = tempfile::tempdir().expect("temporary directory");
        let danger_paths = scripted_paths(
            &danger_directory.path().join(POLICY_NAME),
            &danger_directory.path().join(STORE_NAME),
        );
        let danger =
            apply_scripted_monotonic(&danger_paths, None, ScenarioCommand::ImmediateDangerFixture)
                .expect("execute danger fixture after re-inspection");
        assert_eq!(danger.status, ScenarioStatus::DangerHelp);
        assert!(danger.guidance.is_some());
    }

    #[test]
    fn danger_ui_wording_says_simulation_not_detection_or_contact() {
        let label = "Simuler une déclaration de danger immédiat";
        assert!(label.contains("Simuler"));
        assert!(!label.contains("détecter"));
        let directory = tempfile::tempdir().expect("temporary directory");
        let paths = scripted_paths(
            &directory.path().join(POLICY_NAME),
            &directory.path().join(STORE_NAME),
        );
        let view = scripted::inspect(&paths, SystemTime::now()).expect("inspect idle scenario");
        assert!(
            view.guidance.is_none(),
            "inspection cannot show danger guidance"
        );
        let danger = scripted::apply(
            &paths,
            &view.revision,
            ScenarioCommand::ImmediateDangerFixture,
            SystemTime::now(),
        )
        .expect("explicit danger fixture");
        let guidance = danger.guidance.expect("non-persona guidance");
        assert!(guidance.contains("not detection"));
        assert!(guidance.contains("contacted nobody"));
        assert!(danger.persona_text.is_none());
    }

    fn approve_daily_rituals(path: &Path, enabled: bool) -> actions::InterestSelection {
        let displayed = actions::inspect_interest(path).unwrap();
        actions::set_daily_rituals_approval(path, &displayed, enabled).unwrap()
    }

    fn seeded(path: &Path, block: PersonaBlock) -> PersonaPolicy {
        let settings = PersonaPolicy {
            nickname: "Custom".into(),
            admitted: false,
            may_post: false,
            may_interrupt: true,
            block,
        };
        let mut policy = Policy::load(path).unwrap();
        policy.set(PERSONA_ID, settings.clone());
        policy.set("unrelated", settings.clone());
        policy.save().unwrap();
        settings
    }

    #[test]
    fn contact_settings_summary_exposes_stable_identity_and_current_values() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(POLICY_NAME);
        let mut settings = seeded(&path, PersonaBlock::Indefinitely);
        settings.admitted = true;
        let mut policy = Policy::load(&path).unwrap();
        policy.set(PERSONA_ID, settings);
        policy.save().unwrap();

        let displayed = actions::inspect_contact_controls(&path).unwrap();
        let summary = contact_controls_summary(&displayed);

        assert!(summary.contains(PERSONA_ID));
        assert!(summary.contains("Nom affiché : Custom"));
        assert!(summary.contains("Publication : désactivée"));
        assert!(summary.contains("Interruption : autorisée"));
        assert!(summary.contains("Blocage : blocage indéfini"));
    }

    #[test]
    fn out_of_range_timed_block_is_rendered_without_panicking_or_unblocking() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(POLICY_NAME);
        let deadline = std::time::UNIX_EPOCH
            .checked_add(std::time::Duration::from_secs(10_000_000_000_000))
            .unwrap();
        let mut settings = seeded(&path, PersonaBlock::Until(deadline));
        settings.admitted = true;
        let mut policy = Policy::load(&path).unwrap();
        policy.set(PERSONA_ID, settings);
        policy.save().unwrap();

        let displayed = actions::inspect_contact_controls(&path).unwrap();
        let summary = contact_controls_summary(&displayed);

        assert!(summary.contains("bloquée jusqu’au date UTC hors plage représentable"));
        assert!(actively_blocked(
            PersonaBlock::Until(deadline),
            SystemTime::now()
        ));
        assert_eq!(
            utc_deadline_text(deadline),
            "date UTC hors plage représentable"
        );
    }

    #[test]
    fn stale_main_block_cannot_write_after_rook_is_de_admitted() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(POLICY_NAME);
        let mut settings = seeded(&path, PersonaBlock::None);
        settings.admitted = true;
        settings.may_post = true;
        let mut policy = Policy::load(&path).unwrap();
        policy.set(PERSONA_ID, settings.clone());
        policy.save().unwrap();
        queue::enqueue(
            &path,
            queue::SyntheticContact::Direct {
                sender: PERSONA_ID.into(),
            },
            queue::ContactRight::Post,
            SystemTime::now(),
        )
        .unwrap();
        introductions::present(&path, SystemTime::now()).unwrap();
        let displayed = actions::inspect_contact_controls(&path).unwrap();

        settings.admitted = false;
        let mut policy = Policy::load(&path).unwrap();
        policy.set(PERSONA_ID, settings);
        policy.save().unwrap();
        let before = fs::read(&path).unwrap();

        assert_eq!(
            change_block(&path, &displayed, false).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        let document: serde_json::Value = serde_json::from_slice(&before).unwrap();
        assert!(!document["pending"].as_array().unwrap().is_empty());
        assert_eq!(document["introduction"]["state"], "Pending");
    }

    #[test]
    fn reset_rejects_corruption_without_deleting_the_exact_thread_file() {
        let dir = tempfile::tempdir().unwrap();
        let policy_path = dir.path().join(POLICY_NAME);
        let thread_path = dir.path().join(STORE_NAME);
        admit_persona(&policy_path).unwrap();
        approve_daily_rituals(&policy_path, true);
        let displayed = Policy::load(&policy_path)
            .unwrap()
            .get(PERSONA_ID)
            .unwrap()
            .clone();
        fs::write(&thread_path, b"corrupt thread payload").unwrap();

        let error = permitted_reset(&policy_path, &thread_path, &displayed).unwrap_err();

        assert!(error.contains(&thread_path.display().to_string()));
        assert!(error.contains("Préservez-le"));
        assert_eq!(fs::read(&thread_path).unwrap(), b"corrupt thread payload");
    }

    #[test]
    fn revoked_reply_and_changed_block_reset_leave_thread_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(POLICY_NAME);
        let store = dir.path().join(STORE_NAME);
        admit_persona(&path).unwrap();
        approve_daily_rituals(&path, true);
        let displayed = Policy::load(&path)
            .unwrap()
            .get(PERSONA_ID)
            .unwrap()
            .clone();
        thread::open(&store).unwrap();
        let original = fs::read(&store).unwrap();
        let mut policy = Policy::load(&path).unwrap();
        let mut fresh = displayed.clone();
        fresh.may_post = false;
        policy.set(PERSONA_ID, fresh.clone());
        policy.save().unwrap();
        assert!(permitted_reply(&path, &store, SuppliedReply::Agree).is_err());
        assert_eq!(fs::read(&store).unwrap(), original);
        // An expired block still differs from the block shown when the dialog opened.
        fresh.may_post = true;
        fresh.block = PersonaBlock::Until(std::time::UNIX_EPOCH + std::time::Duration::new(1, 123));
        policy.set(PERSONA_ID, fresh);
        policy.save().unwrap();
        assert!(allowed(&Policy::load(&path).unwrap()));
        assert!(permitted_reset(&path, &store, &displayed).is_err());
        assert_eq!(fs::read(&store).unwrap(), original);
    }

    #[test]
    fn timed_block_uses_exact_contact_deadline_and_matching_unblock_preserves_rights() {
        let deadline = std::time::UNIX_EPOCH + std::time::Duration::new(4_000_000_000, 123);
        assert!(actively_blocked(
            PersonaBlock::Until(deadline),
            deadline - std::time::Duration::from_nanos(1)
        ));
        assert!(!actively_blocked(PersonaBlock::Until(deadline), deadline));
        for block in [PersonaBlock::Indefinitely, PersonaBlock::Until(deadline)] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(POLICY_NAME);
            let mut original = seeded(&path, block);
            let unrelated = original.clone();
            original.admitted = true;
            let mut policy = Policy::load(&path).unwrap();
            policy.set(PERSONA_ID, original.clone());
            policy.save().unwrap();
            let displayed = actions::inspect_contact_controls(&path).unwrap();
            change_block(&path, &displayed, true).unwrap();
            let mut expected = original.clone();
            expected.block = PersonaBlock::None;
            let policy = Policy::load(&path).unwrap();
            assert_eq!(policy.get(PERSONA_ID), Some(&expected));
            assert_eq!(policy.get("unrelated"), Some(&unrelated));
        }
    }

    #[test]
    fn new_admission_grants_post_only_and_reset_can_succeed_after_explicit_approval() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(POLICY_NAME);
        admit_persona(&path).unwrap();
        let policy = Policy::load(&path).unwrap();
        let displayed = policy.get(PERSONA_ID).unwrap();
        assert!(!allowed(&policy));
        assert_eq!(
            displayed,
            &PersonaPolicy {
                nickname: NICKNAME.into(),
                admitted: true,
                may_post: true,
                may_interrupt: false,
                block: PersonaBlock::None
            }
        );
        let store = dir.path().join(STORE_NAME);
        approve_daily_rituals(&path, true);
        thread::open(&store).unwrap();
        thread::reply(&store, SuppliedReply::Agree).unwrap();
        assert!(permitted_reset(&path, &store, displayed)
            .unwrap()
            .reply
            .is_none());
    }

    #[test]
    fn admission_preserves_existing_rights_blocks_and_other_personas() {
        for block in [
            PersonaBlock::Indefinitely,
            PersonaBlock::Until(
                std::time::UNIX_EPOCH + std::time::Duration::new(4_000_000_000, 123_456_789),
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(POLICY_NAME);
            let original = seeded(&path, block);
            admit_persona(&path).unwrap();
            let policy = Policy::load(&path).unwrap();
            let mut expected = original.clone();
            expected.admitted = true;
            assert_eq!(policy.get(PERSONA_ID), Some(&expected));
            assert_eq!(policy.get("unrelated"), Some(&original));
        }
    }

    #[test]
    fn stale_block_cannot_overwrite_a_newer_policy_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(POLICY_NAME);
        let mut expected = seeded(&path, PersonaBlock::None);
        expected.admitted = true;
        let mut policy = Policy::load(&path).unwrap();
        policy.set(PERSONA_ID, expected.clone());
        policy.save().unwrap();
        let displayed = actions::inspect_contact_controls(&path).unwrap();

        expected.block =
            PersonaBlock::Until(std::time::UNIX_EPOCH + std::time::Duration::from_secs(60));
        policy.set(PERSONA_ID, expected.clone());
        policy.save().unwrap();
        let before = fs::read(&path).unwrap();

        assert_eq!(
            change_block(&path, &displayed, false).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(
            Policy::load(&path).unwrap().get(PERSONA_ID),
            Some(&expected)
        );
    }

    #[test]
    fn stale_unblock_rejects_changed_nanosecond_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(POLICY_NAME);
        let deadline = std::time::UNIX_EPOCH + std::time::Duration::new(4_000_000_000, 123);
        let mut original = seeded(&path, PersonaBlock::Until(deadline));
        original.admitted = true;
        let mut policy = Policy::load(&path).unwrap();
        policy.set(PERSONA_ID, original.clone());
        policy.save().unwrap();
        let displayed = actions::inspect_contact_controls(&path).unwrap();
        original.block = PersonaBlock::Until(deadline + std::time::Duration::from_nanos(1));
        policy.set(PERSONA_ID, original.clone());
        policy.save().unwrap();
        let before = fs::read(&path).unwrap();

        assert_eq!(
            change_block(&path, &displayed, true).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(
            Policy::load(&path).unwrap().get(PERSONA_ID),
            Some(&original)
        );
    }

    #[test]
    #[ignore = "requires a desktop display"]
    fn reply_button_handler_requires_fresh_policy_before_persisting_choice() {
        gtk::init().expect("GTK must initialize for this display-dependent test");
        let directory = tempfile::tempdir().expect("temporary directory");
        let policy_path = directory.path().join(POLICY_NAME);
        let thread_path = directory.path().join(STORE_NAME);
        let mut policy = Policy::load(&policy_path).expect("missing policy denies by default");
        let button = gtk::Button::with_label("Je suis d’accord");
        let status = gtk::Label::new(None);
        let state = Rc::new(RefCell::new(None));
        button.connect_clicked({
            let policy_path = policy_path.clone();
            let thread_path = thread_path.clone();
            let status = status.clone();
            let state = state.clone();
            move |_| match permitted_reply(&policy_path, &thread_path, SuppliedReply::Agree) {
                Ok(thread) => *state.borrow_mut() = Some(thread),
                Err(error) => status.set_text(&error),
            }
        });
        button.emit_clicked();
        assert!(!thread_path.exists());
        policy.set(
            PERSONA_ID,
            PersonaPolicy {
                nickname: NICKNAME.into(),
                admitted: true,
                may_post: true,
                may_interrupt: false,
                block: PersonaBlock::None,
            },
        );
        policy.save().expect("admit synthetic persona");
        approve_daily_rituals(&policy_path, true);
        thread::open(&thread_path).expect("load the thread after explicit approval");
        button.emit_clicked();
        assert_eq!(
            state.borrow().as_ref().and_then(Thread::reply_text),
            Some("That sounds worth paying attention to.")
        );
        assert_eq!(
            thread::open(&thread_path).expect("persisted reply").reply,
            Some(SuppliedReply::Agree)
        );
    }

    #[test]
    fn ritual_approval_targets_are_explicit_and_stale_displayed_selection_is_rejected() {
        let directory = tempfile::tempdir().unwrap();
        let policy_path = directory.path().join(POLICY_NAME);
        admit_persona(&policy_path).unwrap();
        let displayed_off = actions::inspect_interest(&policy_path).unwrap();
        assert!(!displayed_off.enabled());
        let thread_path = directory.path().join(STORE_NAME);
        assert_eq!(
            actions::open(&policy_path, &thread_path, SystemTime::now())
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );

        let displayed_on = change_interest(&policy_path, &displayed_off, true).unwrap();
        assert!(displayed_on.enabled());
        actions::open(&policy_path, &thread_path, SystemTime::now()).unwrap();
        actions::reply(
            &policy_path,
            &thread_path,
            SuppliedReply::Agree,
            SystemTime::now(),
        )
        .unwrap();
        let bytes = fs::read(&thread_path).unwrap();

        let displayed_off_again = change_interest(&policy_path, &displayed_on, false).unwrap();
        assert!(!displayed_off_again.enabled());
        assert_eq!(fs::read(&thread_path).unwrap(), bytes);
        assert_eq!(
            actions::open(&policy_path, &thread_path, SystemTime::now())
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );
        let reenabled = change_interest(&policy_path, &displayed_off_again, true).unwrap();
        assert_eq!(
            actions::open(&policy_path, &thread_path, SystemTime::now())
                .unwrap()
                .reply,
            Some(SuppliedReply::Agree)
        );
        assert!(reenabled.enabled());

        let stale = actions::inspect_interest(&policy_path).unwrap();
        let mut policy = Policy::load(&policy_path).unwrap();
        policy.set(
            "unrelated",
            PersonaPolicy {
                nickname: "Other".into(),
                admitted: false,
                may_post: false,
                may_interrupt: false,
                block: PersonaBlock::None,
            },
        );
        policy.save().unwrap();
        assert_eq!(
            change_interest(&policy_path, &stale, false)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert!(actions::inspect_interest(&policy_path).unwrap().enabled());
    }

    #[test]
    fn synthetic_policy_requires_explicit_admission_and_keeps_permissions_separate() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join(POLICY_NAME);
        let mut policy = Policy::load(&path).expect("missing policy denies by default");
        assert!(!allowed(&policy));
        policy.set(
            PERSONA_ID,
            PersonaPolicy {
                nickname: NICKNAME.into(),
                admitted: true,
                may_post: true,
                may_interrupt: false,
                block: PersonaBlock::None,
            },
        );
        policy.save().expect("persist admission");
        let policy = Policy::load(&path).expect("reload policy");
        assert!(!allowed(&policy));
        approve_daily_rituals(&path, true);
        let policy = Policy::load(&path).expect("reload explicit ritual approval");
        assert!(allowed(&policy));
        assert!(!policy.allows_interruption(
            PERSONA_ID,
            SystemTime::now(),
            &ContactBlocks::default()
        ));
    }

    #[test]
    fn store_open_error_includes_exact_path_and_recovery_guidance() {
        let path = Path::new("/tmp/community-demo-thread.json");
        let message = open_error_text(
            path,
            std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        );
        assert!(message.contains("/tmp/community-demo-thread.json"));
        assert!(message.contains("Vérifiez les droits d’écriture"));
    }

    fn offered_introduction(path: &Path) -> IntroductionView {
        admit_persona(&path.join(POLICY_NAME)).unwrap();
        introductions::present(path.join(POLICY_NAME), SystemTime::now()).unwrap()
    }

    #[test]
    fn introduction_terms_explain_missing_kit_defaults_and_neutral_status() {
        let directory = tempfile::tempdir().unwrap();
        let view = offered_introduction(directory.path());
        let terms = introduction_terms(&view);
        assert!(terms.contains("publication autorisée"));
        assert!(terms.contains("interruption non autorisée"));
        assert!(terms.contains("Aucune conversation n’est créée"));
        assert_eq!(
            introduction_status(IntroductionState::NotOffered),
            "Aucune introduction consultée."
        );
        assert_eq!(
            introduction_status(IntroductionState::Declined),
            "Introduction refusée."
        );
    }

    #[test]
    fn introduction_terms_report_existing_kit_rights_nickname_and_block() {
        let directory = tempfile::tempdir().unwrap();
        admit_persona(&directory.path().join(POLICY_NAME)).unwrap();
        let mut policy = Policy::load(directory.path().join(POLICY_NAME)).unwrap();
        policy.set(
            "persona:synthetic-02",
            PersonaPolicy {
                nickname: "Kit personnalisé".into(),
                admitted: false,
                may_post: false,
                may_interrupt: true,
                block: PersonaBlock::None,
            },
        );
        policy.save().unwrap();
        let view =
            introductions::present(directory.path().join(POLICY_NAME), SystemTime::now()).unwrap();
        let terms = introduction_terms(&view);
        assert!(terms.contains("seule l’admission de Kit change"));
        assert!(terms.contains("Kit personnalisé"));
        assert!(terms.contains("publication non autorisée"));
        assert!(terms.contains("interruption autorisée"));
        assert!(terms.contains("blocage aucun"));
    }

    #[test]
    fn stale_introduction_decision_consumes_displayed_intent_without_mutating_policy() {
        let directory = tempfile::tempdir().unwrap();
        let mut view = offered_introduction(directory.path());
        let mut displayed = view.intent.take();
        let mut policy = Policy::load(directory.path().join(POLICY_NAME)).unwrap();
        policy.set(
            "unrelated",
            PersonaPolicy {
                nickname: "Other".into(),
                admitted: false,
                may_post: false,
                may_interrupt: false,
                block: PersonaBlock::None,
            },
        );
        policy.save().unwrap();

        let error = decide_introduction(
            &directory.path().join(POLICY_NAME),
            &mut displayed,
            IntroductionDecision::Accept,
        )
        .unwrap_err();

        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(displayed.is_none());
        assert_eq!(
            introductions::inspect(directory.path().join(POLICY_NAME), SystemTime::now())
                .unwrap()
                .state,
            IntroductionState::Pending
        );
        assert!(decide_introduction(
            &directory.path().join(POLICY_NAME),
            &mut displayed,
            IntroductionDecision::Accept
        )
        .is_err());
    }

    #[test]
    fn decision_io_error_consumes_displayed_intent() {
        let directory = tempfile::tempdir().unwrap();
        let mut view = offered_introduction(directory.path());
        let mut displayed = view.intent.take();
        let policy_path = directory.path().join(POLICY_NAME);
        fs::write(&policy_path, b"invalid policy").unwrap();

        let error =
            decide_introduction(&policy_path, &mut displayed, IntroductionDecision::Decline)
                .unwrap_err();

        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(displayed.is_none());
        assert_eq!(fs::read(&policy_path).unwrap(), b"invalid policy");
    }

    #[test]
    fn malformed_policy_is_not_replaced() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join(POLICY_NAME);
        fs::write(&path, b"invalid").expect("write malformed policy");
        assert!(Policy::load(&path).is_err());
        assert_eq!(fs::read(path).expect("policy stays intact"), b"invalid");
    }
}
