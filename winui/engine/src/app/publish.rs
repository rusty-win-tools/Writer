use anyhow::Result;
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd, html};
use serde_json::{Value, json};
use std::fmt::{self, Write};

struct Output(String);

impl Write for Output {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if self.0.len() + text.len() > 16 * 1024 * 1024 {
            return Err(fmt::Error);
        }
        self.0.push_str(text);
        Ok(())
    }
}

fn events(source: &str) -> impl Iterator<Item = Event<'_>> {
    let options =
        Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES;
    Parser::new_ext(source, options).map(|event| match event {
        Event::Html(s) | Event::InlineHtml(s) => Event::Text(s),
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
    })
}

pub fn reading(source: &str) -> Value {
    let mut blocks = Vec::new();
    let mut line = Vec::new();
    let mut lists: Vec<Option<u64>> = Vec::new();
    let (mut heading, mut bold, mut italic, mut strike, mut quote) = (0_u8, 0, 0, 0, 0_usize);
    let (mut link, mut code, mut abbreviated) = (false, false, false);
    let (mut remaining, mut spans) = (48_000_usize, 0);
    for event in events(source) {
        if remaining == 0 || blocks.len() == 400 || spans == 4_000 {
            abbreviated = true;
            break;
        }
        let (text, inline_code) = match event {
            Event::Start(Tag::Item) => {
                let marker = match lists.last_mut() {
                    Some(Some(n)) => {
                        let marker = format!("{n}. ");
                        *n = n.saturating_add(1);
                        marker
                    }
                    _ => "•  ".into(),
                };
                (marker.into(), false)
            }
            Event::Start(tag) => {
                match tag {
                    Tag::Heading { level, .. } => heading = level as u8,
                    Tag::Strong => bold += 1,
                    Tag::Emphasis => italic += 1,
                    Tag::Strikethrough => strike += 1,
                    Tag::BlockQuote(_) => quote += 1,
                    Tag::Link { .. } => link = true,
                    Tag::CodeBlock(_) => code = true,
                    Tag::List(number) => {
                        if !line.is_empty() {
                            blocks.push(std::mem::take(&mut line));
                        }
                        lists.push(number);
                    }
                    _ => {}
                }
                continue;
            }
            Event::End(TagEnd::TableCell) => ("  │  ".into(), false),
            Event::End(tag) => {
                if !line.is_empty()
                    && matches!(
                        tag,
                        TagEnd::Heading(_)
                            | TagEnd::CodeBlock
                            | TagEnd::Paragraph
                            | TagEnd::Item
                            | TagEnd::HtmlBlock
                            | TagEnd::TableHead
                            | TagEnd::TableRow
                    )
                {
                    blocks.push(std::mem::take(&mut line));
                }
                match tag {
                    TagEnd::Heading(_) => heading = 0,
                    TagEnd::Strong => bold -= 1,
                    TagEnd::Emphasis => italic -= 1,
                    TagEnd::Strikethrough => strike -= 1,
                    TagEnd::BlockQuote(_) => quote -= 1,
                    TagEnd::Link => link = false,
                    TagEnd::CodeBlock => code = false,
                    TagEnd::List(_) => {
                        lists.pop();
                    }
                    _ => {}
                }
                continue;
            }
            Event::Text(s) => (s, false),
            Event::Code(s) => (s, true),
            Event::HardBreak => ("\n".into(), false),
            Event::SoftBreak => (" ".into(), false),
            Event::TaskListMarker(checked) => (if checked { "[x] " } else { "[ ] " }.into(), true),
            Event::Rule => {
                blocks.push(vec![json!({"rule":true})]);
                continue;
            }
            _ => continue,
        };
        let end = text.floor_char_boundary(text.len().min(remaining));
        line.push(json!({"text":text[..end],"heading":heading,"bold":bold>0,"italic":italic>0||quote>0,
            "strike":strike>0,"link":link,"code":code||inline_code,"depth":(lists.len()+quote).min(8)}));
        remaining -= end;
        spans += 1;
        if end < text.len() {
            abbreviated = true;
            break;
        }
    }
    if !line.is_empty() {
        blocks.push(line);
    }
    json!({"blocks":blocks,"abbreviated":abbreviated})
}

pub fn html(title: &str, source: &str) -> Result<String> {
    let mut output = Output(String::from(
        r#"<!doctype html><html><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<meta name="referrer" content="no-referrer"><meta http-equiv="x-dns-prefetch-control" content="off">
<meta name="viewport" content="width=device-width,initial-scale=1">
<style>body{max-width:46rem;margin:3rem auto;padding:0 1rem;font:17px/1.6 system-ui;overflow-wrap:anywhere}
pre,blockquote{background:#eef2f6;padding:1rem;overflow:auto}table{border-collapse:collapse}td,th{border:1px solid #c7ced8;padding:.4rem}</style><title>"#,
    ));
    html::write_html_fmt(&mut output, std::iter::once(Event::Text(title.into())))?;
    output.write_str("</title></head><body>")?;
    html::write_html_fmt(&mut output, events(source))
        .map_err(|_| anyhow::anyhow!("HTML exceeds 16 MiB. Export Markdown instead."))?;
    output.write_str("</body></html>\n")?;
    Ok(output.0)
}

#[test]
fn reading_shows_styled_text_and_bounds_the_sample_without_following_images() {
    let short = reading("# Notice\n\n**First** ![diagram](https://example.org/sensitive.png)");
    assert_eq!(short["blocks"][0][0]["heading"], 1);
    assert_eq!(short["blocks"][1][0]["bold"], true);
    assert!(!short.to_string().contains("example.org"));
    let long = reading(&"📚".repeat(20_000));
    assert_eq!(long["abbreviated"], true);
    assert_eq!(long["blocks"][0][0]["text"].as_str().unwrap().len(), 48_000);
}

#[test]
fn html_does_not_embed_raw_markup_or_images() {
    let page = html(
        "</title>",
        "<b>raw</b> ![image](https://example.org/image) [no](file:///x)",
    )
    .unwrap();
    assert!(page.contains("&lt;/title&gt;") && page.contains("[Image: image]"));
    assert!(!page.contains("<b>") && !page.contains("example.org") && !page.contains("file:"));
}
