use gtk::{
    gdk::{Key, ModifierType as Mod},
    glib::Propagation,
    prelude::*,
};

const MIN: i32 = 70;
const MAX: i32 = 200;
const STEP: i32 = 10;
const NORMAL: i32 = 100;

// One class on the content root scales inherited fonts exactly once. Keep the
// desktop's own font settings, window decorations and other windows untouched.
pub(crate) fn stylesheet() -> String {
    (MIN..=MAX)
        .step_by(STEP as usize)
        .map(|size| format!(".iw-zoom-{size} {{ font-size: {size}%; }}\n"))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Larger,
    Smaller,
    Reset,
}

impl Change {
    fn apply(self, zoom: &gtk::Adjustment) {
        let current = zoom.value() as i32;
        let next = match self {
            Self::Larger => current + STEP,
            Self::Smaller => current - STEP,
            Self::Reset => NORMAL,
        };
        zoom.set_value(next.into());
    }
}

fn control_only(mods: Mod) -> bool {
    mods.contains(Mod::CONTROL_MASK)
        && !mods.intersects(
            Mod::ALT_MASK | Mod::SUPER_MASK | Mod::META_MASK | Mod::HYPER_MASK | Mod::SHIFT_MASK,
        )
}

fn shortcut(key: Key, mods: Mod) -> Option<Change> {
    // Shift is required for '+' and for digits on some keyboard layouts.
    if !control_only(mods & !Mod::SHIFT_MASK) {
        return None;
    }
    match key {
        Key::plus | Key::equal | Key::KP_Add => Some(Change::Larger),
        Key::minus | Key::KP_Subtract => Some(Change::Smaller),
        Key::_0 | Key::KP_0 => Some(Change::Reset),
        _ => None,
    }
}

fn surface_units(controller: &gtk::EventControllerScroll) -> bool {
    #[cfg(feature = "gtk48")]
    {
        controller.unit() == gtk::gdk::ScrollUnit::Surface
    }
    #[cfg(not(feature = "gtk48"))]
    {
        // Before GTK 4.8 all scroll deltas were expressed in wheel units.
        gtk::check_version(4, 8, 0).is_none()
            && controller
                .current_event_device()
                .is_some_and(|device| device.source() == gtk::gdk::InputSource::Touchpad)
    }
}

fn wheel_steps(remainder: &std::cell::Cell<f64>, dy: f64, mods: Mod, surface: bool) -> Option<i32> {
    if !control_only(mods) || dy == 0.0 {
        remainder.set(0.0);
        return None;
    }
    let steps = if surface { dy / 40.0 } else { dy };
    let delta = remainder.get() - steps;
    remainder.set(delta.fract());
    Some((delta as i32).clamp(-3, 3))
}

fn button(zoom: &gtk::Adjustment, change: Change, icon: &str, hint: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_tooltip_text(Some(hint));
    button.update_property(&[gtk::accessible::Property::Label(hint)]);
    let zoom = zoom.downgrade();
    button.connect_clicked(move |_| {
        if let Some(zoom) = zoom.upgrade() {
            change.apply(&zoom);
        }
    });
    button
}

