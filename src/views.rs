use crate::{
    DOCUMENTS, FRAGMENTS, PUBLISH, Ticket, Writer,
    dialogs::{Dialog, Name, Pick, Remove},
    library::{SOURCE, TEXT_BUDGET, slug},
    publish,
    storage::Job,
};
use pulse_ui::{
    Palette, badge, bold, card, egui::*, empty, glyph_button, header, item, primary, section, small,
};

enum PartAction {
    Edit(usize),
    Shift(usize, usize),
    Replace(usize),
    Remove(usize),
}

impl Writer {
    fn edition_menu(&mut self, ui: &mut Ui, width: f32) {
        let name = if self.sel.edition.is_none() {
            "Shared"
        } else {
            self.edition()
        };
        let selected = ComboBox::from_id_salt("edition")
            .width(width)
            .selected_text(name)
            .truncate();
        selected
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.sel.edition, None, "Shared");
                for (i, edition) in self.lib.editions.iter().enumerate() {
                    ui.selectable_value(&mut self.sel.edition, Some(i), edition);
                }
            })
            .response
            .on_hover_text("Edition for editing and publishing");
    }

    fn selectors(&mut self, ui: &mut Ui, edit: bool) {
        let t = self.shell.t;
        ui.horizontal(|ui| {
            ui.label(small(t, "Document"));
            let reserve = if edit { 380. } else { 292. };
            ComboBox::from_id_salt("document")
                .width((ui.available_width() - reserve).max(128.))
                .selected_text(&self.lib.documents[self.sel.doc].title)
                .truncate()
                .show_ui(ui, |ui| {
                    for (i, doc) in self.lib.documents.iter().enumerate() {
                        ui.selectable_value(&mut self.sel.doc, i, &doc.title);
                    }
                });
            if edit {
                if glyph_button(ui, "\u{e70f}", "Rename document").clicked() {
                    self.name(Name::Document, Some(self.sel.doc), false);
                }
                if glyph_button(ui, "\u{e74d}", "Delete document").clicked() {
                    self.show(Dialog::Remove(Remove::Document));
                }
            }
            ui.label(small(t, "Edition"));
            self.edition_menu(ui, (ui.available_width() - 8.).max(120.));
        });
    }

    pub fn documents(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        header(ui, "Documents", |ui| {
            if primary(ui, t, "+ Document")
                .on_hover_text("New document  (Ctrl+N)")
                .clicked()
            {
                self.name(Name::Document, None, false);
            }
            if ui.button("Import Markdown…").clicked() {
                self.import();
            }
        });
        if self.lib.documents.is_empty() {
            ScrollArea::vertical().show(ui, |ui| {
                empty(
                    ui,
                    t,
                    "\u{e8a5}",
                    "Assemble a document from reusable parts",
                    "Start a document and add fragments, or drop Markdown files here to import copies.",
                );
                ui.columns(2, |cols| {
                    pulse_ui::panel(&mut cols[0], t, |ui| {
                        ui.label(section("Write once"));
                        ui.label(small(t, "Reuse an introduction or sign-off. Edit it once to update every reference."));
                        let label = format!("Fragments  ·  {}", self.lib.fragments.len());
                        if ui.button(label).clicked() {
                            self.sel.page = FRAGMENTS;
                        }
                    });
                    pulse_ui::panel(&mut cols[1], t, |ui| {
                        ui.label(section("Vary by audience"));
                        ui.label(small(t, "Use shared text by default. Change or omit individual passages in a named edition."));
                        if ui.button("Create edition").clicked() {
                            self.name(Name::Edition, None, false);
                        }
                    });
                });
            });
            return;
        }
        self.selectors(ui, true);
        ui.horizontal_wrapped(|ui| {
            badge(
                ui,
                t,
                &format!("{} parts", self.lib.documents[self.sel.doc].parts.len()),
            );
            if primary(ui, t, "Write part").clicked() {
                self.name(Name::Fragment, None, true);
            }
            if ui
                .add_enabled(!self.lib.fragments.is_empty(), Button::new("Add existing…"))
                .clicked()
            {
                self.pick(Pick::Append);
            }
            if ui
                .button("Proof & export")
                .on_hover_text("Ctrl+P")
                .clicked()
            {
                self.sel.page = PUBLISH;
            }
        });
        let doc = &self.lib.documents[self.sel.doc];
        if doc.parts.is_empty() {
            empty(
                ui,
                t,
                "\u{e8a5}",
                "No parts yet",
                "Write a new part or add an existing fragment. Parts assemble from top to bottom with a blank line between them.",
            );
            return;
        }
        ui.label(small(
            t,
            "Reading order   ·   Open a part to edit its source, or replace the reference here.",
        ));
        let mut action = None;
        ScrollArea::vertical()
            .id_salt(("recipe", self.sel.doc))
            .show(ui, |ui| {
                for (i, key) in doc.parts.iter().enumerate() {
                    let fragment = self.lib.find(key);
                    let (title, detail) = if let Some(index) = fragment {
                        let f = &self.lib.fragments[index];
                        (
                            format!("{:02}    {}", i + 1, f.title),
                            format!("{}   ·   {}", f.key, f.state(self.edition())),
                        )
                    } else {
                        (
                            format!("{:02}    Missing: {}", i + 1, key),
                            "Choose a replacement fragment".into(),
                        )
                    };
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if glyph_button(ui, "\u{e711}", "Remove this part").clicked() {
                                action = Some(PartAction::Remove(i));
                            }
                            if glyph_button(ui, "\u{e8ab}", "Replace reference").clicked() {
                                action = Some(PartAction::Replace(i));
                            }
                            if ui
                                .add_enabled_ui(i + 1 < doc.parts.len(), |ui| {
                                    glyph_button(ui, "\u{e74b}", "Move down")
                                })
                                .inner
                                .clicked()
                            {
                                action = Some(PartAction::Shift(i, i + 1));
                            }
                            if ui
                                .add_enabled_ui(i > 0, |ui| glyph_button(ui, "\u{e74a}", "Move up"))
                                .inner
                                .clicked()
                            {
                                action = Some(PartAction::Shift(i, i - 1));
                            }
                            if item(ui, t, &title, &detail, false)
                                .on_hover_text(&title)
                                .clicked()
                            {
                                action =
                                    Some(fragment.map_or(PartAction::Replace(i), PartAction::Edit));
                            }
                        });
                    });
                }
            });
        match action {
            Some(PartAction::Edit(i)) => self.edit(i),
            Some(PartAction::Shift(a, b)) => match self.lib.move_part(self.sel.doc, a, b) {
                Ok(()) => self.changed(),
                Err(e) => self.error = Some(e.to_string()),
            },
            Some(PartAction::Replace(i)) => self.pick(Pick::Replace(i)),
            Some(PartAction::Remove(i)) => self.show(Dialog::Remove(Remove::Part(i))),
            None => {}
        }
    }

    fn edit(&mut self, index: usize) {
        self.sel.fragment = index;
        self.sel.page = FRAGMENTS;
        self.sel.filter.clear();
    }

    pub fn editions(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        header(ui, "Editions", |ui| {
            if primary(ui, t, "+ Edition").clicked() {
                self.name(Name::Edition, None, false);
            }
            if ui.button("View proof").clicked() {
                self.sel.page = PUBLISH;
            }
        });
        ui.horizontal(|ui| {
            self.edition_menu(ui, (ui.available_width() * 0.44).min(356.));
            if self.sel.edition.is_some() {
                if ui.button("Rename").clicked() {
                    self.name(Name::Edition, self.sel.edition, false);
                }
                if ui.button("Delete…").clicked() {
                    self.show(Dialog::Remove(Remove::Edition));
                }
            }
        });
        if self.sel.edition.is_none() {
            ui.label(small(t, "Shared is the source for every edition. Create an edition to vary passages without duplicating documents."));
        } else {
            let variants = self
                .lib
                .fragments
                .iter()
                .filter(|f| f.variants.contains_key(self.edition()))
                .count();
            ui.horizontal_wrapped(|ui| {
                badge(ui, t, &format!("{variants} variants"));
                ui.label(small(
                    t,
                    "Choose a fragment to customize, omit or return to shared text.",
                ));
            });
        }
        if self.lib.fragments.is_empty() {
            empty(
                ui,
                t,
                "\u{e8f1}",
                "Add some shared text",
                "Write a fragment before customizing this edition.",
            );
            if ui.button("New fragment").clicked() {
                self.name(Name::Fragment, None, false);
            }
            return;
        }
        let mut edit = None;
        ScrollArea::vertical()
            .id_salt("edition-overview")
            .show(ui, |ui| {
                for (i, f) in self.lib.fragments.iter().enumerate() {
                    let edition = self.edition();
                    let info = format!(
                        "{}  ·  {}",
                        f.key,
                        pulse_ui::bytes(f.source(edition).len() as u64)
                    );
                    let cells = [
                        (&*f.title, 0.42, Align::Min),
                        (&*info, 0.37, Align::Min),
                        (f.state(edition), 0.21, Align::Max),
                    ];
                    if pulse_ui::row(ui, t, &cells, false, f.variants.contains_key(edition))
                        .on_hover_text(&info)
                        .clicked()
                    {
                        edit = Some(i);
                    }
                }
            });
        if let Some(i) = edit {
            self.edit(i);
        }
    }

    pub fn fragments(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        header(ui, "Fragments", |ui| {
            if primary(ui, t, "+ Fragment")
                .on_hover_text("New fragment  (Ctrl+Shift+N)")
                .clicked()
            {
                self.name(Name::Fragment, None, false);
            }
            if ui.button("Import…").clicked() {
                self.import();
            }
            self.edition_menu(ui, 158.);
            ui.label(small(t, "Edition"));
        });
        if self.lib.fragments.is_empty() {
            empty(
                ui,
                t,
                "\u{e8b7}",
                "Your Markdown library",
                "Create a fragment or drop a .md file. Each fragment gets a permanent key you can reuse in other passages.",
            );
            return;
        }
        let width = (ui.available_width() * 0.28).clamp(174., 270.);
        SidePanel::left("sources")
            .exact_width(width)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.inner_margin(Margin {
                right: 10,
                ..Default::default()
            }))
            .show_inside(ui, |ui| {
                pulse_ui::search(
                    ui,
                    &mut self.sel.filter,
                    "Find · Ctrl+F",
                    ui.available_width() - 22.,
                );
                let mut query = pulse_ui::TextFilter::new(&self.sel.filter);
                ScrollArea::vertical()
                    .id_salt("source-list")
                    .show(ui, |ui| {
                        let mut found = false;
                        for (i, f) in self.lib.fragments.iter().enumerate() {
                            if !query.matches(&f.title) && !query.matches(&f.key) {
                                continue;
                            }
                            found = true;
                            if item(ui, t, &f.title, &f.key, self.sel.fragment == i)
                                .on_hover_text(&f.title)
                                .clicked()
                            {
                                self.sel.fragment = i;
                            }
                        }
                        if !found {
                            ui.label(small(t, "No matching keys."));
                        }
                    });
            });
        CentralPanel::default()
            .frame(Frame::NONE)
            .show_inside(ui, |ui| self.editor(ui));
    }

    pub fn editor_id(&self) -> Id {
        Id::new((
            "source",
            self.generation,
            &self.lib.fragments[self.sel.fragment].key,
            self.edition(),
        ))
    }

    pub fn editable(&self) -> bool {
        self.lib
            .fragments
            .get(self.sel.fragment)
            .is_some_and(|f| self.sel.edition.is_none() || f.variants.contains_key(self.edition()))
    }

    pub fn source_mut(&mut self) -> &mut String {
        let f = &mut self.lib.fragments[self.sel.fragment];
        match self.sel.edition {
            Some(i) => f
                .variants
                .get_mut(&self.lib.editions[i])
                .expect("Editable variant"),
            None => &mut f.shared,
        }
    }

    fn editor(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        let index = self.sel.fragment;
        let key = self.lib.fragments[index].key.clone();
        let edition = self.edition().to_owned();
        let state = self.lib.fragments[index].state(&edition);
        ui.horizontal(|ui| {
            if glyph_button(ui, "\u{e74d}", "Delete fragment").clicked() {
                self.show(Dialog::Remove(Remove::Fragment));
            }
            if glyph_button(ui, "\u{e70f}", "Rename without changing its key").clicked() {
                self.name(Name::Fragment, Some(index), false);
            }
            let name = &self.lib.fragments[index].title;
            ui.add(Label::new(section(name)).truncate())
                .on_hover_text(name);
        });
        ui.horizontal_wrapped(|ui| {
            badge(ui, t, state);
            let key_label = if key.len() > 25 {
                format!("{}…", &key[..24])
            } else {
                key.clone()
            };
            if ui
                .link(key_label)
                .on_hover_text(format!("Copy {{{{>{key}}}}}"))
                .clicked()
            {
                ui.ctx().copy_text(format!("{{{{>{key}}}}}"));
                self.shell.notice("Reference copied.");
            }
            if ui.small_button("Uses").clicked() {
                self.show(Dialog::Uses(self.lib.used_by(&key)));
            }
            if ui
                .small_button("Save source…")
                .on_hover_text("Export the current fragment with unexpanded keys")
                .clicked()
            {
                self.export(
                    &key,
                    false,
                    self.lib.fragments[index].source(&edition).to_owned(),
                );
            }
        });
        if !self.editable() {
            ui.horizontal_wrapped(|ui| {
                for (label, omit) in [("Customize", false), ("Omit", true)] {
                    if ui.button(label).clicked() {
                        match self.lib.customize(index, &edition, omit) {
                            Ok(()) => {
                                self.changed();
                                self.sel.focus_source = true;
                            }
                            Err(e) => self.error = Some(e.to_string()),
                        }
                    }
                }
                if ui.button("Edit shared").clicked() {
                    self.sel.edition = None;
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Insert link…")
                    .on_hover_text("Insert a fragment reference  (Ctrl+K)")
                    .clicked()
                {
                    self.pick(Pick::Reference);
                }
                if self.sel.edition.is_some()
                    && ui
                        .button("Revert…")
                        .on_hover_text("Remove this variant and use shared text")
                        .clicked()
                {
                    self.show(Dialog::Remove(Remove::Variant));
                }
                if let Some(doc) = self.lib.documents.get(self.sel.doc)
                    && ui
                        .button("Append")
                        .on_hover_text(format!("Add to {}", doc.title))
                        .clicked()
                {
                    match self.lib.append(self.sel.doc, std::slice::from_ref(&key)) {
                        Ok(()) => {
                            self.changed();
                            self.shell.notice("Appended to the current document.");
                        }
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
            });
        }
        let editable = self.editable();
        let id = self.editor_id();
        let height = (ui.available_height() - 14.).max(80.);
        ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if editable {
                    let focus = std::mem::take(&mut self.sel.focus_source);
                    let before = self.source_mut().clone();
                    let output = TextEdit::multiline(self.source_mut())
                        .id(id)
                        .font(TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .min_size(vec2(0., height))
                        .char_limit(SOURCE)
                        .hint_text("Write Markdown here. Use {{>key}} to insert a fragment.")
                        .show(ui);
                    if focus {
                        output.response.request_focus();
                    }
                    if output.response.changed() {
                        if self.source_mut().contains('\0') || self.lib.text_bytes() > TEXT_BUDGET {
                            *self.source_mut() = before;
                            self.error = Some(
                                "Use text without NUL characters. The library can hold 4 MiB."
                                    .into(),
                            );
                        } else {
                            self.changed();
                            if self.source_mut().chars().count() == SOURCE {
                                self.shell.notice("Fragment character limit reached.");
                            }
                        }
                    }
                } else {
                    ui.label(small(
                        t,
                        "Inherits Shared · Customize to edit only this edition.",
                    ));
                    ui.add(
                        Label::new(RichText::new(&self.lib.fragments[index].shared).monospace())
                            .selectable(true)
                            .wrap(),
                    );
                }
            });
    }

    pub fn publish(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        header(ui, "Publish", |ui| {
            if ui.button("Edit order").clicked() {
                self.sel.page = DOCUMENTS;
            }
        });
        if self.lib.documents.is_empty() {
            empty(
                ui,
                t,
                "\u{e890}",
                "Choose what to publish",
                "Create a document and add some fragments first.",
            );
            if primary(ui, t, "+ Document").clicked() {
                self.name(Name::Document, None, false);
            }
            return;
        }
        self.selectors(ui, false);
        let ticket = Ticket {
            revision: self.revision,
            doc: self.sel.doc,
            edition: self.sel.edition,
            ink: t.ink,
        };
        let Some((_, result)) = self.proof.as_ref().filter(|(key, _)| *key == ticket) else {
            if self.checking.is_none() {
                let (lib, edition) = (self.lib.clone(), self.edition().to_owned());
                self.sel.chunk = 0;
                self.checking = Some((
                    ticket,
                    Job::new("Proof", move || {
                        publish::build(&lib, ticket.doc, &edition, t)
                    }),
                ));
            }
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Expanding references and checking this edition…");
            });
            return;
        };
        let proof = match result {
            Ok(proof) => proof,
            Err(error) => {
                ScrollArea::vertical().show(ui, |ui| {
                    empty(ui, t, "\u{e7ba}", "Resolve this before publishing", error);
                    ui.horizontal(|ui| {
                        if ui.button("Check parts").clicked() {
                            self.sel.page = DOCUMENTS;
                        }
                        if ui.button("Edit fragments").clicked() {
                            self.sel.page = FRAGMENTS;
                        }
                    });
                });
                return;
            }
        };
        let mut export = None;
        ui.horizontal_wrapped(|ui| {
            badge(ui, t, &format!("{} words", proof.words));
            if primary(ui, t, "Export .md…").clicked() {
                export = Some((false, proof.markdown.clone()));
            }
            if let Ok(html) = &proof.html
                && ui.button("Export .html…").clicked()
            {
                export = Some((true, html.clone()));
            }
            if ui.button("Copy Markdown").clicked() {
                ui.ctx().copy_text(proof.markdown.clone());
                self.shell.notice("Assembled Markdown copied.");
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (i, label) in ["Read", "Markdown", "HTML source"].into_iter().enumerate() {
                if ui
                    .selectable_value(&mut self.sel.preview, i, label)
                    .changed()
                {
                    self.sel.chunk = 0;
                }
            }
            ui.label(small(t, "New files only · no overwrites"));
        });
        if let Err(e) = &proof.html {
            ui.colored_label(t.warning, e);
        }
        if self.sel.preview == 0 {
            ScrollArea::vertical().id_salt(("reading",self.sel.doc,self.sel.edition)).show(ui, |ui| {
                card(t).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    for line in &proof.reading {
                        ui.add(Label::new(line.clone()).wrap().selectable(true));
                    }
                    if proof.abbreviated { ui.colored_label(t.warning, "Reading sample ends here. Inspect the full Markdown before exporting."); }
                });
            });
        } else if self.sel.preview == 1 {
            source_pages(ui, t, &proof.markdown, &mut self.sel.chunk);
        } else if let Ok(html) = &proof.html {
            source_pages(ui, t, html, &mut self.sel.chunk);
        }
        if let Some((html, data)) = export {
            let mut name = slug(&self.lib.documents[self.sel.doc].title);
            if self.sel.edition.is_some() {
                name.push_str(&format!("-{}", slug(self.edition())));
            }
            self.export(&name, html, data);
        }
    }
}

fn source_pages(ui: &mut Ui, t: Palette, text: &str, page: &mut usize) {
    const PAGE: usize = 16_384;
    let count = text.len().div_ceil(PAGE).max(1);
    *page = (*page).min(count - 1);
    if count > 1 {
        ui.horizontal(|ui| {
            if ui.add_enabled(*page > 0, Button::new("Previous")).clicked() {
                *page -= 1;
            }
            ui.label(
                RichText::new(format!("{} / {count}", *page + 1))
                    .font(bold(14.))
                    .color(t.sub),
            );
            if ui
                .add_enabled(*page + 1 < count, Button::new("Next"))
                .clicked()
            {
                *page += 1;
            }
        });
    }
    let start = text.floor_char_boundary(*page * PAGE);
    let end = text.floor_char_boundary(((*page + 1) * PAGE).min(text.len()));
    ScrollArea::vertical()
        .id_salt(("raw", *page))
        .show(ui, |ui| {
            ui.add(
                Label::new(RichText::new(&text[start..end]).monospace())
                    .wrap()
                    .selectable(true),
            );
        });
}
