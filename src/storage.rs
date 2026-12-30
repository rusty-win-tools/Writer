use crate::library::{Library, SOURCE, TITLE};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_FILE: usize = 64 * 1024 * 1024;

pub struct Job<T> {
    pub label: &'static str,
    reply: Receiver<Result<T>>,
}

impl<T: Send + 'static> Job<T> {
    pub fn new(label: &'static str, run: impl FnOnce() -> Result<T> + Send + 'static) -> Self {
        let (send, reply) = mpsc::channel();
        let worker = send.clone();
        if let Err(e) = thread::Builder::new().name(label.into()).spawn(move || {
            let _ = worker.send(run());
        }) {
            let _ = send.send(Err(e.into()));
        }
        Self { label, reply }
    }

    pub fn poll(&self) -> Option<Result<T>> {
        match self.reply.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err(anyhow::anyhow!("Worker stopped unexpectedly.")))
            }
        }
    }
}

pub fn check_extension(path: &Path, allowed: &[&str]) -> Result<()> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    ensure!(
        allowed.iter().any(|e| e.eq_ignore_ascii_case(ext))
            && path
                .file_name()
                .is_some_and(|n| !n.to_string_lossy().contains(':')),
        "Choose a .{} file.",
        allowed.join(" or .")
    );
    Ok(())
}

fn read_text(path: &Path, limit: usize) -> Result<String> {
    let file = File::open(path)?;
    ensure!(file.metadata()?.is_file(), "Choose a regular file.");
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= limit,
        "File exceeds {}.",
        pulse_ui::bytes(limit as u64)
    );
    let mut text = String::from_utf8(bytes).context("Expected UTF-8 text")?;
    if text.starts_with('\u{feff}') {
        text.remove(0);
    }
    Ok(text)
}

pub fn read_library(path: &Path) -> Result<Library> {
    let data = read_text(path, MAX_FILE)?;
    let library: Library = serde_json::from_str(&data).context("Invalid Writer library")?;
    library.validate()?;
    Ok(library)
}

pub fn read_local(path: &Path) -> Result<Library> {
    if path.try_exists()? {
        read_library(path)
    } else {
        Ok(Library::default())
    }
}

pub fn encode(library: &Library) -> Result<Vec<u8>> {
    library.validate()?;
    let bytes = serde_json::to_vec_pretty(library)?;
    ensure!(
        bytes.len() <= MAX_FILE,
        "This library is too large to reopen."
    );
    Ok(bytes)
}

pub fn save_local(path: &Path, library: &Library) -> Result<()> {
    pulse_ui::save(path, encode(library)?)
        .with_context(|| format!("Cannot save {}", path.display()))
}

pub fn write_new(path: &Path, extensions: &[&str], data: &[u8]) -> Result<()> {
    check_extension(path, extensions)?;
    let mut file = File::create_new(path).with_context(|| {
        format!(
            "Choose a new, unused filename. Cannot create {}",
            path.display()
        )
    })?;
    if let Err(e) = file.write_all(data).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(e).context("Could not finish writing the file");
    }
    Ok(())
}

pub fn replace_local(path: &Path, previous: &Library, next: &Library) -> Result<Option<PathBuf>> {
    let backup = if previous != &Library::default() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let target = path.with_file_name(format!("Previous-{stamp}.writer"));
        write_new(&target, &["writer"], &encode(previous)?)?;
        Some(target)
    } else {
        None
    };
    save_local(path, next)?;
    Ok(backup)
}

pub fn import(mut library: Library, paths: Vec<PathBuf>) -> Result<Library> {
    ensure!(
        (1..=64).contains(&paths.len()),
        "Choose between 1 and 64 Markdown files."
    );
    for path in paths {
        check_extension(&path, &["md", "markdown"])?;
        let shared = read_text(&path, 4 * SOURCE + 3)
            .with_context(|| format!("Cannot import {}", path.display()))?;
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let title: String = stem.trim().chars().take(TITLE).collect();
        let title = title.trim().to_owned();
        let key = library.free_key(&title);
        library.add_fragment(title, key, shared)?;
    }
    Ok(library)
}
