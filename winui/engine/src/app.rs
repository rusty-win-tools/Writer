#[path = r"..\..\..\src\library.rs"]
mod library;
mod publish;

use anyhow::{Context, Result, bail, ensure};
use library::{Fragment, Library, SOURCE, TITLE};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;

const MAX_FILE: usize = 64 * 1024 * 1024;
const MD: &[&str] = &["md", "markdown"];

#[derive(Default)]
pub struct Engine {
    file: Option<PathBuf>,
    current: Option<Library>,
    expected: Option<Vec<u8>>,
    restore: Option<Library>,
    import: Vec<Fragment>,
    // Keep one reversible structural change. A later source edit invalidates it.
    history: Option<(Library, bool)>,
}

fn check_file(path: &Path, extensions: &[&str]) -> Result<()> {
    ensure!(crate::store::local(path), "Choose a file on a local drive.");
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    ensure!(
        extensions.iter().any(|v| v.eq_ignore_ascii_case(ext)),
        "Choose a .{} file.",
        extensions.join(" or .")
    );
    Ok(())
}

fn file(request: &Value, extensions: &[&str]) -> Result<PathBuf> {
    let path = PathBuf::from(request["path"].as_str().context("Choose a file.")?);
    check_file(&path, extensions)?;
    Ok(path)
}

fn read(path: &Path, limit: usize) -> Result<Option<Vec<u8>>> {
    let info = match fs::symlink_metadata(path) {
        Ok(info) => info,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        info.is_file(),
        "Choose a regular file, not a directory or link."
    );
    ensure!(
        info.len() <= limit as u64,
        "File exceeds {} KiB.",
        limit / 1024
    );
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "File exceeds {} KiB.", limit / 1024);
    Ok(Some(bytes))
}

fn decode(bytes: &[u8]) -> Result<Library> {
    let lib: Library = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        .context("Invalid Writer library. The original file has not been changed")?;
    lib.validate()?;
    Ok(lib)
}

fn encode(lib: &Library) -> Result<Vec<u8>> {
    lib.validate()?;
    let data = serde_json::to_vec_pretty(lib)?;
    ensure!(
        data.len() <= MAX_FILE,
        "Library would be too large to reopen."
    );
    Ok(data)
}

fn stage(path: &Path, bytes: &[u8]) -> Result<NamedTempFile> {
    let mut pending = NamedTempFile::new_in(path.parent().context("Choose a folder.")?)?;
    pending.write_all(bytes)?;
    pending.as_file().sync_all()?;
    Ok(pending)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<Value> {
    stage(path, bytes)?
        .persist_noclobber(path)
        .context("Cannot export. Choose a new, unused filename")?;
    Ok(json!(true))
}

fn catalog(lib: &Library) -> Value {
    let fragments: Vec<_> = lib
        .fragments
        .iter()
        .map(|f| {
            let variants: std::collections::BTreeMap<_, _> = f
                .variants
                .keys()
                .map(|name| (name, f.state(name)))
                .collect();
            json!({"title":f.title,"key":f.key,"variants":variants})
        })
        .collect();
    json!({"documents":lib.documents,"editions":lib.editions,"fragments":fragments,"bytes":lib.text_bytes()})
}

fn doc(lib: &Library, req: &Value) -> Result<usize> {
    lib.documents
        .iter()
        .position(|d| req["doc"] == d.title)
        .context("Choose a document.")
}

fn fragment(lib: &Library, req: &Value) -> Result<usize> {
    lib.find(req["key"].as_str().unwrap_or_default())
        .context("Choose a fragment.")
}

fn edition<'a>(lib: &Library, req: &'a Value) -> Result<&'a str> {
    let name = req["edition"].as_str().unwrap_or_default();
    ensure!(
        name.is_empty() || lib.editions.iter().any(|e| e == name),
        "Choose an existing edition."
    );
    Ok(name)
}

#[derive(Deserialize)]
struct Edit {
    key: String,
    title: String,
    text: String,
    edition: String,
}

fn edit(lib: &mut Library, value: &Value) -> Result<()> {
    let edit: Edit = serde_json::from_value(value.clone())?;
    let i = lib.find(&edit.key).context("Choose a fragment.")?;
    let f = &mut lib.fragments[i];
    let text = edit.text.replace("\r\n", "\n").replace('\r', "\n");
    f.title = edit.title.trim().to_owned();
    if edit.edition.is_empty() {
        f.shared = text;
    } else {
        *f.variants
            .get_mut(&edit.edition)
            .context("Customize this edition first.")? = text;
    }
    lib.validate()
}