pub(crate) fn install(window: &gtk::ApplicationWindow, content: &gtk::Box, settings: &gtk::Box) {
    let zoom = gtk::Adjustment::new(
        NORMAL.into(),
        MIN.into(),
        MAX.into(),
        STEP.into(),
        STEP.into(),
        0.0,
    );
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.set_halign(gtk::Align::Center);
    let smaller = button(
        &zoom,
        Change::Smaller,
        "list-remove-symbolic",
        "Réduire le texte (Ctrl+−)",
    );
    let larger = button(
        &zoom,
        Change::Larger,
        "list-add-symbolic",
        "Agrandir le texte (Ctrl++)",
    );
    let reset = button(
        &zoom,
        Change::Reset,
        "zoom-original-symbolic",
        "Rétablir la taille du texte (Ctrl+0)",
    );
    let percent = gtk::Label::new(None);
    percent.set_width_chars(6);
    row.append(&smaller);
    row.append(&percent);
    row.append(&larger);
    row.append(&reset);
    settings.append(&gtk::Label::new(Some("Taille du texte")));
    settings.append(&row);
    settings.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

    let content = content.downgrade();
    let previous = std::cell::Cell::new(NORMAL);
    let update = move |zoom: &gtk::Adjustment| {
        let size = zoom.value() as i32;
        if let Some(content) = content.upgrade() {
            content.remove_css_class(&format!("iw-zoom-{}", previous.replace(size)));
            content.add_css_class(&format!("iw-zoom-{size}"));
        }
        percent.set_text(&format!("{size} %"));
        let focus_larger =
            (size == MIN && smaller.has_focus()) || (size == NORMAL && reset.has_focus());
        let focus_smaller = size == MAX && larger.has_focus();
        smaller.set_sensitive(size > MIN);
        larger.set_sensitive(size < MAX);
        reset.set_sensitive(size != NORMAL);
        if focus_larger {
            larger.grab_focus();
        } else if focus_smaller {
            smaller.grab_focus();
        }
    };
    update(&zoom);
    zoom.connect_value_changed(update);

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed({
        let zoom = zoom.clone();
        move |_, key, _, mods| {
            let Some(change) = shortcut(key, mods) else {
                return Propagation::Proceed;
            };
            change.apply(&zoom);
            Propagation::Stop
        }
    });
    window.add_controller(keys);
    // DISCRETE would consume fractional touchpad events before we can check Ctrl.
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
    let remainder = std::rc::Rc::new(std::cell::Cell::new(0.0));
    scroll.connect_scroll_end({
        let remainder = remainder.clone();
        move |_| remainder.set(0.0)
    });
    scroll.connect_scroll(move |controller, _, dy| {
        let Some(steps) = wheel_steps(
            &remainder,
            dy,
            controller.current_event_state(),
            surface_units(controller),
        ) else {
            return Propagation::Proceed;
        };
        zoom.set_value(zoom.value() + f64::from(steps * STEP));
        Propagation::Stop
    });
    window.add_controller(scroll);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_shortcuts_leave_typing_and_normal_scrolling_alone() {
        let ctrl = Mod::CONTROL_MASK;
        for (key, change) in [
            (Key::plus, Change::Larger),
            (Key::equal, Change::Larger),
            (Key::KP_Add, Change::Larger),
            (Key::minus, Change::Smaller),
            (Key::KP_Subtract, Change::Smaller),
            (Key::_0, Change::Reset),
            (Key::KP_0, Change::Reset),
        ] {
            assert_eq!(shortcut(key, ctrl), Some(change));
            assert_eq!(shortcut(key, ctrl | Mod::SHIFT_MASK), Some(change));
            assert_eq!(shortcut(key, Mod::empty()), None);
            assert_eq!(shortcut(key, ctrl | Mod::ALT_MASK), None);
        }
        assert_eq!(shortcut(Key::Return, ctrl), None);
        let remainder = std::cell::Cell::new(0.0);
        assert_eq!(wheel_steps(&remainder, -3.0, ctrl, true), Some(0));
        assert_eq!(wheel_steps(&remainder, -37.0, ctrl, true), Some(1));
        let wheel = |dy, mods| wheel_steps(&remainder, dy, mods, false);
        assert_eq!(wheel(-1.0, ctrl), Some(1));
        assert_eq!(wheel(2.0, ctrl), Some(-2));
        assert_eq!(wheel(0.0, ctrl), None);
        assert_eq!(wheel(-0.5, ctrl), Some(0));
        assert_eq!(wheel(0.1, Mod::empty()), None);
        assert_eq!(wheel(-0.5, ctrl), Some(0));
        assert_eq!(wheel(-0.5, ctrl), Some(1));
        assert_eq!(wheel(1.0, ctrl | Mod::SHIFT_MASK), None);
    }
}
