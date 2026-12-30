use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const TITLE: usize = 80;
pub const KEY: usize = 48;
pub const SOURCE: usize = 65_536;
pub const TEXT_BUDGET: usize = 4 * 1024 * 1024;
const OUTPUT_LIMIT: usize = 2 * 1024 * 1024;
const DEPTH: usize = 48;
const PARTS: usize = 512;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Library {
    version: u8,
    pub fragments: Vec<Fragment>,
    pub documents: Vec<Document>,
    pub editions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fragment {
    pub key: String,
    pub title: String,
    pub shared: String,
    pub variants: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub title: String,
    pub parts: Vec<String>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: 1,
            fragments: vec![],
            documents: vec![],
            editions: vec![],
        }
    }
}

impl Fragment {
    pub fn source(&self, edition: &str) -> &str {
        self.variants.get(edition).unwrap_or(&self.shared)
    }

    pub fn state(&self, edition: &str) -> &'static str {
        match self.variants.get(edition) {
            None => "Shared",
            Some(s) if s.is_empty() => "Omitted",
            Some(_) => "Variant",
        }
    }
}

pub fn valid_title(title: &str) -> Result<()> {
    ensure!(
        !title.is_empty()
            && title == title.trim()
            && title.chars().count() <= TITLE
            && !title.chars().any(char::is_control),
        "Enter a name of 1–{TITLE} characters, without control characters."
    );
    Ok(())
}

fn valid_key(key: &str) -> bool {
    (1..=KEY).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn slug(name: &str) -> String {
    let mut result = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            result.push(c.to_ascii_lowercase());
        } else if !result.is_empty() && !result.ends_with('-') {
            result.push('-');
        }
        if result.len() == KEY - 6 {
            break;
        }
    }
    if result.ends_with('-') {
        result.pop();
    }
    if result.is_empty() {
        "part".into()
    } else {
        result
    }
}

impl Library {
    pub fn text_bytes(&self) -> usize {
        self.fragments
            .iter()
            .map(|f| f.shared.len() + f.variants.values().map(String::len).sum::<usize>())
            .sum()
    }

    pub fn find(&self, key: &str) -> Option<usize> {
        self.fragments.iter().position(|f| f.key == key)
    }

