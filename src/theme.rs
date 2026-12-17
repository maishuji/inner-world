use gtk::prelude::*;

struct Palette {
    class: &'static str,
    canvas: &'static str,
    surface: &'static str,
    hover: &'static str,
    text: &'static str,
    border: &'static str,
    accent: &'static str,
    on_accent: &'static str,
}

const DARK: Palette = Palette {
    class: "iw-dark",
    canvas: "#151922",
    surface: "#222936",
    hover: "#30394B",
    text: "#F3F6FE",
    border: "#8594AC",
    accent: "#BBD4FF",
    on_accent: "#112447",
};
const CHERRY: Palette = Palette {
    class: "iw-cherry",
    canvas: "#FFF1F4",
    surface: "#FFFAFB",
    hover: "#F7DCE4",
    text: "#301721",
    border: "#947080",
    accent: "#8E2048",
    on_accent: "#FFFFFF",
};

fn stylesheet(p: &Palette) -> String {
    let Palette {
        class: s,
        canvas,
        surface,
        hover,
        text,
        border,
        accent,
        on_accent,
    } = p;
    format!(
        r#"
.{s} {{ background-color: {canvas}; color: {text}; }}
.{s} popover contents, .{s} list, .{s} listview {{
    background: {surface}; color: {text};
}}

.{s} button, .{s} entry, .{s} textview, .{s} checkbutton check {{
    background: {surface}; color: {text}; border: 1px solid {border};
    border-radius: 9px; box-shadow: none; text-shadow: none;
}}
.{s} textview text {{ background: {surface}; color: {text}; caret-color: {text}; }}
.{s} button:hover, .{s} row:hover {{ background: {hover}; color: {text}; }}
.{s} button.suggested-action, .{s} button:active, .{s} checkbutton check:checked,
.{s} entry selection, .{s} textview text selection {{
    background: {accent}; color: {on_accent};
}}
.{s} button:disabled {{ opacity: 0.62; }}
.{s} row:selected {{ background: {hover}; color: {text}; box-shadow: inset 3px 0 {accent}; }}
.{s} .iw-model-panel {{ background: {surface}; border-color: {border}; }}
.{s} scrollbar slider {{ background: {border}; }}
.{s} button:focus-visible, .{s} entry:focus-visible, .{s} textview:focus-visible,
.{s} checkbutton:focus-visible, .{s} row:focus-visible {{
    outline: 2px solid {accent}; outline-offset: 2px;
}}
.{s} button.suggested-action:focus-visible, .{s} button:active:focus-visible {{
    outline-color: {on_accent}; outline-offset: -4px;
}}
.{s} textview {{ padding: 8px; }}
.{s} .iw-conversation, .{s} .iw-message {{ font-size: 1.08em; }}
.{s} .iw-message {{ background: {surface}; color: {text}; border-color: {border}; }}
.{s} .iw-outgoing {{ background: {hover}; border-color: {accent}; }}

"#
    )
}

const CHAT_CSS: &str = "
.iw-model-panel { padding: 10px 12px; border: 1px solid currentColor; border-radius: 9px; }
.iw-model-list { border: 1px solid alpha(currentColor, 0.4); border-radius: 6px; }
.iw-model-list row { min-height: 28px; padding: 6px 12px; }
.iw-model-list row:selected { font-weight: bold; box-shadow: inset 4px 0 currentColor; }
.iw-model-list row:focus-visible { outline-offset: -3px; }
.iw-model-list scrollbar.vertical trough { min-width: 16px; background: alpha(currentColor, 0.12); }
.iw-model-list scrollbar.vertical slider {
    min-width: 12px; min-height: 32px; margin: 2px;
    border-radius: 8px; background: alpha(currentColor, 0.72);
}
.iw-transcript { padding: 8px; }
.iw-message { padding: 10px 12px; border: 1px solid currentColor; border-radius: 12px; }
.iw-speaker { font-weight: bold; }

";

fn application_css() -> String {
    [
        CHAT_CSS.into(),
        crate::text_zoom::stylesheet(),
        stylesheet(&DARK),
        stylesheet(&CHERRY),
    ]
    .concat()
}

