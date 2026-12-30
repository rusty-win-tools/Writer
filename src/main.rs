#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dialogs;
mod library;
mod publish;
mod storage;
#[cfg(test)]
mod tests;
mod views;

use dialogs::{Dialog, Name, Remove};
use library::Library;
use publish::Proof;
use pulse_ui::{
    Shell, eframe,
    egui::{self, *},
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use storage::Job;

fn main() {
    pulse_ui::run("Writer", |_, shell| Writer::new(shell));
}

const DOCUMENTS: usize = 0;
const FRAGMENTS: usize = 1;
const EDITIONS: usize = 2;
const PUBLISH: usize = 3;
const PAGES: &[(&str, &str)] = &[
    ("\u{e8a5}", "Documents"),
    ("\u{e8b7}", "Fragments"),
    ("\u{e8f1}", "Editions"),
    ("\u{e890}", "Publish"),
];

enum FileAction {
    Loaded(Library),
    Imported(Library),
    Opened(Library),
    Restored(Library, Option<PathBuf>),
    Created(PathBuf),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Ticket {
    revision: u64,
    doc: usize,
    edition: Option<usize>,
    ink: Color32,
}

#[derive(Default)]
struct Selection {
    page: usize,
    doc: usize,
    fragment: usize,
    edition: Option<usize>,
    filter: String,
    focus_source: bool,
    preview: usize,
    chunk: usize,
}

struct Writer {
    shell: Shell,
    lib: Library,
    sel: Selection,
    generation: u64,
    revision: u64,
    saved: u64,
    edited: Instant,
    loading: bool,
    closing: bool,
    discard: bool,
    error: Option<String>,
    save_error: Option<String>,
    saving: Option<Job<u64>>,
    io: Option<Job<FileAction>>,
    dialog: Option<Dialog>,
    form_error: String,
    proof: Option<(Ticket, Result<Proof, String>)>,
    checking: Option<(Ticket, Job<Proof>)>,
}

impl Writer {
    fn new(shell: Shell) -> Self {
        let mut writer = Self {
            shell,
            lib: Library::default(),
            sel: Selection::default(),
            generation: 0,
            revision: 0,
            saved: 0,
            edited: Instant::now(),
            loading: true,
            closing: false,
            discard: false,
            error: None,
            save_error: None,
            saving: None,
            io: None,
            dialog: None,
            form_error: String::new(),
            proof: None,
            checking: None,
        };
        writer.load();
        writer
    }

    fn path(&self) -> PathBuf {
        self.shell.dir.join("library.json")
    }

    fn load(&mut self) {
        self.error = None;
        let path = self.path();
        self.io = Some(Job::new("Opening library", move || {
            Ok(FileAction::Loaded(storage::read_local(&path)?))
        }));
    }

    fn edition(&self) -> &str {
        self.sel.edition.map_or("", |i| &self.lib.editions[i])
    }

    fn changed(&mut self) {
        self.revision += 1;
        self.edited = Instant::now();
        self.proof = None;
    }

    fn dirty(&self) -> bool {
        self.saved != self.revision
    }

    fn save(&mut self) {
        if self.saving.is_some() || self.loading || self.io.is_some() {
            return;
        }
        self.save_error = None;
        let (path, lib, rev) = (self.path(), self.lib.clone(), self.revision);
        self.saving = Some(Job::new("Saving library", move || {
            storage::save_local(&path, &lib)?;
            Ok(rev)
        }));
    }

    fn read_files(&mut self, paths: Vec<PathBuf>) {
        if paths.len() == 1 && storage::check_extension(&paths[0], &["writer"]).is_ok() {
            self.io = Some(Job::new("Reading backup", move || {
                Ok(FileAction::Opened(storage::read_library(&paths[0])?))
            }));
        } else {
            let current = self.lib.clone();
            self.io = Some(Job::new("Checking Markdown", move || {
                Ok(FileAction::Imported(storage::import(current, paths)?))
            }));
        }
    }

    fn import(&mut self) {
        if let Some(paths) = rfd::FileDialog::new()
            .set_title("Import copies of Markdown files")
            .add_filter("Markdown", &["md", "markdown"])
            .pick_files()
        {
            self.read_files(paths);
        }
    }

    fn backup(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Back up your library to a new file")
            .add_filter("Writer library", &["writer"])
            .set_file_name("Library.writer")
            .save_file()
        {
            let lib = self.lib.clone();
            self.io = Some(Job::new("Backing up", move || {
                storage::write_new(&path, &["writer"], &storage::encode(&lib)?)?;
                Ok(FileAction::Created(path))
            }));
        }
    }

    fn export(&mut self, name: &str, html: bool, data: String) {
        let (format, extensions): (&str, &'static [&str]) = if html {
            ("HTML", &["html", "htm"])
        } else {
            ("Markdown", &["md", "markdown"])
        };
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Export to a new file • existing files are never replaced")
            .add_filter(format, extensions)
            .set_file_name(format!("{name}.{}", extensions[0]))
            .save_file()
        {
            self.io = Some(Job::new("Exporting", move || {
                storage::write_new(&path, extensions, data.as_bytes())?;
                Ok(FileAction::Created(path))
            }));
        }
    }

    fn poll(&mut self, ctx: &Context) {
        if let Some(result) = self.saving.as_ref().and_then(Job::poll) {
            self.saving = None;
            match result {
                Ok(rev) => self.saved = rev,
                Err(e) => self.save_error = Some(format!("{e:#}")),
            }
        }
        if let Some(result) = self.io.as_ref().and_then(Job::poll) {
            self.io = None;
            match result {
                Err(e) => {
                    self.closing = false;
                    self.error = Some(format!("{e:#}"));
                }
                Ok(FileAction::Loaded(lib)) => {
                    self.lib = lib;
                    self.loading = false;
                }
                Ok(FileAction::Opened(lib)) => self.show(Dialog::Restore(lib)),
                Ok(FileAction::Created(path)) => {
                    self.shell.notice(format!("Created {}", path.display()))
                }
                Ok(FileAction::Imported(lib)) => {
                    let first = &lib.fragments[self.lib.fragments.len()];
                    let name = first.title.clone();
                    self.show(Dialog::Import {
                        lib,
                        name,
                        mode: if self.lib.documents.is_empty() { 1 } else { 0 },
                    });
                }
                Ok(FileAction::Restored(lib, backup)) => {
                    self.lib = lib;
                    self.sel = Selection::default();
                    self.generation += 1;
                    self.changed();
                    self.saved = self.revision;
                    self.save_error = None;
                    self.shell.notice(backup.map_or_else(
                        || "Library restored.".into(),
                        |p| format!("Previous library saved in {}", p.display()),
                    ));
                }
            }
        }
        if let Some((ticket, job)) = &self.checking
            && let Some(result) = job.poll()
        {
            self.proof = Some((*ticket, result.map_err(|e| format!("{e:#}"))));
            self.checking = None;
        }
        if self.saving.is_some() || self.checking.is_some() || self.io.is_some() {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }

    fn autosave(&mut self, ctx: &Context) {
        if self.discard {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested())
            && (self.dirty() || self.io.is_some() || self.saving.is_some())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.closing = true;
        }
        if self.saving.is_some() || self.io.is_some() {
            ctx.request_repaint_after(Duration::from_millis(40));
            return;
        }
        if self.closing {
            if !self.dirty() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            } else if self.save_error.is_some() {
                self.closing = false;
                self.show(Dialog::Remove(Remove::Unsaved));
                ctx.request_repaint();
            } else {
                self.save();
            }
        } else if self.dirty() && self.save_error.is_none() {
            let remaining = Duration::from_millis(700).saturating_sub(self.edited.elapsed());
            if remaining.is_zero() {
                self.save();
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
        if self.saving.is_some() || self.checking.is_some() {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }

    fn show(&mut self, dialog: Dialog) {
        self.dialog = Some(dialog);
        self.form_error.clear();
    }

    fn shortcuts(&mut self, ctx: &Context) {
        let ctrl = |key| ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, key));
        for (page, key) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4]
            .into_iter()
            .enumerate()
        {
            if ctrl(key) {
                self.sel.page = page;
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::N)) {
            self.name(Name::Fragment, None, false);
        } else if ctrl(Key::N) {
            self.name(Name::Document, None, false);
        } else if ctrl(Key::S) {
            self.save();
        } else if ctrl(Key::I) {
            self.import();
        } else if ctrl(Key::P) {
            self.sel.page = PUBLISH;
        } else if ctrl(Key::K) && self.sel.page == FRAGMENTS && self.editable() {
            self.pick(dialogs::Pick::Reference);
        } else {
            let paths = pulse_ui::dropped(ctx);
            if !paths.is_empty() {
                self.read_files(paths);
            }
        }
    }

    fn status(&mut self, ctx: &Context) {
        let t = self.shell.t;
        TopBottomPanel::bottom("status")
            .frame(
                Frame::NONE
                    .inner_margin(Margin::symmetric(18, 8))
                    .fill(t.panel),
            )
            .show(ctx, |ui| {
                ui.add_enabled_ui(self.io.is_none() && !self.closing, |ui| {
                    ui.horizontal(|ui| {
                        if self.save_error.is_some() {
                            if ui
                                .button(RichText::new("Not saved · Details").color(t.danger))
                                .clicked()
                            {
                                self.error.clone_from(&self.save_error);
                            }
                        } else {
                            let message = if self.saving.is_some() {
                                "Saving…"
                            } else if self.dirty() {
                                "Edited"
                            } else {
                                "Local library"
                            };
                            ui.label(pulse_ui::small(t, message))
                                .on_hover_text(self.path().display().to_string());
                        }
                        if ui
                            .button(if self.save_error.is_some() {
                                "Retry"
                            } else {
                                "Save"
                            })
                            .on_hover_text("Save now  (Ctrl+S)")
                            .clicked()
                        {
                            self.save();
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Guide").clicked() {
                                self.show(Dialog::Guide);
                            }
                            if ui.button("Restore…").clicked()
                                && let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Writer library", &["writer"])
                                    .pick_file()
                            {
                                self.read_files(vec![path]);
                            }
                            if ui.button("Back up…").clicked() {
                                self.backup();
                            }
                        });
                    });
                });
            });
    }
}

