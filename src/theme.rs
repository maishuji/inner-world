use gtk::{gdk::RGBA, gio, glib, prelude::*};
use std::fmt::Write;

struct Accent {
    label: &'static str,
    class: &'static str,
    dark: &'static str,
    light: &'static str,
    tint: &'static str,
}

const ACCENTS: [Accent; 5] = [
    Accent {
        label: "Bleu",
        class: "iw-bleu",
        dark: "#25436B",
        light: "#DAEAFE",
        tint: "#3584E4",
    },
    Accent {
        label: "Vert",
        class: "iw-vert",
        dark: "#17473D",
        light: "#C6EFDA",
        tint: "#21966A",
    },
    Accent {
        label: "Violet",
        class: "iw-violet",
        dark: "#403764",
        light: "#E6DCFF",
        tint: "#8958D4",
    },
    Accent {
        label: "Ambre",
        class: "iw-ambre",
        dark: "#503D20",
        light: "#FFE5B5",
        tint: "#E79B22",
    },
    Accent {
        label: "Rose",
        class: "iw-rose",
        dark: "#5A3246",
        light: "#FFD4E1",
        tint: "#E34C88",
    },
];

struct Palette {
    class: &'static str,
    canvas: &'static str,
    surface: &'static str,
    hover: &'static str,
    text: &'static str,
    border: &'static str,
    accent: &'static str,
    on_accent: &'static str,
    incoming_name: &'static str,
    outgoing: &'static str,
    outgoing_name: &'static str,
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
    incoming_name: "#B9C9E1",
    outgoing: "#25436B",
    outgoing_name: "#C5E1FF",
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
    incoming_name: "#794354",
    outgoing: "#FFD4E1",
    outgoing_name: "#83173D",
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
        incoming_name,
        outgoing,
        outgoing_name,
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
.{s} entry selection, .{s} textview text selection, .{s} .iw-transcript label selection {{
    background: {accent}; color: {on_accent};
}}
.{s} button:disabled {{ opacity: 0.62; }}
.{s} row:selected {{ background: {hover}; color: {text}; box-shadow: inset 3px 0 {accent}; }}
.{s} .iw-model-panel {{ background: {surface}; border-color: {border}; }}
.{s} .iw-model-list row {{ background: {surface}; color: {text}; }}
.{s} .iw-model-list row:hover {{ background: {hover}; color: {text}; }}
.{s} .iw-model-list row:selected {{ background: {hover}; color: {text}; box-shadow: inset 4px 0 {accent}; }}
.{s} .iw-model-list row label {{ background: transparent; color: {text}; }}
.{s} .iw-settings spinbutton, .{s} .iw-settings spinbutton text {{ background: {surface}; color: {text}; caret-color: {text}; }}
.{s} .iw-settings dropdown > button {{ background: {canvas}; color: {text}; border-color: {border}; }}
.{s} .iw-settings dropdown > button:hover {{ background: {hover}; }}
.{s} .iw-settings dropdown arrow {{ color: {text}; }}
.{s} .iw-settings scrollbar.vertical, .{s} .iw-settings scrollbar.vertical trough {{ background: {surface}; }}
.{s} .iw-settings scrollbar.vertical slider {{ margin: 3px; min-width: 8px; border-radius: 6px; }}
.{s} scrollbar slider {{ background: {border}; }}
.{s} button:focus-visible, .{s} entry:focus-visible, .{s} textview:focus-visible,
.{s} checkbutton:focus-visible, .{s} row:focus-visible {{
    outline: 2px solid {accent}; outline-offset: 2px;
}}
.{s} button.suggested-action:focus-visible, .{s} button:active:focus-visible {{
    outline-color: {on_accent}; outline-offset: -4px;
}}
.{s} textview {{ padding: 8px; }}
.{s} .iw-conversation, .{s} .iw-transcript .iw-message {{ font-size: 1.08em; }}
.{s} .iw-transcript .iw-message.iw-incoming {{ background: {surface}; color: {text}; border-color: alpha({border}, 0.32); }}
.{s} .iw-transcript .iw-message.iw-incoming .iw-speaker {{ color: {incoming_name}; }}
.{s} .iw-transcript .iw-message.iw-outgoing {{ background: {outgoing}; color: {text}; border-color: alpha({accent}, 0.18); }}
.{s} .iw-transcript .iw-message.iw-outgoing .iw-speaker {{ color: {outgoing_name}; }}
.{s} .iw-transcript .iw-message.iw-outgoing button {{ border-color: {accent}; }}

"#
    )
}

