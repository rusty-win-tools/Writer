use crate::library::Library;
use anyhow::Result;
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd, html};
use pulse_ui::{
    Palette, bold,
    egui::{FontId, Stroke, TextFormat, text::LayoutJob},
};
use std::fmt::{self, Write};

pub struct Proof {
    pub markdown: String,
    pub html: Result<String, String>,
    pub words: usize,
    pub reading: Vec<LayoutJob>,
    pub abbreviated: bool,
}

struct Page(String);

impl Write for Page {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.0.len() + s.len() > 16 * 1024 * 1024 {
            return Err(fmt::Error);
        }
        self.0.push_str(s);
        Ok(())
    }
}

fn inert(event: Event<'_>) -> Event<'_> {
    match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        Event::Start(Tag::Image { .. }) => Event::Text("[Image: ".into()),
        Event::End(TagEnd::Image) => Event::Text("]".into()),
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) => {
            let allowed = link_type == LinkType::Email
                || ["https://", "http://", "mailto:", "#"]
                    .iter()
                    .any(|prefix| {
                        dest_url
                            .get(..prefix.len())
                            .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
                    });
            Event::Start(Tag::Link {
                link_type,
                dest_url: if allowed { dest_url } else { "#".into() },
                title,
                id,
            })
        }
        other => other,
    }
}

pub fn build(library: &Library, doc: usize, edition: &str, t: Palette) -> Result<Proof> {
    let markdown = library.assemble(doc, edition)?;
    let title = library.documents[doc]
        .title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let mut page = Page(format!(
        r#"<!doctype html>
<html><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<meta name="viewport" content="width=device-width, initial-scale=1"><title>{title}</title>
<style>
body{{max-width:46rem;margin:3rem auto;padding:0 1.5rem;font:17px/1.65 'Segoe UI',sans-serif;color:#1d2939;overflow-wrap:anywhere}}
pre,blockquote{{padding:1rem;background:#f1f5f9;overflow:auto}}blockquote{{border-left:4px solid #087466}}
table{{border-collapse:collapse}}td,th{{padding:.4rem .8rem;border:1px solid #cad3df}}a{{color:#056b5d}}
</style></head><body>
"#
    ));
    let mut preview = Reading::default();
    let options =
        Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES;
    let events = Parser::new_ext(&markdown, options)
        .map(inert)
        .inspect(|e| preview.event(e, t));
    let html = match html::write_html_fmt(&mut page, events) {
        Ok(()) => {
            page.0.push_str("</body></html>\n");
            Ok(page.0)
        }
        Err(_) => {
            preview.abbreviated = true;
            Err("HTML exceeds 16 MiB. Split the document or export Markdown.".into())
        }
    };
    preview.flush();
    Ok(Proof {
        words: markdown.split_whitespace().count(),
        markdown,
        html,
        reading: preview.blocks,
        abbreviated: preview.abbreviated,
    })
}

#[derive(Default)]
struct Reading {
    blocks: Vec<LayoutJob>,
    line: LayoutJob,
    lists: Vec<Option<u64>>,
    heading: u8,
    bold: usize,
    italic: usize,
    strike: usize,
    quote: usize,
    link: bool,
    code: bool,
    bytes: usize,
    abbreviated: bool,
}

impl Reading {
    fn flush(&mut self) {
        if !self.line.text.is_empty() {
            self.blocks.push(std::mem::take(&mut self.line));
        }
    }

    fn event(&mut self, event: &Event<'_>, t: Palette) {
        if self.abbreviated || self.bytes >= 48_000 || self.blocks.len() >= 400 {
            self.abbreviated = true;
            return;
        }
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => self.heading = *level as u8,
                Tag::Emphasis => self.italic += 1,
                Tag::Strong => self.bold += 1,
                Tag::Strikethrough => self.strike += 1,
                Tag::Link { .. } => self.link = true,
                Tag::CodeBlock(_) => self.code = true,
                Tag::BlockQuote(_) => self.quote += 1,
                Tag::List(start) => {
                    self.flush();
                    self.lists.push(*start);
                }
                Tag::Item => {
                    let marker = match self.lists.last_mut() {
                        Some(Some(number)) => {
                            let marker = format!("{number}. ");
                            *number = number.saturating_add(1);
                            marker
                        }
                        _ => "•  ".into(),
                    };
                    self.append(&marker, false, t);
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(_) => {
                    self.heading = 0;
                    self.flush();
                }
                TagEnd::Emphasis => self.italic -= 1,
                TagEnd::Strong => self.bold -= 1,
                TagEnd::Strikethrough => self.strike -= 1,
                TagEnd::Link => self.link = false,
                TagEnd::CodeBlock => {
                    self.code = false;
                    self.flush();
                }
                TagEnd::BlockQuote(_) => self.quote -= 1,
                TagEnd::List(_) => {
                    self.lists.pop();
                }
                TagEnd::TableCell => self.append("   |   ", false, t),
                TagEnd::Paragraph
                | TagEnd::HtmlBlock
                | TagEnd::Item
                | TagEnd::TableRow
                | TagEnd::TableHead => self.flush(),
                _ => {}
            },
            Event::Text(s) => self.append(s, false, t),
            Event::Code(s) => self.append(s, true, t),
            Event::SoftBreak => self.append(" ", false, t),
            Event::HardBreak => self.append("\n", false, t),
            Event::Rule => {
                self.append("──────────────", false, t);
                self.flush();
            }
            Event::TaskListMarker(done) => {
                self.append(if *done { "[x] " } else { "[ ] " }, true, t)
            }
            _ => {}
        }
    }

    fn append(&mut self, text: &str, inline_code: bool, t: Palette) {
        let size = match self.heading {
            1 => 28.,
            2 => 23.,
            3 => 20.,
            _ => 16.,
        };
        let font_id = if self.code || inline_code {
            FontId::monospace(14.)
        } else if self.heading != 0 || self.bold != 0 {
            bold(size)
        } else {
            FontId::proportional(size)
        };
        let color = if self.link {
            t.accent
        } else if self.quote != 0 {
            t.sub
        } else {
            t.ink
        };
        let format = TextFormat {
            font_id,
            color,
            italics: self.italic != 0 || self.quote != 0,
            underline: if self.link {
                Stroke::new(1_f32, color)
            } else {
                Stroke::NONE
            },
            strikethrough: if self.strike != 0 {
                Stroke::new(1_f32, color)
            } else {
                Stroke::NONE
            },
            background: if self.code || inline_code {
                t.surface
            } else {
                Default::default()
            },
            ..Default::default()
        };
        let indent = if self.line.text.is_empty() {
            (self.lists.len() + self.quote).min(8) as f32 * 12.
        } else {
            0.
        };
        let end = text.floor_char_boundary((48_000 - self.bytes).min(text.len()));
        self.abbreviated = end < text.len();
        self.bytes += end;
        self.line.append(&text[..end], indent, format);
    }
}