    pub fn free_key(&self, title: &str) -> String {
        let stem = slug(title);
        let mut key = stem.clone();
        let mut suffix = 2;
        while self.find(&key).is_some() {
            key = format!("{stem}-{suffix}");
            suffix += 1;
        }
        key
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1,
            "Unsupported Writer version {}.",
            self.version
        );
        ensure!(
            self.documents.len() <= 128,
            "Up to 128 documents per library."
        );
        ensure!(
            self.fragments.len() <= 1024,
            "Up to 1,024 fragments per library."
        );
        ensure!(
            self.editions.len() <= 24,
            "Up to 24 named editions per library."
        );
        let mut editions = HashSet::from(["shared".to_owned()]);
        for name in &self.editions {
            valid_title(name)?;
            ensure!(
                editions.insert(name.to_lowercase()),
                "Edition “{name}” already exists."
            );
        }
        let mut keys = HashSet::new();
        for f in &self.fragments {
            valid_title(&f.title)?;
            ensure!(
                valid_key(&f.key),
                "Use 1–{KEY} lowercase letters, digits or hyphens for the key."
            );
            ensure!(keys.insert(&f.key), "Key “{}” already exists.", f.key);
            for name in f.variants.keys() {
                ensure!(
                    self.editions.contains(name),
                    "Unknown edition “{name}” in {}.",
                    f.key
                );
            }
            for text in f.variants.values().chain([&f.shared]) {
                ensure!(
                    text.chars().count() <= SOURCE && !text.contains('\0'),
                    "“{}” must be text without NUL, up to {SOURCE} characters.",
                    f.title
                );
            }
        }
        ensure!(
            self.text_bytes() <= TEXT_BUDGET,
            "Library source text exceeds 4 MiB."
        );
        let mut names = HashSet::new();
        for doc in &self.documents {
            valid_title(&doc.title)?;
            ensure!(
                names.insert(doc.title.to_lowercase()),
                "Document “{}” already exists.",
                doc.title
            );
            ensure!(
                doc.parts.len() <= PARTS,
                "Up to {PARTS} parts per document."
            );
            ensure!(
                doc.parts.iter().all(|k| valid_key(k)),
                "Invalid part key in “{}”.",
                doc.title
            );
        }
        // Broken links are editable draft content, not a reason to discard an entire library.
        Ok(())
    }

    pub fn add_fragment(&mut self, title: String, key: String, shared: String) -> Result<usize> {
        let index = self.fragments.len();
        self.fragments.push(Fragment {
            title,
            key,
            shared,
            variants: BTreeMap::new(),
        });
        if let Err(e) = self.validate() {
            self.fragments.pop();
            return Err(e);
        }
        Ok(index)
    }

    pub fn document(&mut self, index: Option<usize>, name: String) -> Result<usize> {
        valid_title(&name)?;
        ensure!(
            !self.documents.iter().enumerate().any(|(i, d)| {
                Some(i) != index && d.title.to_lowercase() == name.to_lowercase()
            }),
            "There is already a document called “{name}”."
        );
        if let Some(i) = index {
            self.documents[i].title = name;
            Ok(i)
        } else {
            ensure!(
                self.documents.len() < 128,
                "Up to 128 documents per library."
            );
            self.documents.push(Document {
                title: name,
                parts: vec![],
            });
            Ok(self.documents.len() - 1)
        }
    }

    pub fn edition(&mut self, index: Option<usize>, name: String) -> Result<usize> {
        valid_title(&name)?;
        ensure!(
            !name.eq_ignore_ascii_case("shared")
                && !self
                    .editions
                    .iter()
                    .enumerate()
                    .any(|(i, n)| { Some(i) != index && n.to_lowercase() == name.to_lowercase() }),
            "There is already an edition called “{name}”."
        );
        if let Some(i) = index {
            let old = std::mem::replace(&mut self.editions[i], name.clone());
            for f in &mut self.fragments {
                if let Some(text) = f.variants.remove(&old) {
                    f.variants.insert(name.clone(), text);
                }
            }
            Ok(i)
        } else {
            ensure!(
                self.editions.len() < 24,
                "Up to 24 named editions per library."
            );
            self.editions.push(name);
            Ok(self.editions.len() - 1)
        }
    }

    pub fn remove_edition(&mut self, index: usize) {
        let old = self.editions.remove(index);
        for fragment in &mut self.fragments {
            fragment.variants.remove(&old);
        }
    }

    pub fn customize(&mut self, index: usize, name: &str, omit: bool) -> Result<()> {
        ensure!(
            self.editions.iter().any(|n| n == name),
            "Select a named edition."
        );
        let f = &self.fragments[index];
        ensure!(!f.variants.contains_key(name), "Variant already exists.");
        let text = if omit {
            String::new()
        } else {
            f.shared.clone()
        };
        ensure!(
            self.text_bytes() + text.len() <= TEXT_BUDGET,
            "Not enough library space for this variant."
        );
        self.fragments[index].variants.insert(name.into(), text);
        Ok(())
    }

    pub fn append(&mut self, doc: usize, keys: &[String]) -> Result<()> {
        let parts = &mut self.documents[doc].parts;
        ensure!(
            parts.len() + keys.len() <= PARTS,
            "Up to {PARTS} parts per document."
        );
        parts.extend_from_slice(keys);
        Ok(())
    }

    pub fn move_part(&mut self, doc: usize, from: usize, to: usize) -> Result<()> {
        let parts = &mut self.documents[doc].parts;
        ensure!(
            from < parts.len() && to < parts.len(),
            "Part no longer available."
        );
        let key = parts.remove(from);
        parts.insert(to, key);
        Ok(())
    }

    pub fn used_by(&self, key: &str) -> Vec<String> {
        let mut uses = vec![];
        for doc in &self.documents {
            if doc.parts.iter().any(|k| k == key) {
                uses.push(format!("Document: {}", doc.title));
            }
        }
        for f in &self.fragments {
            if f.key == key {
                continue;
            }
            for (name, body) in f
                .variants
                .iter()
                .map(|(n, b)| (n.as_str(), b))
                .chain([("Shared", &f.shared)])
            {
                if tokens(body).any(|t| matches!(t, Token::Link(link) if link == key)) {
                    uses.push(format!("{} · {name}", f.key));
                }
            }
        }
        uses
    }

    pub fn remove_fragment(&mut self, index: usize) -> Result<()> {
        let uses = self.used_by(&self.fragments[index].key);
        if let Some(first) = uses.first() {
            bail!("Still used by {first}. Remove the references first.");
        }
        self.fragments.remove(index);
        Ok(())
    }
}