impl eframe::App for Writer {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll(ctx);
        if !self.loading
            && self.dialog.is_none()
            && self.error.is_none()
            && self.io.is_none()
            && !self.closing
        {
            self.shortcuts(ctx);
        }
        self.shell.nav(
            ctx,
            &mut self.sel.page,
            PAGES,
            "Ctrl+I   Import Markdown\nCtrl+P   Proof edition",
        );
        if !self.loading {
            self.status(ctx);
        }
        let t = self.shell.t;
        pulse_ui::body(t).show(ctx, |ui| {
            if self.loading {
                if let Some(error) = self.error.clone() {
                    ScrollArea::vertical().show(ui, |ui| {
                        pulse_ui::empty(ui, t, "\u{e7ba}", "Library could not be opened", &error);
                        ui.label(format!(
                            "Your data was not replaced. Fix or move {} and try again.",
                            self.path().display()
                        ));
                        if ui.button("Try again").clicked() {
                            self.load();
                        }
                    });
                }
                return;
            }
            ui.add_enabled_ui(self.io.is_none() && !self.closing, |ui| {
                match self.sel.page {
                    DOCUMENTS => self.documents(ui),
                    FRAGMENTS => self.fragments(ui),
                    EDITIONS => self.editions(ui),
                    _ => self.publish(ui),
                }
            });
        });
        if let Some(job) = &self.io {
            Modal::new("working".into()).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(job.label);
                });
            });
        } else if !self.loading {
            self.dialogs(ctx);
        }
        self.autosave(ctx);
        self.shell.finish(ctx);
    }
}