fn review_import(lib: &Library, req: &Value) -> Result<Vec<Fragment>> {
    let paths: Vec<PathBuf> = serde_json::from_value(req["paths"].clone())?;
    ensure!(
        (1..=64).contains(&paths.len()),
        "Choose 1–64 Markdown files."
    );
    let mut staged = lib.clone();
    for path in paths {
        check_file(&path, MD)?;
        let bytes = read(&path, SOURCE * 4 + 3)?.context("File not found.")?;
        let text = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
            .with_context(|| format!("Expected UTF-8 Markdown in {}", path.display()))?;
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let title: String = stem.trim().chars().take(TITLE).collect();
        let title = title.trim().to_owned();
        let key = staged.free_key(&title);
        staged.add_fragment(title, key, text.to_owned())?;
    }
    Ok(staged.fragments.split_off(lib.fragments.len()))
}

fn accept_import(lib: &mut Library, req: &Value, reviewed: &[Fragment]) -> Result<Value> {
    ensure!(
        req["confirmed"] == true && !reviewed.is_empty(),
        "Review the import first."
    );
    let order: Vec<usize> = serde_json::from_value(req["order"].clone())?;
    let mut seen = std::collections::HashSet::new();
    ensure!(
        !order.is_empty() && order.iter().all(|i| *i < reviewed.len() && seen.insert(*i)),
        "Choose files from this review."
    );
    let keys: Vec<_> = order.iter().map(|&i| reviewed[i].key.clone()).collect();
    lib.fragments
        .extend(order.into_iter().map(|i| reviewed[i].clone()));
    let target = match req["mode"].as_str() {
        Some("fragments") => None,
        Some("append") => Some(doc(lib, req)?),
        Some("document") => {
            let name = req["name"].as_str().context("Name the new document.")?;
            Some(lib.document(None, name.trim().to_owned())?)
        }
        _ => bail!("Choose where to import the fragments."),
    };
    if let Some(i) = target {
        lib.append(i, &keys)?;
    }
    Ok(json!({"key":keys[0],"count":keys.len(),"doc":target.map(|i|&lib.documents[i].title)}))
}

fn change(lib: &mut Library, op: &str, req: &Value) -> Result<Value> {
    let name = req["name"].as_str().unwrap_or_default().trim().to_owned();
    let confirmed = req["confirmed"] == true;
    let edition = edition(lib, req)?;
    match op {
        "document" => {
            let index = if req["doc"].is_null() {
                None
            } else {
                Some(doc(lib, req)?)
            };
            lib.document(index, name)?;
        }
        "deleteDocument" if confirmed => {
            lib.documents.remove(doc(lib, req)?);
        }
        "edition" | "deleteEdition" => {
            let index = lib.editions.iter().position(|e| e == edition);
            if op == "deleteEdition" {
                ensure!(confirmed, "Confirm deletion of all variants first.");
                lib.remove_edition(index.context("Choose a named edition.")?);
            } else {
                lib.edition(index, name)?;
            }
        }
        "fragment" => {
            let key = req["key"]
                .as_str()
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| lib.free_key(&name));
            lib.add_fragment(name, key.clone(), String::new())?;
            if !req["doc"].is_null() {
                lib.append(doc(lib, req)?, std::slice::from_ref(&key))?;
            }
            return Ok(json!({"key":key}));
        }
        "renameFragment" => {
            let i = fragment(lib, req)?;
            lib.fragments[i].title = name;
        }
        "append" | "detach" | "move" | "replace" => {
            let d = doc(lib, req)?;
            let pos = || {
                req["part"]
                    .as_u64()
                    .map(|v| v as usize)
                    .context("Select a part.")
            };
            if matches!(op, "append" | "replace") {
                let key = lib.fragments[fragment(lib, req)?].key.clone();
                if op == "append" {
                    lib.append(d, &[key])?;
                } else {
                    ensure!(confirmed, "Confirm which part to replace.");
                    *lib.documents[d]
                        .parts
                        .get_mut(pos()?)
                        .context("Select a part.")? = key;
                }
            } else if op == "move" {
                let to = req["to"]
                    .as_u64()
                    .context("Selected part is already first.")? as usize;
                lib.move_part(d, pos()?, to)?;
            } else {
                ensure!(confirmed, "Confirm part removal first.");
                let index = pos()?;
                ensure!(index < lib.documents[d].parts.len(), "Select a part.");
                lib.documents[d].parts.remove(index);
            }
        }
        "save" => edit(lib, &req["edit"])?,
        "customize" | "omit" | "revert" | "deleteFragment" => {
            let i = fragment(lib, req)?;
            match op {
                "deleteFragment" if confirmed => lib.remove_fragment(i)?,
                "revert" if confirmed => {
                    lib.fragments[i]
                        .variants
                        .remove(edition)
                        .context("This edition already uses the shared text.")?;
                }
                "customize" => lib.customize(i, edition, false)?,
                "omit" if confirmed => {
                    ensure!(!edition.is_empty(), "Choose a named edition.");
                    lib.fragments[i]
                        .variants
                        .insert(edition.into(), String::new());
                }
                _ => bail!("Confirm this change first."),
            }
        }
        _ => bail!("Unknown Writer command."),
    }
    Ok(json!(true))
}

