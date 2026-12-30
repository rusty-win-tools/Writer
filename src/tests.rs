use super::{library::Library, publish, storage};
use anyhow::Result;
use pulse_ui::Palette;
use std::{fs, path::PathBuf};

fn sample() -> Result<Library> {
    let mut lib = Library::default();
    lib.add_fragment(
        "Notice".into(),
        "notice".into(),
        "Hello {{> reader }}!".into(),
    )?;
    lib.add_fragment("Audience".into(), "reader".into(), "everyone".into())?;
    lib.add_fragment("Footer".into(), "footer".into(), "_Thank you_".into())?;
    lib.document(None, "Newsletter".into())?;
    lib.append(0, &["notice".into(), "footer".into()])?;
    Ok(lib)
}

#[test]
fn one_source_multiple_documents_and_edition_fallbacks() -> Result<()> {
    let mut lib = sample()?;
    lib.document(None, "Letter".into())?;
    lib.append(1, &["notice".into(), "notice".into()])?;
    let edition = lib.edition(None, "Staff".into())?;
    lib.edition(None, "Visitors".into())?;
    lib.customize(1, "Staff", false)?;
    *lib.fragments[1].variants.get_mut("Staff").unwrap() = "team".into();
    lib.customize(2, "Staff", true)?;
    lib.fragments[1].shared = "neighbors".into();
    assert_eq!(
        lib.assemble(0, "Visitors")?,
        "Hello neighbors!\n\n_Thank you_"
    );
    assert_eq!(lib.assemble(1, "Staff")?, "Hello team!\n\nHello team!");
    assert_eq!(lib.assemble(0, "Staff")?, "Hello team!");
    lib.edition(Some(edition), "Internal".into())?;
    assert_eq!(lib.assemble(0, "Internal")?, "Hello team!");
    assert!(lib.assemble(0, "Staff").is_err());
    lib.move_part(0, 1, 0)?;
    assert_eq!(lib.assemble(0, "")?, "_Thank you_\n\nHello neighbors!");
    assert!(lib.move_part(0, 9, 0).is_err());
    lib.remove_edition(edition);
    assert!(lib.fragments[2].variants.is_empty());
    Ok(())
}

#[test]
fn unresolved_or_cyclic_variants_do_not_publish_or_poison_other_editions() -> Result<()> {
    let mut lib = sample()?;
    lib.edition(None, "Draft".into())?;
    lib.fragments[1]
        .variants
        .insert("Draft".into(), "{{>notice}}".into());
    let cycle = lib.assemble(0, "Draft").unwrap_err().to_string();
    assert!(cycle.contains("notice → reader → notice"));
    assert!(lib.assemble(0, "").is_ok());
    lib.fragments[1]
        .variants
        .insert("Draft".into(), "{{>absent}}".into());
    assert!(
        lib.assemble(0, "Draft")
            .unwrap_err()
            .to_string()
            .contains("notice → reader → absent")
    );
    lib.fragments[1].shared = "☀\\{{>absent}}".into();
    assert!(lib.assemble(0, "")?.starts_with("Hello ☀{{>absent}}!"));
    lib.fragments[1].shared = "{{>unclosed".into();
    assert!(lib.assemble(0, "").is_err());
    lib.documents[0].parts[0] = "missing".into();
    assert!(
        lib.assemble(0, "")
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
    assert!(lib.validate().is_ok());
    Ok(())
}

#[test]
fn omitted_parts_do_not_consume_the_remaining_output_budget() -> Result<()> {
    let mut lib = Library::default();
    lib.add_fragment("Chunk".into(), "chunk".into(), "x".repeat(65_536))?;
    lib.add_fragment("Whole".into(), "whole".into(), "{{>chunk}}".repeat(32))?;
    lib.add_fragment("Optional".into(), "optional".into(), "tail".into())?;
    lib.edition(None, "Short".into())?;
    lib.customize(2, "Short", true)?;
    lib.document(None, "Book".into())?;
    lib.append(0, &["whole".into(), "optional".into()])?;
    assert_eq!(lib.assemble(0, "Short")?.len(), 2 * 1024 * 1024);
    assert!(lib.assemble(0, "").is_err());
    Ok(())
}

#[test]
fn empty_exponential_graph_stops_at_reference_budget() -> Result<()> {
    let mut lib = Library::default();
    lib.document(None, "Repetition".into())?;
    lib.append(0, &["n0".into()])?;
    for i in 0..16 {
        let next = format!("{{{{>n{}}}}}", i + 1);
        let body = if i == 15 {
            String::new()
        } else {
            next.repeat(2)
        };
        lib.add_fragment(format!("Part {i}"), format!("n{i}"), body)?;
    }
    assert!(
        lib.assemble(0, "")
            .unwrap_err()
            .to_string()
            .contains("Too many")
    );
    Ok(())
}

#[test]
fn duplicate_keys_edition_collisions_and_dangling_deletes_are_non_mutating() -> Result<()> {
    let mut lib = sample()?;
    lib.edition(None, "Public".into())?;
    lib.fragments[1]
        .variants
        .insert("Public".into(), "{{>footer}}".into());
    lib.documents[0].parts.pop();
    let before = lib.clone();
    assert!(lib.remove_fragment(2).is_err());
    assert!(lib.remove_fragment(0).is_err());
    assert!(
        lib.add_fragment("Different".into(), "notice".into(), "oops".into())
            .is_err()
    );
    assert!(lib.edition(None, "PUBLIC".into()).is_err());
    assert!(lib.edition(None, "shared".into()).is_err());
    assert_eq!(lib, before);
    Ok(())
}

#[test]
fn html_is_a_document_without_live_embeds_or_raw_markup() -> Result<()> {
    let mut lib = sample()?;
    lib.documents[0].title = "</title><b>Title</b>".into();
    lib.fragments[0].shared = "# Head & **more**\n\n<script>evil()</script>\n\n![badge](https://example.org/image) [bad](javascript:evil) [good](https://example.org) <info@example.org>".into();
    let proof = publish::build(&lib, 0, "", Palette::new(false, "Writer"))?;
    let html = proof.html.unwrap();
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("<h1>Head &amp; <strong>more</strong></h1>"));
    assert!(html.contains("&lt;script&gt;") && !html.contains("<script>"));
    assert!(!html.contains("javascript:") && !html.contains("<img") && !html.contains("/image"));
    assert!(html.contains("href=\"https://example.org\""));
    assert!(html.contains("href=\"mailto:info@example.org\""));
    assert!(!html.contains("</title><b>"));
    assert!(proof.markdown.contains("![badge]"));
    assert!(
        proof
            .reading
            .iter()
            .any(|line| line.text.contains("Head & more"))
    );
    Ok(())
}

