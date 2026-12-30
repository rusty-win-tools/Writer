use crate::{
    DOCUMENTS, EDITIONS, FRAGMENTS, FileAction, Library, Writer,
    library::{self, KEY, SOURCE, TEXT_BUDGET, TITLE},
    storage::{self, Job},
};
use anyhow::{Result, ensure};
use pulse_ui::{
    egui::{self, *},
    primary, small,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Name {
    Document,
    Fragment,
    Edition,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    Append,
    Replace(usize),
    Reference,
}

#[derive(Clone, Copy)]
pub enum Remove {
    Document,
    Part(usize),
    Fragment,
    Variant,
    Edition,
    Unsaved,
}

pub enum Dialog {
    Name {
        kind: Name,
        index: Option<usize>,
        name: String,
        key: String,
        append: bool,
        focus: bool,
    },
    Pick {
        action: Pick,
        filter: String,
    },
    Remove(Remove),
    Import {
        lib: Library,
        mode: usize,
        name: String,
    },
    Restore(Library),
    Uses(Vec<String>),
    Guide,
}

impl Writer {
    pub fn name(&mut self, kind: Name, index: Option<usize>, append: bool) {
        let name = index
            .map(|i| match kind {
                Name::Document => self.lib.documents[i].title.clone(),
                Name::Fragment => self.lib.fragments[i].title.clone(),
                Name::Edition => self.lib.editions[i].clone(),
            })
            .unwrap_or_default();
        self.show(Dialog::Name {
            kind,
            index,
            name,
            key: String::new(),
            append,
            focus: true,
        });
    }

    pub fn pick(&mut self, action: Pick) {
        self.show(Dialog::Pick {
            action,
            filter: String::new(),
        });
    }

    fn apply_name(
        &mut self,
        kind: Name,
        index: Option<usize>,
        name: &str,
        key: &str,
        append: bool,
    ) -> Result<()> {
        let name = name.trim().to_owned();
        library::valid_title(&name)?;
        match kind {
            Name::Document => {
                self.sel.doc = self.lib.document(index, name)?;
                self.sel.page = DOCUMENTS;
            }
            Name::Edition => {
                self.sel.edition = Some(self.lib.edition(index, name)?);
                self.sel.page = EDITIONS;
                self.generation += 1;
            }
            Name::Fragment => {
                if let Some(i) = index {
                    self.lib.fragments[i].title = name;
                } else {
                    let key = if key.trim().is_empty() {
                        self.lib.free_key(&name)
                    } else {
                        key.trim().to_owned()
                    };
                    let mut next = self.lib.clone();
                    let i = next.add_fragment(name, key.clone(), String::new())?;
                    if append {
                        next.append(self.sel.doc, &[key])?;
                    }
                    self.lib = next;
                    self.sel.fragment = i;
                    self.sel.edition = None;
                    self.sel.filter.clear();
                    self.sel.page = FRAGMENTS;
                    self.sel.focus_source = true;
                }
            }
        }
        self.changed();
        Ok(())
    }

    fn apply_pick(&mut self, ctx: &Context, action: Pick, key: String) -> Result<()> {
        match action {
            Pick::Append => self.lib.append(self.sel.doc, &[key])?,
            Pick::Replace(i) => self.lib.documents[self.sel.doc].parts[i] = key,
            Pick::Reference => {
                ensure!(
                    self.editable(),
                    "Create a variant or switch to Shared first."
                );
                let id = self.editor_id();
                let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
                let insertion = format!("{{{{>{key}}}}}");
                ensure!(
                    self.lib.text_bytes() + insertion.len() <= TEXT_BUDGET,
                    "Library is full."
                );
                let text = self.source_mut();
                let chars = text.chars().count();
                ensure!(chars + insertion.len() <= SOURCE, "Fragment is full.");
                let index = state
                    .cursor
                    .char_range()
                    .map_or(chars, |r| r.primary.index.min(chars));
                let byte = text
                    .char_indices()
                    .nth(index)
                    .map_or(text.len(), |(i, _)| i);
                text.insert_str(byte, &insertion);
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(
                        egui::text::CCursor::new(index + insertion.len()),
                    )));
                state.store(ctx, id);
                self.sel.focus_source = true;
            }
        }
        self.changed();
        Ok(())
    }

    fn remove_message(&self, action: Remove) -> String {
        match action {
            Remove::Document => format!("Delete “{}” and its assembly order? All fragments stay in your library.", self.lib.documents[self.sel.doc].title),
            Remove::Part(i) => format!("Remove part {} ({}) from this document? The source stays in the library.", i+1, self.lib.documents[self.sel.doc].parts[i]),
            Remove::Fragment => format!("Permanently delete “{}” and its variants? In-use fragments cannot be deleted.", self.lib.fragments[self.sel.fragment].title),
            Remove::Variant => format!("Discard the {} version of “{}”? This edition will use its shared text again.", self.edition(), self.lib.fragments[self.sel.fragment].title),
            Remove::Edition => {
                let count = self.lib.fragments.iter().filter(|f| f.variants.contains_key(self.edition())).count();
                format!("Delete the edition “{}” and its {count} variants? Shared text will not change.", self.edition())
            }
            Remove::Unsaved => "The library could not be saved. Exit anyway and lose unsaved edits? Cancel to retry or back up your work.".into(),
        }
    }

    fn remove(&mut self, action: Remove) -> Result<()> {
        match action {
            Remove::Document => {
                self.lib.documents.remove(self.sel.doc);
                self.sel.doc = self.sel.doc.min(self.lib.documents.len().saturating_sub(1));
            }
            Remove::Part(i) => {
                self.lib.documents[self.sel.doc].parts.remove(i);
            }
            Remove::Fragment => {
                self.lib.remove_fragment(self.sel.fragment)?;
                self.sel.fragment = self
                    .sel
                    .fragment
                    .min(self.lib.fragments.len().saturating_sub(1));
                self.generation += 1;
            }
            Remove::Variant => {
                let edition = self.edition().to_owned();
                self.lib.fragments[self.sel.fragment]
                    .variants
                    .remove(&edition);
                self.generation += 1;
            }
            Remove::Edition => {
                if let Some(i) = self.sel.edition.take() {
                    self.lib.remove_edition(i);
                    self.generation += 1;
                }
            }
            Remove::Unsaved => {
                self.discard = true;
                return Ok(());
            }
        }
        self.changed();
        Ok(())
    }

    fn accept_import(&mut self, lib: &mut Library, mode: usize, name: &str) -> Result<()> {
        let start = self.lib.fragments.len();
        let keys: Vec<_> = lib.fragments[start..]
            .iter()
            .map(|f| f.key.clone())
            .collect();
        self.sel.page = if mode == 0 {
            FRAGMENTS
        } else {
            let doc = if mode == 1 {
                lib.document(None, name.trim().to_owned())?
            } else {
                self.sel.doc
            };
            lib.append(doc, &keys)?;
            self.sel.doc = doc;
            DOCUMENTS
        };
        self.lib = std::mem::take(lib);
        self.sel.fragment = start;
        self.sel.filter.clear();
        self.sel.edition = None;
        self.changed();
        Ok(())
    }

    pub fn dialogs(&mut self, ctx: &Context) {
        let t = self.shell.t;
        if let Some(error) = &self.error {
            if pulse_ui::dialog(ctx, t, "Could not complete the action", |ui| {
                ScrollArea::vertical().max_height(220.).show(ui, |ui| {
                    ui.label(error);
                });
                ui.button("Close").clicked()
            }) {
                self.error = None;
            }
            return;
        }
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let title = match &dialog {
            Dialog::Name { kind, index, .. } => match (kind, index.is_some()) {
                (Name::Document, false) => "New document",
                (Name::Fragment, false) => "New shared fragment",
                (Name::Edition, false) => "New edition",
                _ => "Rename",
            },
            Dialog::Pick { action, .. } => match action {
                Pick::Append => "Add a part",
                Pick::Replace(_) => "Replace this reference",
                Pick::Reference => "Insert reference at the cursor",
            },
            Dialog::Remove(Remove::Unsaved) => "Unsaved changes",
            Dialog::Remove(_) => "Confirm removal",
            Dialog::Import { .. } => "Import Markdown copies",
            Dialog::Restore(_) => "Restore a library",
            Dialog::Uses(_) => "Where this fragment is used",
            Dialog::Guide => "Writer quick guide",
        };
        let closed = pulse_ui::dialog(ctx, t, title, |ui| {
            let mut outcome = None;
            let mut cancel_label = "Cancel";
            match &mut dialog {
                Dialog::Name {
                    kind,
                    index,
                    name,
                    key,
                    append,
                    focus,
                } => {
                    let input = TextEdit::singleline(name)
                        .hint_text("Name")
                        .desired_width(f32::INFINITY)
                        .char_limit(TITLE)
                        .show(ui);
                    if std::mem::take(focus) {
                        input.response.request_focus();
                        let mut state = input.state;
                        state.cursor.set_char_range(Some(text::CCursorRange::two(
                            text::CCursor::new(0),
                            text::CCursor::new(name.chars().count()),
                        )));
                        state.clear_undoer();
                        state.store(ctx, input.response.id);
                    }
                    let mut submit =
                        input.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if *kind == Name::Fragment && index.is_none() {
                        let default = self.lib.free_key(name);
                        ui.label(small(
                            t,
                            "Stable key · lowercase letters, numbers and hyphens",
                        ));
                        let key_input =
                            ui.add(TextEdit::singleline(key).hint_text(default).char_limit(KEY));
                        submit |= key_input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        if let Some(doc) = self.lib.documents.get(self.sel.doc) {
                            ui.checkbox(append, format!("Also append to “{}”", doc.title));
                        }
                    }
                    if primary(ui, t, if index.is_some() { "Rename" } else { "Create" }).clicked()
                        || submit
                    {
                        outcome = Some(self.apply_name(*kind, *index, name, key, *append));
                    }
                }
                Dialog::Pick { action, filter } => {
                    pulse_ui::search(ui, filter, "Find by name or key", 410.);
                    let mut query = pulse_ui::TextFilter::new(filter);
                    let mut selected = None;
                    ScrollArea::vertical().max_height(205.).show(ui, |ui| {
                        let mut found = false;
                        for (i, f) in self.lib.fragments.iter().enumerate() {
                            if (*action == Pick::Reference && i == self.sel.fragment)
                                || !(query.matches(&f.title) || query.matches(&f.key))
                            {
                                continue;
                            }
                            found = true;
                            if pulse_ui::item(
                                ui,
                                t,
                                &f.title,
                                &format!("{}  ·  {}", f.key, f.state(self.edition())),
                                false,
                            )
                            .clicked()
                            {
                                selected = Some(f.key.clone());
                            }
                        }
                        if !found {
                            ui.label("No matching fragments. Create one in Fragments.");
                        }
                    });
                    if let Some(key) = selected {
                        outcome = Some(self.apply_pick(ctx, *action, key));
                    }
                }
                Dialog::Remove(action) => {
                    ui.label(self.remove_message(*action));
                    let label = if matches!(action, Remove::Unsaved) {
                        "Exit without saving"
                    } else {
                        "Remove"
                    };
                    if ui.button(RichText::new(label).color(t.danger)).clicked() {
                        outcome = Some(self.remove(*action));
                    }
                }
                Dialog::Import { lib, mode, name } => {
                    ui.label(small(t, "Keys are unique. No original files will change. Review expanded references in Publish."));
                    ScrollArea::vertical().max_height(92.).show(ui, |ui| {
                        for f in &lib.fragments[self.lib.fragments.len()..] {
                            ui.label(format!(
                                "{}   →   {}  ·  {}",
                                f.title,
                                f.key,
                                pulse_ui::bytes(f.shared.len() as u64)
                            ));
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(mode, 0, "Fragments only");
                        ui.selectable_value(mode, 1, "New document");
                        if !self.lib.documents.is_empty() {
                            ui.selectable_value(mode, 2, "Append");
                        }
                    });
                    if *mode == 1 {
                        ui.add(
                            TextEdit::singleline(name)
                                .char_limit(TITLE)
                                .hint_text("Document name"),
                        );
                    } else if *mode == 2 {
                        ui.add(
                            Label::new(format!("To: {}", self.lib.documents[self.sel.doc].title))
                                .truncate(),
                        );
                    }
                    if primary(ui, t, "Import").clicked() {
                        outcome = Some(self.accept_import(lib, *mode, name));
                    }
                }
                Dialog::Restore(lib) => {
                    ui.label(format!(
                        "{} documents  ·  {} fragments  ·  {} editions",
                        lib.documents.len(),
                        lib.fragments.len(),
                        lib.editions.len()
                    ));
                    ui.label("Replace the local library with this copy? Writer first backs up your current work in the local library folder. The selected file won't change.");
                    if ui
                        .add_enabled(self.saving.is_none(), Button::new("Back up and restore"))
                        .clicked()
                    {
                        let (previous, next, path) =
                            (self.lib.clone(), std::mem::take(lib), self.path());
                        self.io = Some(Job::new("Restoring", move || {
                            let backup = storage::replace_local(&path, &previous, &next)?;
                            Ok(FileAction::Restored(next, backup))
                        }));
                        outcome = Some(Ok(()));
                    }
                }
                Dialog::Uses(list) => {
                    cancel_label = "Close";
                    ScrollArea::vertical().max_height(230.).show(ui, |ui| {
                        if list.is_empty() {
                            ui.label("No other fragments or documents reference this key.");
                        }
                        for entry in list {
                            ui.label(entry.as_str());
                        }
                    });
                }
                Dialog::Guide => {
                    cancel_label = "Close";
                    ui.label("1. Create a document and add fragments in reading order. Drop .md files to import copies.");
                    ui.label("2. Reuse any fragment with {{>key}}. Nested links expand in Publish. Write \\{{>key}} for literal text.");
                    ui.label("3. Add an edition. Customize only what changes; an empty variant omits a fragment.");
                    ui.label("4. Check the proof, then export to an unused .md or .html filename.");
                    ui.label(small(t, "Ctrl+1–4  Pages   ·   Ctrl+N  Document   ·   Ctrl+Shift+N  Fragment\nCtrl+K  Insert reference   ·   Ctrl+S  Save   ·   Ctrl+B  Sidebar"));
                    ui.label(small(
                        t,
                        format!("Automatic local saves: {}", self.path().display()),
                    ));
                }
            }
            match outcome {
                Some(Ok(())) => return true,
                Some(Err(e)) => self.form_error = format!("{e:#}"),
                None => {}
            }
            if !self.form_error.is_empty() {
                ui.colored_label(t.danger, &self.form_error);
            }
            ui.button(cancel_label).clicked()
        });
        if !closed {
            self.dialog = Some(dialog);
        } else {
            ctx.request_repaint();
        }
    }
}