impl Engine {
    pub fn handle(&mut self, req: &Value) -> Result<Value> {
        let op = req["op"].as_str().context("Missing command.")?;
        if self.file.is_none() {
            self.file = Some(crate::data_dir()?.join("library.json"));
        }
        let live = self.file.as_ref().context("Profile unavailable.")?;
        if op == "profile" {
            return Ok(json!({"file":live,"ready":self.current.is_some()}));
        }
        let reload = op == "list" && req["reload"] == true;
        if reload {
            ensure!(
                req["confirmed"] == true,
                "Confirm the library reload first."
            );
        }
        if self.current.is_none() || reload {
            ensure!(op == "list", "Reopen the library before editing.");
            let expected = read(live, MAX_FILE)?;
            let current = expected
                .as_deref()
                .map(decode)
                .transpose()?
                .unwrap_or_default();
            self.expected = expected;
            self.current = Some(current);
            self.history = None;
            self.restore = None;
            self.import.clear();
        }
        let lib = self.current.as_ref().context("Library unavailable.")?;
        match op {
            "list" => return Ok(catalog(lib)),
            "history" => {
                return Ok(
                    json!({"available":self.history.is_some(),"redo":self.history.as_ref().is_some_and(|(_,redo)|*redo)}),
                );
            }
            "reviewImport" => {
                self.restore = None;
                self.import.clear();
                self.import = review_import(lib, req)?;
                let rows: Vec<_> = self.import.iter().map(|part| {
                    json!({"title":part.title,"key":part.key,"bytes":part.shared.len(),
                        "links":part.shared.contains("{{>"),"sample":part.shared.trim().chars().take(100).collect::<String>()})
                }).collect();
                return Ok(json!({"rows":rows}));
            }
            "cancelReview" => {
                self.restore = None;
                self.import.clear();
                return Ok(json!(true));
            }
            "get" => {
                let f = &lib.fragments[fragment(lib, req)?];
                let edition = edition(lib, req)?;
                return Ok(
                    json!({"title":f.title,"text":f.source(edition),"state":f.state(edition),"uses":lib.used_by(&f.key)}),
                );
            }
            "proof" | "export" | "copy" => {
                let d = doc(lib, req)?;
                let text = lib.assemble(d, edition(lib, req)?)?;
                if op == "copy" {
                    return Ok(json!({"text": text}));
                }
                let words = text.split_whitespace().count();
                if op == "proof" && req["read"] == true {
                    let reading = publish::reading(&text);
                    return Ok(
                        json!({"reading":reading,"words":words,"bytes":text.len(),"page":0,"pages":1}),
                    );
                }
                let html = req["html"] == true;
                let output = if html {
                    publish::html(&lib.documents[d].title, &text)?
                } else {
                    text
                };
                if op == "export" {
                    return write_new(
                        &file(req, if html { &["html", "htm"] } else { MD })?,
                        output.as_bytes(),
                    );
                }
                const PAGE: usize = 48_000;
                let pages = output.chars().count().div_ceil(PAGE).max(1);
                let page = (req["page"].as_u64().unwrap_or_default() as usize).min(pages - 1);
                let text: String = output.chars().skip(page * PAGE).take(PAGE).collect();
                return Ok(
                    json!({"text":text,"page":page,"pages":pages,"words":words,"bytes":output.len()}),
                );
            }
            "backup" => {
                let mut copy = lib.clone();
                if !req["edit"].is_null() {
                    edit(&mut copy, &req["edit"])?;
                }
                return write_new(&file(req, &["writer"])?, &encode(&copy)?);
            }
            "source" => {
                let part = &lib.fragments[fragment(lib, req)?];
                let audience = edition(lib, req)?;
                let edit: Option<Edit> = serde_json::from_value(req["edit"].clone())?;
                let draft;
                let source = if let Some(edit) = edit {
                    ensure!(
                        edit.key == part.key && edit.edition == audience,
                        "Select the edited fragment."
                    );
                    draft = edit.text.replace("\r\n", "\n").replace('\r', "\n");
                    ensure!(
                        draft.chars().count() <= SOURCE && !draft.contains('\0'),
                        "Invalid fragment text."
                    );
                    &draft
                } else {
                    part.source(audience)
                };
                return write_new(&file(req, MD)?, source.as_bytes());
            }
            "inspect" => {
                self.import.clear();
                self.restore = None;
                let bytes =
                    read(&file(req, &["writer"])?, MAX_FILE)?.context("Backup not found.")?;
                let next = decode(&bytes)?;
                let result = catalog(&next);
                self.restore = Some(next);
                return Ok(result);
            }
            _ => {}
        }
        let mut next = lib.clone();
        let result = if op == "restore" {
            ensure!(
                req["confirmed"] == true,
                "Review and confirm the backup first."
            );
            next = self.restore.take().context("Choose a backup to review.")?;
            json!(true)
        } else if op == "import" {
            accept_import(&mut next, req, &self.import)?
        } else if matches!(op, "undo" | "redo") {
            let (prior, redo) = self
                .history
                .as_ref()
                .context("No library change available.")?;
            ensure!(
                req["confirmed"] == true && *redo == (op == "redo"),
                "Review the change first."
            );
            next = prior.clone();
            json!(true)
        } else {
            change(&mut next, op, req)?
        };
        let bytes = encode(&next)?;
        let staged = stage(live, &bytes)?;
        ensure!(
            read(live, MAX_FILE)? == self.expected,
            "Library changed on disk. Save a separate backup and reopen Writer."
        );
        if op == "restore" && lib != &Library::default() {
            let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
            write_new(
                &live.with_file_name(format!("Previous-{now}.writer")),
                &encode(lib)?,
            )?;
            ensure!(
                read(live, MAX_FILE)? == self.expected,
                "Library changed during restore."
            );
        }
        if self.expected.is_some() {
            staged.persist(live)?;
        } else {
            staged.persist_noclobber(live)?;
        }
        self.history = self
            .current
            .replace(next)
            .filter(|_| op != "save")
            .map(|previous| (previous, op == "undo"));
        self.expected = Some(bytes);
        self.import.clear();
        self.restore = None;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(dir: &tempfile::TempDir) -> Result<Engine> {
        let mut app = Engine {
            file: Some(dir.path().join("library.json")),
            ..Engine::default()
        };
        app.handle(&json!({"op":"list"}))?;
        app.handle(&json!({"op":"document","name":"Notice"}))?;
        app.handle(&json!({"op":"fragment","name":"Intro","doc":"Notice"}))?;
        Ok(app)
    }

    #[test]
    fn edition_proof_resolves_shared_references_and_blocks_cycles() -> Result<()> {
        let dir = tempfile::tempdir_in("src")?;
        let mut app = app(&dir)?;
        app.handle(&json!({"op":"fragment","name":"Team"}))?;
        app.handle(&json!({"op":"save","edit":{"key":"intro","title":"Intro","text":"Hi {{>team}}","edition":""}}))?;
        app.handle(&json!({"op":"edition","name":"Staff"}))?;
        app.handle(&json!({"op":"customize","edition":"Staff","key":"team"}))?;
        let save = |text: &str| json!({"op":"save","edit":{"key":"team","title":"Team","text":text,"edition":"Staff"}});
        app.handle(&save("crew"))?;
        let proof = json!({"op":"proof","edition":"Staff","doc":"Notice"});
        assert_eq!(app.handle(&proof)?["text"], "Hi crew");
        app.handle(&save("{{>intro}}"))?;
        assert!(app.handle(&proof).is_err());
        assert_eq!(
            app.handle(&json!({"op":"proof","doc":"Notice"}))?["text"],
            "Hi "
        );
        assert!(
            app.handle(&json!({"op":"deleteFragment","key":"team","confirmed":true}))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn relabel_and_omit_leave_a_shared_reference_available_in_other_editions() -> Result<()> {
        let dir = tempfile::tempdir_in("src")?;
        let mut app = app(&dir)?;
        app.handle(&json!({"op":"save","edit":{"key":"intro","title":"Intro","text":"Hello","edition":""}}))?;
        app.handle(&json!({"op":"edition","name":"Remote"}))?;
        app.handle(&json!({"op":"omit","key":"intro","edition":"Remote","confirmed":true}))?;
        app.handle(&json!({"op":"renameFragment","key":"intro","name":"Opening"}))?;
        let catalog = app.handle(&json!({"op":"list"}))?;
        assert_eq!(catalog["fragments"][0]["variants"]["Remote"], "Omitted");
        assert_eq!(catalog["fragments"][0]["title"], "Opening");
        assert_eq!(catalog["documents"][0]["parts"], json!(["intro"]));
        assert_eq!(
            app.handle(&json!({"op":"proof","doc":"Notice"}))?["text"],
            "Hello"
        );
        assert!(
            app.handle(&json!({"op":"proof","doc":"Notice","edition":"Remote"}))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn imports_exact_reviewed_order_then_undo_preserves_existing_fragments() -> Result<()> {
        let dir = tempfile::tempdir_in("src")?;
        let mut app = app(&dir)?;
        let a = std::path::absolute(dir.path().join("Intro.md"))?;
        let b = a.with_file_name("Other.markdown");
        fs::write(&a, "First")?;
        fs::write(&b, [0xff])?;
        let review = json!({"op":"reviewImport","paths":[a,b]});
        let accept = json!({"op":"import","confirmed":true,"order":[1,0],"mode":"document","name":"Chapter"});
        assert!(app.handle(&review).is_err());
        assert!(app.handle(&accept).is_err());
        fs::write(&b, "\u{feff}Second")?;
        assert_eq!(app.handle(&review)?["rows"][0]["key"], "intro-2");
        fs::write(&b, "File changed")?;
        assert!(app.handle(&json!({"op":"import","confirmed":true,"order":[1,1],"mode":"append","doc":"Notice"})).is_err());
        assert!(app.handle(&json!({"op":"import"})).is_err());
        app.handle(&accept)?;
        let proof = json!({"op":"proof","doc":"Chapter"});
        assert_eq!(app.handle(&proof)?["text"], "Second\n\nFirst");
        assert!(app.handle(&json!({"op":"undo"})).is_err());
        app.handle(&json!({"op":"undo","confirmed":true}))?;
        assert!(app.handle(&proof).is_err());
        assert_eq!(
            app.handle(&json!({"op":"list"}))?["fragments"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        app.handle(&json!({"op":"redo","confirmed":true}))?;
        assert_eq!(app.handle(&proof)?["text"], "Second\n\nFirst");
        assert!(
            app.handle(&json!({"op":"deleteDocument","doc":"Chapter"}))
                .is_err()
        );
        app.handle(&json!({"op":"deleteDocument","doc":"Chapter","confirmed":true}))?;
        assert_eq!(
            app.handle(&json!({"op":"get","key":"other"}))?["text"],
            "Second"
        );
        Ok(())
    }

    #[test]
    fn restore_requires_review_preserves_prior_library_and_never_overwrites_export() -> Result<()> {
        let dir = tempfile::tempdir_in("src")?;
        let mut app = app(&dir)?;
        let path = std::path::absolute(dir.path().join("saved.writer"))?;
        let backup = json!({"op":"backup","path":path});
        app.handle(&backup)?;
        app.handle(&json!({"op":"edition","name":"Second"}))?;
        assert!(app.handle(&backup).is_err());
        app.handle(&json!({"op":"inspect","path":path}))?;
        assert!(app.handle(&json!({"op":"restore"})).is_err());
        app.handle(&json!({"op":"restore","confirmed":true}))?;
        assert_eq!(app.handle(&json!({"op":"list"}))?["editions"], json!([]));
        let previous = fs::read_dir(dir.path())?
            .flatten()
            .find(|f| f.file_name().to_string_lossy().starts_with("Previous-"))
            .unwrap();
        assert_eq!(decode(&fs::read(previous.path())?)?.editions, ["Second"]);
        Ok(())
    }

    #[test]
    fn failed_reload_keeps_both_current_draft_and_disk_guard() -> Result<()> {
        let dir = tempfile::tempdir_in("src")?;
        let mut app = app(&dir)?;
        let live = dir.path().join("library.json");
        fs::write(&live, "outside copy")?;
        let reload = json!({"op":"list","reload":true,"confirmed":true});
        assert!(app.handle(&reload).is_err());
        assert_eq!(
            app.handle(&json!({"op":"list"}))?["documents"][0]["title"],
            "Notice"
        );
        assert!(
            app.handle(&json!({"op":"edition","name":"New edition"}))
                .is_err()
        );
        assert_eq!(fs::read_to_string(&live)?, "outside copy");
        fs::write(&live, encode(&Library::default())?)?;
        assert!(app.handle(&json!({"op":"list","reload":true})).is_err());
        assert_eq!(app.handle(&reload)?["documents"], json!([]));
        assert_eq!(app.handle(&json!({"op":"history"}))?["available"], false);
        Ok(())
    }
}