struct Files(PathBuf);
impl Files {
    fn new(name: &str) -> Result<Self> {
        let path = PathBuf::from(format!(".writer-check-{name}-{}", std::process::id()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn markdown_import_and_export_are_copies_not_overwrites() -> Result<()> {
    let root = Files::new("markdown")?;
    let original = root.0.join("Notice.MD");
    let output = root.0.join("output.md");
    let text = "# Café\r\n\r\n**こんにちは**\r\n";
    fs::write(&original, format!("\u{feff}{text}"))?;
    let mut lib = storage::import(sample()?, vec![original.clone()])?;
    assert_eq!(lib.fragments.last().unwrap().key, "notice-2");
    lib.document(None, "Copy".into())?;
    lib.append(1, &["notice-2".into()])?;
    let bytes = lib.assemble(1, "")?;
    assert_eq!(bytes, text);
    storage::write_new(&output, &["md"], bytes.as_bytes())?;
    assert!(storage::write_new(&original, &["md"], b"changed").is_err());
    assert!(storage::write_new(&output, &["md"], b"changed").is_err());
    assert!(storage::write_new(&root.0.join("wrong.exe"), &["html"], b"bad").is_err());
    assert_eq!(fs::read_to_string(&original)?, format!("\u{feff}{text}"));
    let reopened = storage::import(Library::default(), vec![output])?;
    assert_eq!(reopened.fragments[0].shared, text);
    let bad = root.0.join("bad.md");
    fs::write(&bad, [255, 0, 7])?;
    assert!(storage::import(lib, vec![original, bad]).is_err());
    Ok(())
}

#[test]
fn local_and_portable_roundtrip_with_recoverable_replacement() -> Result<()> {
    let root = Files::new("roundtrip")?;
    let path = root.0.join("library.json");
    let mut lib = sample()?;
    lib.edition(None, "Short".into())?;
    lib.customize(2, "Short", true)?;
    storage::save_local(&path, &lib)?;
    assert_eq!(storage::read_local(&path)?, lib);
    let next = Library::default();
    let backup = storage::replace_local(&path, &lib, &next)?.unwrap();
    assert_eq!(storage::read_library(&backup)?, lib);
    assert_eq!(storage::read_local(&path)?, next);
    let mut invalid = serde_json::to_value(&lib)?;
    invalid["version"] = 3.into();
    fs::write(&path, serde_json::to_vec(&invalid)?)?;
    assert!(storage::read_local(&path).is_err());
    assert_eq!(fs::read(&path)?, serde_json::to_vec(&invalid)?);
    Ok(())
}