pub(crate) fn install(display: &gtk::gdk::Display) {
    let css = gtk::CssProvider::new();
    css.load_from_data(&application_css());
    gtk::style_context_add_provider_for_display(
        display,
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

pub(crate) fn add_selector(window: &gtk::ApplicationWindow) {
    if window.titlebar().is_some() {
        return;
    }
    let header = gtk::HeaderBar::new();
    let label = gtk::Label::new(Some("Thème"));
    let chooser = gtk::DropDown::from_strings(&["Système", "Sombre", "Cerise"]);
    chooser.update_property(&[gtk::accessible::Property::Label("Thème de l’application")]);
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    controls.append(&label);
    controls.append(&chooser);
    header.pack_end(&controls);
    let Some(content) = window.child() else {
        return;
    };
    // Include content margins in the palette, but keep GTK's window controls outside it.
    let surface = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.set_vexpand(true);
    window.set_child(None::<&gtk::Widget>);
    surface.append(&content);
    window.set_child(Some(&surface));
    let content_ref = surface.downgrade();
    chooser.connect_selected_notify(move |chooser| {
        if let Some(content) = content_ref.upgrade() {
            content.remove_css_class(DARK.class);
            content.remove_css_class(CHERRY.class);
            match chooser.selected() {
                1 => content.add_css_class(DARK.class),
                2 => content.add_css_class(CHERRY.class),
                _ => {}
            }
        }
    });
    window.set_titlebar(Some(&header));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(hex: &str) -> f64 {
        [0.2126, 0.7152, 0.0722]
            .into_iter()
            .enumerate()
            .map(|(i, weight)| {
                let start = 1 + i * 2;
                let s = f64::from(u8::from_str_radix(&hex[start..start + 2], 16).unwrap()) / 255.0;
                weight
                    * if s <= 0.04045 {
                        s / 12.92
                    } else {
                        ((s + 0.055) / 1.055).powf(2.4)
                    }
            })
            .sum()
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn palettes_meet_text_and_control_contrast_targets() {
        for p in [&DARK, &CHERRY] {
            for bg in [p.canvas, p.surface, p.hover] {
                assert!(contrast(p.text, bg) >= 7.0, "{} text on {bg}", p.class);
                assert!(contrast(p.accent, bg) >= 3.0, "{} focus on {bg}", p.class);
                assert!(contrast(p.border, bg) >= 3.0, "{} border on {bg}", p.class);
            }
            assert!(contrast(p.on_accent, p.accent) >= 7.0);
        }
    }

    #[test]
    #[ignore = "requires a GTK display; run individually"]
    fn gtk_parses_palettes_and_switches_back_to_system() {
        gtk::init().expect("GTK display available");
        let provider = gtk::CssProvider::new();
        let errors = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let captured = errors.clone();
        provider.connect_parsing_error(move |_, _, error| {
            captured.borrow_mut().push(error.to_string())
        });
        provider.load_from_data(&application_css());
        assert!(errors.borrow().is_empty(), "{:?}", errors.borrow());

        fn find_chooser(widget: &gtk::Widget) -> Option<gtk::DropDown> {
            if let Some(chooser) = widget.downcast_ref::<gtk::DropDown>() {
                return Some(chooser.clone());
            }
            let mut child = widget.first_child();
            while let Some(widget) = child {
                if let Some(chooser) = find_chooser(&widget) {
                    return Some(chooser);
                }
                child = widget.next_sibling();
            }
            None
        }
        let window = gtk::ApplicationWindow::builder().build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        window.set_child(Some(&content));
        add_selector(&window);
        let content = window.child().expect("themed content surface");
        let chooser = find_chooser(&window.titlebar().expect("theme header"))
            .expect("theme chooser in header");
        assert_eq!(chooser.selected(), 0);
        chooser.set_selected(1);
        assert!(content.has_css_class(DARK.class));
        assert!(!window.has_css_class(DARK.class));
        chooser.set_selected(2);
        assert!(content.has_css_class(CHERRY.class));
        assert!(!content.has_css_class(DARK.class));
        assert!(!window.has_css_class(CHERRY.class));
        chooser.set_selected(0);
        assert!(!content.has_css_class(DARK.class));
        assert!(!content.has_css_class(CHERRY.class));
    }
}