const CHAT_CSS: &str = "
.iw-settings scrollbar.vertical { margin-left: 10px; }
.iw-settings .iw-caption { font-weight: bold; margin-top: 5px; }
.iw-settings .iw-navigation { font-weight: bold; padding: 8px 12px; }
.iw-settings dropdown > button { padding: 6px 10px; }
.iw-settings dropdown arrow { min-width: 16px; min-height: 16px; -gtk-icon-source: -gtk-icontheme('pan-down-symbolic'); }
.iw-settings spinbutton text { padding: 4px 8px; }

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
.iw-transcript .iw-message { padding-top: 10px; padding-bottom: 10px; border: 1px solid currentColor; border-radius: 15px; }
.iw-transcript .iw-speaker { font-weight: 600; }
.iw-native .iw-transcript .iw-message { border-color: alpha(currentColor, 0.14); }
.iw-native .iw-transcript .iw-message.iw-incoming { background: @theme_base_color; color: @theme_text_color; }
.iw-native .iw-transcript .iw-message.iw-incoming .iw-speaker { color: mix(@theme_text_color, @theme_base_color, 0.1); }

";

fn application_css() -> String {
    let mut css = [
        CHAT_CSS.into(),
        crate::text_zoom::stylesheet(),
        stylesheet(&DARK),
        stylesheet(&CHERRY),
    ]
    .concat();
    let mut native = |target: &str, tint: &str| {
        let selector = format!(".iw-native .iw-transcript{target}");
        writeln!(css, "{selector} {{ background: mix(@theme_base_color, {tint}, 0.2); color: @theme_text_color; }}").unwrap();
        writeln!(
            css,
            "{selector} .iw-speaker {{ color: mix(@theme_text_color, {tint}, 0.1); }}"
        )
        .unwrap();
    };
    native(" .iw-message.iw-outgoing", "@theme_selected_bg_color");
    for a in &ACCENTS {
        native(&format!(".{} .iw-message.iw-outgoing", a.class), a.tint);
        native(&format!(" .iw-message.iw-incoming.{}", a.class), a.tint);
    }
    for a in &ACCENTS {
        for (p, fill) in [(&DARK, a.dark), (&CHERRY, a.light)] {
            writeln!(
                css,
                ".{scope} .iw-transcript.{color} .iw-message.iw-outgoing, .{scope} .iw-transcript .iw-message.iw-incoming.{color} {{ background: {fill}; }}\n.{scope} .iw-transcript .iw-message.iw-incoming.{color} .iw-speaker {{ color: {name}; }}",
                scope = p.class, color = a.class, name = p.outgoing_name
            )
            .unwrap();
        }
    }
    css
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
    if window.titlebar().is_some() || window.child().is_none() {
        return;
    }
    let header = gtk::HeaderBar::new();
    let label = gtk::Label::new(Some("Thème"));
    let chooser = theme_selector(window, false);
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    controls.append(&label);
    controls.append(&chooser);
    header.pack_end(&controls);
    window.set_titlebar(Some(&header));
}

/// Returns the Settings control; the caller owns its placement, not the titlebar.
pub(crate) fn community_selector(window: &gtk::ApplicationWindow) -> gtk::DropDown {
    theme_selector(window, true)
}

