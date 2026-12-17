use gtk::prelude::*;
use pulldown_cmark::{Alignment, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use unicode_width::UnicodeWidthStr;

/// Extract a short, inert plain-text preview, skipping metadata and the repeated title.
pub fn preview(markdown: &str, title: &str) -> String {
    const LIMIT: usize = 180;
    let mut output = String::new();
    let mut heading = None;
    let mut metadata = false;
    for event in Parser::new_ext(
        markdown.trim_start_matches('\u{feff}'),
        Options::ENABLE_YAML_STYLE_METADATA_BLOCKS | Options::ENABLE_TABLES,
    ) {
        match event {
            Event::Start(Tag::MetadataBlock(_)) => metadata = true,
            Event::End(TagEnd::MetadataBlock(_)) => metadata = false,
            Event::Start(Tag::Heading { .. }) => heading = Some(String::new()),
            Event::End(TagEnd::Heading(_)) => {
                if let Some(label) = heading.take().filter(|label| label.trim() != title) {
                    output.push_str(&label);
                    output.push(' ');
                }
            }
            Event::Text(text) | Event::Code(text) if !metadata => {
                heading.as_mut().unwrap_or(&mut output).push_str(&text);
            }
            Event::SoftBreak
            | Event::HardBreak
            | Event::End(
                TagEnd::Item
                | TagEnd::Paragraph
                | TagEnd::CodeBlock
                | TagEnd::TableCell
                | TagEnd::TableRow,
            ) => output.push(' '),
            _ => {}
        }
        if output
            .chars()
            .filter(|c| !c.is_whitespace())
            .take(LIMIT + 1)
            .count()
            > LIMIT
        {
            break;
        }
    }
    let normalized = output.split_whitespace().collect::<Vec<_>>().join(" ");
    match normalized.char_indices().nth(LIMIT) {
        Some((end, _)) => format!("{}…", normalized[..end].trim_end()),
        None => normalized,
    }
}

const HEADINGS: [(&str, f64); 6] = [
    ("md-h1", 1.65),
    ("md-h2", 1.4),
    ("md-h3", 1.25),
    ("md-h4", 1.15),
    ("md-h5", 1.08),
    ("md-h6", 1.0),
];

/// Renders Markdown into a GTK text buffer without loading linked resources.
pub fn render(buffer: &gtk::TextBuffer, markdown: &str) {
    let table = buffer.tag_table();
    let style = |name| table.lookup(name);
    if style("md-h1").is_none() {
        for (name, scale) in HEADINGS {
            table.add(&make_tag(name, |tag| {
                tag.set_weight(700);
                tag.set_scale(scale);
            }));
        }
        for tag in [
            make_tag("md-strong", |tag| tag.set_weight(700)),
            make_tag("md-table", |tag| {
                tag.set_family(Some("monospace"));
                tag.set_wrap_mode(gtk::WrapMode::None);
            }),
            make_tag("md-emphasis", |tag| {
                tag.set_style(gtk::pango::Style::Italic)
            }),
            make_tag("md-strike", |tag| tag.set_strikethrough(true)),
            make_tag("md-link", |tag| {
                tag.set_underline(gtk::pango::Underline::Single)
            }),
            make_tag("md-quote", |tag| {
                tag.set_style(gtk::pango::Style::Italic);
                tag.set_left_margin(18);
            }),
            make_tag("md-code", |tag| tag.set_family(Some("monospace"))),
            make_tag("md-code-block", |tag| {
                tag.set_family(Some("monospace"));
                tag.set_left_margin(12);
            }),
        ] {
            table.add(&tag);
        }
    }

    let (output, spans) = parse(markdown);
    buffer.set_text(&output);
    for (start, end, name) in spans {
        if let Some(tag) = style(name) {
            apply_tag(buffer, &output, start, end, &tag);
        }
    }
}

/// Use a height-for-width label for chat so shrinking the text or widening the
/// window also shrinks the bubble. Pango indexes the same UTF-8 bytes as parse.
pub(crate) fn render_chat(label: &gtk::Label, markdown: &str) {
    use gtk::pango::{
        AttrFloat, AttrInt, AttrList, AttrString, Attribute, Style, Underline, Weight,
    };
    let (output, spans) = parse(markdown);
    let text = output.trim_end_matches('\n');
    let attributes = AttrList::new();
    for (start, end, name) in spans {
        let end = end.min(text.len());
        if start >= end {
            continue;
        }
        let add = |mut attr: Attribute| {
            attr.set_start_index(start as u32);
            attr.set_end_index(end as u32);
            attributes.insert(attr);
        };
        match name {
            "md-strong" => add(AttrInt::new_weight(Weight::Bold).into()),
            "md-quote" | "md-emphasis" => add(AttrInt::new_style(Style::Italic).into()),
            "md-code" | "md-code-block" | "md-table" => {
                add(AttrString::new_family("monospace").into())
            }
            "md-strike" => add(AttrInt::new_strikethrough(true).into()),
            "md-link" => add(AttrInt::new_underline(Underline::Single).into()),
            _ => {
                if let Some((_, scale)) = HEADINGS.iter().find(|(heading, _)| *heading == name) {
                    add(AttrInt::new_weight(Weight::Bold).into());
                    add(AttrFloat::new_scale(*scale).into());
                }
            }
        }
    }
    label.set_text(text);
    label.set_attributes(Some(&attributes));
}

type Span = (usize, usize, &'static str);

fn parse(markdown: &str) -> (String, Vec<Span>) {
    let mut output = String::new();
    let mut active: Vec<(TagEnd, usize, &'static str)> = Vec::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut lists: Vec<Option<u64>> = Vec::new();

    let mut events = Parser::new_ext(
        markdown,
        Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES,
    );
    while let Some(event) = events.next() {
        match event {
            Event::Start(Tag::Table(alignments)) => {
                ensure_block_gap(&mut output);
                let start = output.len();
                let header_end = append_table(&mut output, &alignments, &mut events);
                spans.push((start, output.len(), "md-table"));
                spans.push((start, header_end, "md-strong"));
                ensure_block_gap(&mut output);
            }
            Event::Start(tag) => {
                let formatting = match &tag {
                    Tag::Heading { level, .. } => {
                        ensure_block_gap(&mut output);
                        Some(match level {
                            HeadingLevel::H1 => "md-h1",
                            HeadingLevel::H2 => "md-h2",
                            HeadingLevel::H3 => "md-h3",
                            HeadingLevel::H4 => "md-h4",
                            HeadingLevel::H5 => "md-h5",
                            HeadingLevel::H6 => "md-h6",
                        })
                    }
                    Tag::Strong => Some("md-strong"),
                    Tag::Emphasis => Some("md-emphasis"),
                    Tag::Strikethrough => Some("md-strike"),
                    Tag::Link { .. } | Tag::Image { .. } => Some("md-link"),
                    Tag::BlockQuote(_) => {
                        ensure_block_gap(&mut output);
                        Some("md-quote")
                    }
                    Tag::CodeBlock(_) => {
                        ensure_block_gap(&mut output);
                        Some("md-code-block")
                    }
                    Tag::List(start) => {
                        lists.push(*start);
                        None
                    }
                    Tag::Item => {
                        ensure_newline(&mut output);
                        output.push_str(&"  ".repeat(lists.len().saturating_sub(1)));
                        if let Some(Some(number)) = lists.last_mut() {
                            output.push_str(&format!("{number}. "));
                            *number = number.saturating_add(1);
                        } else {
                            output.push_str("• ");
                        }
                        None
                    }
                    Tag::Paragraph => {
                        if lists.is_empty() {
                            ensure_block_gap(&mut output);
                        }
                        None
                    }
                    _ => None,
                };
                if let Some(style) = formatting {
                    active.push((tag.to_end(), output.len(), style));
                }
            }
            Event::End(end) => {
                if end == TagEnd::List(false) || end == TagEnd::List(true) {
                    lists.pop();
                    ensure_newline(&mut output);
                } else if end == TagEnd::Item || end == TagEnd::Paragraph {
                    ensure_newline(&mut output);
                }
                if let Some(index) = active
                    .iter()
                    .rposition(|(active_end, _, _)| *active_end == end)
                {
                    let (_, start, style) = active.remove(index);
                    if start < output.len() {
                        spans.push((start, output.len(), style));
                    }
                }
            }
            Event::Text(text)
            | Event::Html(text)
            | Event::InlineHtml(text)
            | Event::InlineMath(text)
            | Event::DisplayMath(text) => output.push_str(&text),
            Event::Code(text) => {
                let start = output.len();
                output.push_str(&text);
                if start < output.len() {
                    spans.push((start, output.len(), "md-code"));
                }
            }
            Event::SoftBreak => output.push('\n'),
            Event::HardBreak => ensure_newline(&mut output),
            Event::Rule => output.push_str("\n────────\n"),
            Event::TaskListMarker(checked) => {
                output.push_str(if checked { "☑ " } else { "☐ " })
            }
            Event::FootnoteReference(label) => output.push_str(&format!("[{}]", label)),
        }
    }
    for (_, start, style) in active {
        if start < output.len() {
            spans.push((start, output.len(), style));
        }
    }
    (output, spans)
}

// Keep cells in the text buffer so search, selection, and copying still work.
fn append_table<'a>(
    output: &mut String,
    alignments: &[Alignment],
    events: &mut impl Iterator<Item = Event<'a>>,
) -> usize {
    let mut rows = Vec::new();
    let mut cells = Vec::new();
    let mut cell = String::new();
    for event in events {
        match event {
            Event::End(TagEnd::Table) => break,
            Event::End(TagEnd::TableCell) => cells.push(std::mem::take(&mut cell)),
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                rows.push(std::mem::take(&mut cells))
            }
            Event::Text(text) | Event::Code(text) | Event::InlineHtml(text) => cell.push_str(&text),
            Event::SoftBreak | Event::HardBreak => cell.push(' '),
            _ => {}
        }
    }
    let mut widths = vec![1; alignments.len()];
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.as_str().width());
        }
    }
    let mut header_end = output.len();
    for (index, row) in rows.iter().enumerate() {
        for (column, (width, alignment)) in widths.iter().zip(alignments).enumerate() {
            if column != 0 {
                output.push_str(" │ ");
            }
            let cell = row.get(column).map(String::as_str).unwrap_or_default();
            let padding = width.saturating_sub(cell.width());
            let left = match alignment {
                Alignment::Right => padding,
                Alignment::Center => padding / 2,
                _ => 0,
            };
            output.extend(std::iter::repeat_n(' ', left));
            output.push_str(cell);
            if column + 1 != widths.len() {
                output.extend(std::iter::repeat_n(' ', padding - left));
            }
        }
        output.push('\n');
        if index == 0 {
            header_end = output.len() - 1;
            for (column, width) in widths.iter().enumerate() {
                if column != 0 {
                    output.push_str("─┼─");
                }
                output.extend(std::iter::repeat_n('─', *width));
            }
            output.push('\n');
        }
    }
    header_end
}