enum Token<'a> {
    Text(&'a str),
    Link(&'a str),
    Invalid,
}

fn tokens(mut body: &str) -> impl Iterator<Item = Token<'_>> {
    std::iter::from_fn(move || {
        if body.is_empty() {
            return None;
        }
        if let Some(rest) = body.strip_prefix("\\{{>") {
            body = rest;
            return Some(Token::Text("{{>"));
        }
        if let Some(rest) = body.strip_prefix("{{>") {
            let Some((key, tail)) = rest.split_once("}}") else {
                body = "";
                return Some(Token::Invalid);
            };
            body = tail;
            let key = key.trim();
            return Some(if valid_key(key) {
                Token::Link(key)
            } else {
                Token::Invalid
            });
        }
        let mut end = body.find("{{>").unwrap_or(body.len());
        if end < body.len() && body[..end].ends_with('\\') {
            end -= 1;
        }
        let (text, tail) = body.split_at(end);
        body = tail;
        Some(Token::Text(text))
    })
}

struct Assembly<'a> {
    lookup: HashMap<&'a str, &'a Fragment>,
    edition: &'a str,
    stack: Vec<&'a str>,
    remaining: usize,
    output: String,
    separator: bool,
}

impl<'a> Assembly<'a> {
    fn push(&mut self, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        ensure!(
            self.output.len() + text.len() + 2 * usize::from(self.separator) <= OUTPUT_LIMIT,
            "Assembly exceeds 2 MiB. Split the document."
        );
        if std::mem::take(&mut self.separator) {
            self.output.push_str("\n\n");
        }
        self.output.push_str(text);
        Ok(())
    }

    fn expand(&mut self, key: &'a str) -> Result<()> {
        ensure!(
            self.remaining > 0,
            "Too many references. Split the document."
        );
        self.remaining -= 1;
        let cycle = self.stack.contains(&key);
        self.stack.push(key);
        ensure!(!cycle, "Reference cycle: {}", self.stack.join(" → "));
        ensure!(
            self.stack.len() <= DEPTH,
            "More than {DEPTH} nested references: {}",
            self.stack.join(" → ")
        );
        let Some(&part) = self.lookup.get(key) else {
            bail!("Missing fragment: {}", self.stack.join(" → "));
        };
        for token in tokens(part.source(self.edition)) {
            match token {
                Token::Link(link) => self.expand(link)?,
                Token::Text(text) => self.push(text)?,
                Token::Invalid => bail!(
                    "Malformed reference in {}. Use {{{{>key}}}}.",
                    self.stack.join(" → ")
                ),
            }
        }
        self.stack.pop();
        Ok(())
    }
}

impl Library {
    pub fn assemble(&self, doc: usize, edition: &str) -> Result<String> {
        ensure!(
            edition.is_empty() || self.editions.iter().any(|name| name == edition),
            "Unknown edition."
        );
        let mut assembly = Assembly {
            lookup: self.fragments.iter().map(|f| (f.key.as_str(), f)).collect(),
            edition,
            stack: vec![],
            remaining: 8192,
            output: String::new(),
            separator: false,
        };
        let document = self
            .documents
            .get(doc)
            .ok_or_else(|| anyhow::anyhow!("Choose a document."))?;
        for key in &document.parts {
            assembly.separator = !assembly.output.is_empty();
            assembly.expand(key)?;
        }
        ensure!(
            !assembly.output.is_empty(),
            "Nothing to publish. Add a nonempty part to this edition."
        );
        Ok(assembly.output)
    }
}