fn theme_selector(window: &gtk::ApplicationWindow, community: bool) -> gtk::DropDown {
    let chooser = gtk::DropDown::from_strings(&["Système", "Sombre", "Cerise"]);
    chooser.update_property(&[gtk::accessible::Property::Label("Thème de l’application")]);
    let Some(content) = window.child() else {
        return chooser;
    };
    // Include content margins in the palette, but keep GTK's window controls outside it.
    let surface = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.set_vexpand(true);
    window.set_child(None::<&gtk::Widget>);
    surface.append(&content);
    window.set_child(Some(&surface));
    let accessibility = community.then(contrast_settings).flatten();
    let content_ref = surface.downgrade();
    let refresh = move |chooser: &gtk::DropDown, accessibility: Option<&gio::Settings>| {
        let Some(surface) = content_ref.upgrade() else {
            return;
        };
        let class = if community && high_contrast(&surface, accessibility) {
            None
        } else {
            match chooser.selected() {
                1 => Some(DARK.class),
                2 => Some(CHERRY.class),
                _ if community && native_palette_safe(&surface) => Some("iw-native"),
                _ => None,
            }
        };
        for candidate in [DARK.class, CHERRY.class, "iw-native"] {
            if class == Some(candidate) {
                surface.add_css_class(candidate);
            } else {
                surface.remove_css_class(candidate);
            }
        }
    };
    if let Some(settings) = &accessibility {
        let update = refresh.clone();
        let chooser = chooser.downgrade();
        settings.connect_changed(Some("high-contrast"), move |settings, _| {
            if let Some(chooser) = chooser.upgrade() {
                update(&chooser, Some(settings));
            }
        });
    }
    let refresh = move |chooser: &gtk::DropDown| refresh(chooser, accessibility.as_ref());
    refresh(&chooser);
    if community {
        for signal in [
            "notify::gtk-theme-name",
            "notify::gtk-application-prefer-dark-theme",
        ] {
            let update = refresh.clone();
            surface.settings().connect_closure(
                signal,
                false,
                glib::closure_local!(@watch chooser => move |_: gtk::Settings, _: glib::ParamSpec| {
                    update(chooser);
                }),
            );
        }
    }
    chooser.connect_selected_notify(refresh);
    chooser
}

pub(crate) fn color_id(index: u32) -> &'static str {
    index
        .checked_sub(1)
        .and_then(|i| ACCENTS.get(i as usize))
        .map_or("default", |a| a.class)
}

pub(crate) fn color_index(id: &str) -> u32 {
    ACCENTS
        .iter()
        .position(|a| a.class == id)
        .map_or(0, |i| i as u32 + 1)
}

pub(crate) fn color_choice(label: &str) -> gtk::DropDown {
    let mut labels = vec!["Selon le thème"];
    labels.extend(ACCENTS.iter().map(|a| a.label));
    let chooser = gtk::DropDown::from_strings(&labels);
    chooser.update_property(&[gtk::accessible::Property::Label(label)]);
    chooser
}

pub(crate) fn apply_color(target: &gtk::Widget, selected: u32) {
    for (index, accent) in ACCENTS.iter().enumerate() {
        if selected == index as u32 + 1 {
            target.add_css_class(accent.class);
        } else {
            target.remove_css_class(accent.class);
        }
    }
}

/// Apply the outgoing accent only to this transcript, including future turns.
pub(crate) fn accent_selector(transcript: &gtk::Box) -> gtk::DropDown {
    let chooser = color_choice("Couleur de vos bulles");
    let transcript = transcript.downgrade();
    chooser.connect_selected_notify(move |chooser| {
        let Some(transcript) = transcript.upgrade() else {
            return;
        };
        apply_color(transcript.upcast_ref(), chooser.selected());
    });
    chooser
}

/// Read after attaching the transcript and whenever the surface palette changes.
pub(crate) fn needs_visible_names(transcript: &gtk::Box) -> bool {
    let Some(window) = transcript.root().and_downcast::<gtk::ApplicationWindow>() else {
        return true;
    };
    !window.child().is_some_and(|surface| {
        [DARK.class, CHERRY.class, "iw-native"]
            .iter()
            .any(|class| surface.has_css_class(class))
    })
}

