use super::{Persona, Widgets};
use crate::theme;
use gtk::prelude::*;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, rc::Rc};

const DEFAULT_INSET: f64 = 14.0;

#[derive(Deserialize, Serialize)]
struct Preferences {
    version: u8,
    theme: String,
    outgoing: String,
    personas: BTreeMap<String, String>,
    names: bool,
    left: i32,
    right: i32,
    offset: i32,
}

pub(super) struct Appearance {
    theme: gtk::DropDown,
    save_status: gtk::Label,
    names: gtk::CheckButton,
    left: gtk::SpinButton,
    right: gtk::SpinButton,
    offset: gtk::SpinButton,
    accent: gtk::DropDown,
    contacts: Vec<(String, gtk::DropDown)>,
    fallback: gtk::Label,
}

fn pixels(label: &str, min: f64, max: f64, default: f64) -> (gtk::Box, gtk::SpinButton) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let input = gtk::SpinButton::with_range(min, max, 1.0);
    input.set_numeric(true);
    input.set_value(default);
    let caption = gtk::Label::new(Some(label));
    caption.add_css_class("iw-caption");
    caption.set_mnemonic_widget(Some(&input));
    caption.set_xalign(0.0);
    caption.set_hexpand(true);
    row.append(&caption);
    row.append(&input);
    (row, input)
}

pub(super) fn settings_popover(
    window: &gtk::ApplicationWindow,
    gear: &gtk::MenuButton,
) -> gtk::Popover {
    // Avoid a modal pointer grab: the gear must remain clickable after using a dropdown.
    let popover = gtk::Popover::builder().autohide(false).build();
    gear.set_popover(Some(&popover));
    let outside = gtk::GestureClick::new();
    outside.set_button(0);
    outside.set_propagation_phase(gtk::PropagationPhase::Capture);
    outside.connect_pressed({
        let gear = gear.downgrade();
        move |gesture, _, x, y| {
            let window = gesture.widget();
            let Some(gear) = gear.upgrade() else {
                return;
            };
            if !gear.popover().is_some_and(|p| p.is_mapped()) {
                return;
            }
            // Nested popups have their own surface; their coordinates are not window-relative.
            if gesture.current_event().and_then(|event| event.surface())
                != window.native().map(|native| native.surface())
            {
                return;
            }
            let hit = window.pick(x, y, gtk::PickFlags::DEFAULT);
            if !hit.is_some_and(|w| w == gear || w.is_ancestor(&gear)) {
                gear.popdown();
            }
        }
    });
    window.add_controller(outside);

    popover
}

impl Appearance {
    pub(super) fn install(
        window: &gtk::ApplicationWindow,
        transcript: &gtk::Box,
        popover: &gtk::Popover,
        settings: &gtk::Box,
    ) -> Self {
        let theme = theme::community_selector(window);
        let accent = theme::accent_selector(transcript);
        let names = gtk::CheckButton::with_label("Afficher les noms dans les bulles");
        let fallback = gtk::Label::builder()
            .label("Contraste du système : noms visibles et couleurs natives.")
            .wrap(true)
            .max_width_chars(32)
            .build();
        let (left_row, left) = pixels("Gauche", 4.0, 40.0, DEFAULT_INSET);
        let (right_row, right) = pixels("Droite", 4.0, 40.0, DEFAULT_INSET);
        let (offset_row, offset) = pixels("Retrait de vos bulles (px)", 0.0, 96.0, 24.0);
        let reset = gtk::Button::with_label("Rétablir les marges");
        reset.connect_clicked({
            let left = left.clone();
            let right = right.clone();
            move |_| {
                left.set_value(DEFAULT_INSET);
                right.set_value(DEFAULT_INSET);
            }
        });

        let open = gtk::Button::with_label("Apparence  →");
        let back = gtk::Button::with_label("←  Retour aux paramètres");
        for (button, name) in [(&open, "Apparence"), (&back, "Retour aux paramètres")] {
            button.add_css_class("iw-navigation");
            button.update_property(&[gtk::accessible::Property::Label(name)]);
        }
        let mut child = settings.first_child();
        while let Some(widget) = child {
            if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                label.add_css_class("iw-caption");
                label.set_xalign(0.0);
            }
            child = widget.next_sibling();
        }
        settings.prepend(&open);
        let page = gtk::Box::new(gtk::Orientation::Vertical, 8);
        page.append(&back);
        let add_choice = |label: &str, choice: &gtk::DropDown| {
            let caption = gtk::Label::new(Some(label));
            caption.set_xalign(0.0);
            caption.add_css_class("iw-caption");
            caption.set_mnemonic_widget(Some(choice));
            let group = gtk::Box::new(gtk::Orientation::Vertical, 4);
            group.append(&caption);
            group.append(choice);
            page.append(&group);
        };
        add_choice("Thème", &theme);
        add_choice("Couleur de vos bulles", &accent);
        let mut contacts = Vec::new();
        for persona in Persona::ALL {
            let label = format!("Couleur des bulles de {}", persona.name());
            let choice = theme::color_choice(&label);
            add_choice(&label, &choice);
            contacts.push((format!("iw-persona-{}", persona.id()), choice));
        }
        page.append(&names);
        page.append(&fallback);
        page.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        page.append(&offset_row);
        let margins = gtk::Label::new(Some("Marges intérieures (px)"));
        margins.add_css_class("iw-caption");
        margins.set_xalign(0.0);
        page.append(&margins);
        page.append(&left_row);
        page.append(&right_row);
        page.append(&reset);
        let save_status = gtk::Label::builder()
            .label("Enregistrement automatique sur cet appareil")
            .wrap(true)
            .max_width_chars(32)
            .xalign(0.0)
            .build();
        page.insert_child_after(&save_status, Some(&back));