fn make_tag(name: &str, configure: impl FnOnce(&gtk::TextTag)) -> gtk::TextTag {
    let tag = gtk::TextTag::builder().name(name).build();
    configure(&tag);
    tag
}

fn ensure_newline(text: &mut String) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
}

fn ensure_block_gap(text: &mut String) {
    ensure_newline(text);
    if !text.is_empty() && !text.ends_with("\n\n") {
        text.push('\n');
    }
}

fn apply_tag(buffer: &gtk::TextBuffer, text: &str, start: usize, end: usize, tag: &gtk::TextTag) {
    let start = text[..start].chars().count() as i32;
    let end = text[..end].chars().count() as i32;
    let start_iter = buffer.iter_at_offset(start);
    let end_iter = buffer.iter_at_offset(end);
    buffer.apply_tag(tag, &start_iter, &end_iter);
}

#[cfg(test)]
mod tests {
    use super::preview;

    #[test]
    fn strips_front_matter_markup_and_repeated_title() {
        let note = "---\ndate: 2024-01-02\n---\n# Jardin\n\nUne **idée** avec [un lien](https://example.test).\n\n- Suite";
        assert_eq!(preview(note, "Jardin"), "Une idée avec un lien. Suite");
    }

    #[test]
    fn table_preview_separates_cells_without_markdown_delimiters() {
        let note = "| Question | Réponse |\n|---|---|\n| Qui ? | **Moi** |";
        assert_eq!(preview(note, "Autre"), "Question Réponse Qui ? Moi");
    }

    #[test]
    fn truncates_on_a_character_boundary() {
        let input = "é".repeat(200);
        assert_eq!(preview(&input, "Autre"), format!("{}…", "é".repeat(180)));
    }
}