fn contrast_settings() -> Option<gio::Settings> {
    let schema =
        gio::SettingsSchemaSource::default()?.lookup("org.gnome.desktop.a11y.interface", true)?;
    schema
        .has_key("high-contrast")
        .then(|| gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None))
}

fn theme_name(surface: &gtk::Box) -> String {
    std::env::var("GTK_THEME")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| surface.settings().gtk_theme_name().map(|s| s.to_string()))
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn high_contrast(surface: &gtk::Box, accessibility: Option<&gio::Settings>) -> bool {
    accessibility.is_some_and(|s| s.boolean("high-contrast"))
        || theme_name(surface)
            .replace(['-', '_', ' '], "")
            .contains("highcontrast")
}

fn native_palette_safe(surface: &gtk::Box) -> bool {
    // GTK 4.6 has no universal contrast preference. Don't tint unfamiliar themes.
    let name = theme_name(surface);
    if !matches!(
        name.split(':').next(),
        Some("adwaita" | "adwaita-dark" | "default" | "breeze" | "breeze-dark")
    ) {
        return false;
    }
    let context = surface.style_context();
    let (Some(base), Some(text), Some(tint)) = (
        context.lookup_color("theme_base_color"),
        context.lookup_color("theme_text_color"),
        context.lookup_color("theme_selected_bg_color"),
    ) else {
        return false;
    };
    // Validate every choice so accent changes need only a transcript class.
    safe_native(base, text, tint)
        && ACCENTS
            .iter()
            .all(|a| RGBA::parse(a.tint).is_ok_and(|tint| safe_native(base, text, tint)))
}

fn safe_native(base: RGBA, text: RGBA, tint: RGBA) -> bool {
    if [base, text, tint].iter().any(|c| c.alpha() != 1.0) {
        return false;
    }
    let rgb = |c: RGBA| [c.red(), c.green(), c.blue()].map(f64::from);
    let (base, text, tint) = (rgb(base), rgb(text), rgb(tint));
    // Mirror GTK's opaque sRGB mix() in application_css, including the names.
    let mix = |a: [f64; 3], b: [f64; 3], ratio: f64| {
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * ratio)
    };
    let outgoing = mix(base, tint, 0.2);
    contrast_ratio(base, text) >= 4.5
        && contrast_ratio(base, mix(text, base, 0.1)) >= 4.5
        && contrast_ratio(outgoing, text) >= 4.5
        && contrast_ratio(outgoing, mix(text, tint, 0.1)) >= 4.5
}