        let pages = gtk::Stack::builder()
            .vhomogeneous(false)
            .hhomogeneous(true)
            .build();
        pages.add_named(settings, Some("settings"));
        pages.add_named(&page, Some("appearance"));
        // Keep the side gutters outside the viewport so focus scrolling cannot hide them.
        pages.set_margin_top(6);
        pages.set_margin_bottom(6);
        let scroll = gtk::ScrolledWindow::builder()
            .overlay_scrolling(false)
            .vscrollbar_policy(gtk::PolicyType::Always)
            .propagate_natural_width(true)
            .min_content_width(340)
            .margin_start(6)
            .margin_end(6)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(420)
            .child(&pages)
            .build();
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
        panel.add_css_class("iw-settings");
        panel.set_margin_start(10);
        panel.set_margin_end(10);
        panel.set_margin_top(6);
        panel.set_margin_bottom(8);
        let close = gtk::Button::with_label("Fermer");
        close.connect_clicked({
            let popover = popover.downgrade();
            move |_| {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
            }
        });
        panel.append(&scroll);
        panel.append(&close);
        popover.set_child(Some(&panel));
        for (button, target, focus) in [(&open, "appearance", &back), (&back, "settings", &open)] {
            let pages = pages.downgrade();
            let focus = focus.downgrade();
            button.connect_clicked(move |_| {
                if let (Some(pages), Some(focus)) = (pages.upgrade(), focus.upgrade()) {
                    pages.set_visible_child_name(target);
                    focus.grab_focus();
                }
            });
        }
        popover.connect_closed(move |_| {
            pages.set_visible_child_name("settings");
            scroll.vadjustment().set_value(0.0);
        });
        Self {
            theme,
            save_status,
            names,
            left,
            right,
            offset,
            contacts,
            accent,
            fallback,
        }
    }

    fn restore(&self, store: &super::WorldStore) -> io::Result<()> {
        let Some(bytes) = store.read_appearance()? else {
            return Ok(());
        };
        let prefs: Preferences = serde_json::from_slice(&bytes)?;
        if prefs.version != 1 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.theme.set_selected(match prefs.theme.as_str() {
            "dark" => 1,
            "cherry" => 2,
            _ => 0,
        });
        self.accent
            .set_selected(theme::color_index(&prefs.outgoing));
        for (persona, (_, choice)) in Persona::ALL.iter().zip(&self.contacts) {
            if let Some(color) = prefs.personas.get(persona.id()) {
                choice.set_selected(theme::color_index(color));
            }
        }
        self.names.set_active(prefs.names);
        // Spin buttons enforce the same bounds for saved and manually entered values.
        self.left.set_value(f64::from(prefs.left));
        self.right.set_value(f64::from(prefs.right));
        self.offset.set_value(f64::from(prefs.offset));
        Ok(())
    }

    fn save(&self, store: &super::WorldStore) -> io::Result<()> {
        let prefs = Preferences {
            version: 1,
            theme: match self.theme.selected() {
                1 => "dark",
                2 => "cherry",
                _ => "system",
            }
            .into(),
            outgoing: theme::color_id(self.accent.selected()).into(),
            personas: Persona::ALL
                .iter()
                .zip(&self.contacts)
                .map(|(persona, (_, choice))| {
                    (
                        persona.id().into(),
                        theme::color_id(choice.selected()).into(),
                    )
                })
                .collect(),
            names: self.names.is_active(),
            left: self.left.value_as_int(),
            right: self.right.value_as_int(),
            offset: self.offset.value_as_int(),
        };
        store.write_appearance(&serde_json::to_vec(&prefs)?)
    }

    pub(super) fn connect(window: &gtk::ApplicationWindow, widgets: &Rc<Widgets>) {
        let appearance = &widgets.appearance;
        let writable = appearance.restore(&widgets.session.borrow().store).is_ok();
        if !writable {
            appearance
                .save_status
                .set_text("Préférences illisibles. Modifications temporaires uniquement.");
        }
        let weak = Rc::downgrade(widgets);
        let refresh = move || {
            if let Some(widgets) = weak.upgrade() {
                Self::refresh(&widgets);
            }
        };
        let weak = Rc::downgrade(widgets);
        let changed = move || {
            let Some(widgets) = weak.upgrade() else {
                return;
            };
            Self::refresh(&widgets);
            if writable {
                let style = &widgets.appearance;
                let saved = style.save(&widgets.session.borrow().store).is_ok();
                style.save_status.set_text(if saved {
                    "Préférences enregistrées sur cet appareil"
                } else {
                    "Échec de l’enregistrement. Modifications temporaires uniquement."
                });
            }
        };
        for choice in [&appearance.theme, &appearance.accent]
            .into_iter()
            .chain(appearance.contacts.iter().map(|(_, choice)| choice))
        {
            let changed = changed.clone();
            choice.connect_selected_notify(move |_| changed());
        }
        for spin in [&appearance.left, &appearance.right, &appearance.offset] {
            let changed = changed.clone();
            spin.connect_value_changed(move |_| changed());
        }
        appearance.names.connect_toggled(move |_| changed());
        if let Some(surface) = window.child() {
            surface.connect_css_classes_notify(move |_| refresh());
        }
        Self::refresh(widgets);
    }

    fn refresh(widgets: &Widgets) {
        let style = &widgets.appearance;
        let native = theme::needs_visible_names(&widgets.transcript);
        style.fallback.set_visible(native);
        style.names.set_sensitive(!native);
        style.accent.set_sensitive(!native);
        for (_, choice) in &style.contacts {
            choice.set_sensitive(!native);
        }
        let adjustment = widgets.transcript_scroll.vadjustment();
        let top = adjustment.value();
        let mut anchor = None;
        let mut row = widgets.transcript.first_child();
        while let Some(widget) = row {
            if anchor.is_none() {
                if let Some(bounds) = widget.compute_bounds(&widgets.transcript) {
                    let y = f64::from(bounds.y());
                    if y + f64::from(bounds.height()) > top {
                        anchor = Some((widget.downgrade(), top - y));
                    }
                }
            }
            if let Some(card) = widget.first_child() {
                style.apply(&card);
            }
            row = widget.next_sibling();
        }
        if let Some((row, offset)) = anchor {
            super::position_transcript(widgets, row, None, offset);
        }
    }

    pub(super) fn apply(&self, card: &gtk::Widget) {
        if card.has_css_class("iw-outgoing") {
            card.set_margin_end(self.offset.value_as_int());
        } else if let Some((_, choice)) = self
            .contacts
            .iter()
            .find(|(class, _)| card.has_css_class(class))
        {
            theme::apply_color(card, choice.selected());
        }
        let show = self.names.is_active()
            || !self.names.is_sensitive()
            || card.has_css_class("iw-unknown");
        let mut child = card.first_child();
        while let Some(widget) = child {
            widget.set_margin_start(self.left.value_as_int());
            widget.set_margin_end(self.right.value_as_int());
            if widget.has_css_class("iw-speaker") {
                widget.set_visible(show);
            }
            child = widget.next_sibling();
        }
    }
}