fn contrast_ratio(a: [f64; 3], b: [f64; 3]) -> f64 {
    let luminance = |rgb: [f64; 3]| -> f64 {
        rgb.into_iter()
            .zip([0.2126, 0.7152, 0.0722])
            .map(|(s, weight)| {
                weight
                    * if s <= 0.04045 {
                        s / 12.92
                    } else {
                        ((s + 0.055) / 1.055).powf(2.4)
                    }
            })
            .sum()
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: &str, b: &str) -> f64 {
        let rgb = |hex: &str| {
            std::array::from_fn(|i| {
                let start = 1 + i * 2;
                f64::from(u8::from_str_radix(&hex[start..start + 2], 16).unwrap()) / 255.0
            })
        };
        contrast_ratio(rgb(a), rgb(b))
    }

    #[test]
    fn role_colors_are_independent_of_control_hover() {
        for (palette, incoming, outgoing, names) in [
            (&DARK, "#222936", "#25436B", ["#B9C9E1", "#C5E1FF"]),
            (&CHERRY, "#FFFAFB", "#FFD4E1", ["#794354", "#83173D"]),
        ] {
            let css = stylesheet(palette);
            for (role, fill, name) in [
                ("incoming", incoming, names[0]),
                ("outgoing", outgoing, names[1]),
            ] {
                let selector = format!(".{} .iw-transcript .iw-message.iw-{role}", palette.class);
                assert!(
                    css.contains(&format!("{selector} {{ background: {fill};")),
                    "{selector}"
                );
                assert!(css.contains(&format!("{selector} .iw-speaker {{ color: {name};")));
                assert!(contrast(name, fill) >= 7.0);
                assert!(contrast(palette.text, fill) >= 7.0);
            }
        }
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
    fn model_rows_have_explicit_readable_colors_in_both_states() {
        for p in [&DARK, &CHERRY] {
            let css = stylesheet(p);
            for (state, background) in
                [("", p.surface), (":hover", p.hover), (":selected", p.hover)]
            {
                assert!(css.contains(&format!(
                    ".{} .iw-model-list row{state} {{ background: {background}; color: {};",
                    p.class, p.text
                )));
                assert!(contrast(p.text, background) >= 7.0);
            }
        }
    }

    #[test]
    fn curated_fills_preserve_contrast() {
        for accent in ACCENTS {
            for (p, fill) in [(&DARK, accent.dark), (&CHERRY, accent.light)] {
                assert!(contrast(p.text, fill) >= 7.0);
                assert!(contrast(p.outgoing_name, fill) >= 7.0, "{fill}");
                assert!(contrast(p.accent, fill) >= 3.0);
            }
        }
    }

    #[test]
    fn native_colors_require_opaque_readable_pairs() {
        let black = RGBA::BLACK;
        let white = RGBA::WHITE;
        assert!(safe_native(white, black, black));
        assert!(safe_native(black, white, white));
        assert!(!safe_native(black, black, white));
        assert!(!safe_native(RGBA::TRANSPARENT, white, white));
        assert!(!safe_native(white, RGBA::new(0.45, 0.45, 0.45, 1.0), black));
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

        let community = gtk::ApplicationWindow::builder().build();
        let transcript = gtk::Box::new(gtk::Orientation::Vertical, 0);
        transcript.add_css_class("iw-transcript");
        community.set_child(Some(&transcript));
        let theme = community_selector(&community);
        assert!(community.titlebar().is_none());
        let surface = community.child().unwrap();
        assert_eq!(transcript.parent().unwrap(), surface);
        let accent = accent_selector(&transcript);
        for (index, label) in ["Selon le thème", "Bleu", "Vert", "Violet", "Ambre", "Rose"]
            .iter()
            .enumerate()
        {
            accent.set_selected(index as u32);
            let item = accent
                .selected_item()
                .and_downcast::<gtk::StringObject>()
                .unwrap();
            assert_eq!(item.string().as_str(), *label);
            for (i, a) in ACCENTS.iter().enumerate() {
                assert_eq!(transcript.has_css_class(a.class), index == i + 1);
                assert!(!surface.has_css_class(a.class));
            }
        }
        theme.set_selected(1);
        assert_eq!(
            surface.has_css_class(DARK.class),
            !needs_visible_names(&transcript)
        );
        assert!(!content.has_css_class(DARK.class));
        assert!(transcript.has_css_class("iw-rose"));
        accent.set_selected(0);
        assert!(!transcript.has_css_class("iw-rose"));
        theme.set_selected(0);
        if std::env::var_os("GTK_THEME").is_none() {
            let settings = surface.settings();
            let original = settings.gtk_theme_name();
            settings.set_gtk_theme_name(Some("HighContrast"));
            assert!(needs_visible_names(&transcript));
            theme.set_selected(2);
            assert!(!surface.has_css_class(CHERRY.class));
            settings.set_gtk_theme_name(Some("Adwaita"));
            if !contrast_settings().is_some_and(|s| s.boolean("high-contrast")) {
                assert!(surface.has_css_class(CHERRY.class));
                theme.set_selected(0);
                let dark = settings.is_gtk_application_prefer_dark_theme();
                for prefer_dark in [true, false, dark] {
                    settings.set_gtk_application_prefer_dark_theme(prefer_dark);
                    assert!(surface.has_css_class("iw-native"));
                    assert!(!needs_visible_names(&transcript));
                }
                settings.set_gtk_theme_name(Some("UnknownTheme"));
                assert!(needs_visible_names(&transcript));
            }
            settings.set_gtk_theme_name(original.as_deref());
        }
    }
}
