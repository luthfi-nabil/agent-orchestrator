//! Global reusable PRD template contracts (M26a.1).
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdTemplateEntry {
    pub id: String,
    pub name: String,
    pub section_count: usize,
    /// How many of `section_count` are `###` subsections (M27). Old entries read 0 and are
    /// recounted when the template is opened.
    #[serde(default)]
    pub subsection_count: usize,
    pub sha256: String,
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdTemplateLoaded {
    pub entry: PrdTemplateEntry,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdTemplatePreview {
    pub text: String,
    pub removed_images: usize,
}

use crate::{fsutil, Error, Result};
use pulldown_cmark::{Event, Parser, Tag};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// `(section_count, subsection_count)` of a template text: every heading with level > 0, and how
/// many of those are `###` subsections (level 3, M27.4). `section_count` keeps its old meaning, so
/// the load check of templates saved before M27 still holds.
pub fn count_sections(text: &str) -> (usize, usize) {
    let doc = crate::prd::parse(text);
    let all = doc.sections.iter().filter(|s| s.level > 0).count();
    let sub = doc.sections.iter().filter(|s| s.level == 3).count();
    (all, sub)
}

pub fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn read_text(path: &Path) -> Result<String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| Error::io(path, e))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(invalid("template path is not a regular file"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(invalid("template file is a reparse point"));
        }
    }
    let mut text = String::new();
    fs::File::open(path)
        .map_err(|e| Error::io(path, e))?
        .take(crate::prd::MAX_PRD_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|e| Error::io(path, e))?;
    check_size(&text)?;
    Ok(text)
}

fn check_size(text: &str) -> Result<()> {
    if text.len() as u64 > crate::prd::MAX_PRD_BYTES {
        return Err(Error::Invalid("template exceeds 1 MiB".into()));
    }
    Ok(())
}

pub fn preview(text: &str) -> PrdTemplatePreview {
    let mut images = Vec::new();
    let parser = Parser::new(text);
    let definitions = Parser::new(text);
    let defs = definitions.reference_definitions();
    let mut image_refs = std::collections::HashSet::new();
    let mut link_refs = std::collections::HashSet::new();
    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::Start(Tag::Image { id, .. }) => {
                if !id.is_empty() {
                    image_refs.insert(id.to_lowercase());
                }
                images.push(range);
            }
            Event::Start(Tag::Link { id, .. }) => {
                link_refs.insert(id.to_lowercase());
            }
            _ => {}
        }
    }
    let removed_images = images.len();
    for (label, def) in defs.iter() {
        let label = label.to_lowercase();
        if image_refs.contains(&label) && !link_refs.contains(&label) {
            images.push(def.span.clone());
        }
    }
    images.sort_by_key(|r| r.start);
    let mut clean = String::new();
    let mut cursor = 0;
    for range in images {
        if range.start >= cursor {
            clean.push_str(&text[cursor..range.start]);
            cursor = range.end;
        }
    }
    clean.push_str(&text[cursor..]);
    let doc = crate::prd::parse(&clean);
    let mut result = String::new();
    for sec in doc.sections {
        if sec.level == 1 && sec.title.starts_with("PRD-") {
            for line in sec.raw.split_inclusive('\n').skip(1) {
                let t = line.trim_start();
                let t = t
                    .strip_prefix("- ")
                    .or_else(|| t.strip_prefix("* "))
                    .unwrap_or(t);
                if [
                    "**PRD ID:**",
                    "**Status:**",
                    "**Owner:**",
                    "**Target Milestone:**",
                    "**Created:**",
                    "**Updated:**",
                ]
                .iter()
                .any(|p| t.starts_with(p))
                {
                    continue;
                }
                result.push_str(line);
            }
        } else {
            result.push_str(&sec.raw);
        }
    }
    if doc.has_bom {
        result.insert(0, '\u{feff}');
    }
    PrdTemplatePreview {
        text: result,
        removed_images,
    }
}

#[derive(Serialize, Deserialize)]
struct Index {
    version: u32,
    entries: Vec<PrdTemplateEntry>,
}
impl Default for Index {
    fn default() -> Self {
        Self {
            version: 1,
            entries: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Recovery {
    id: String,
    old_body: Option<String>,
    new_revision: Option<String>,
}

pub struct TemplateStore {
    root: PathBuf,
    _lock: fs::File,
    index: Index,
}

fn valid_id(id: &str) -> bool {
    id.strip_prefix("tpl-")
        .and_then(|s| uuid::Uuid::parse_str(s).ok())
        .is_some_and(|u| format!("tpl-{u}") == id)
}
fn revision(id: &str, name: &str, hash: &str) -> String {
    sha(format!("{id}\0{name}\0{hash}").as_bytes())
}
fn invalid(reason: &str) -> Error {
    Error::Invalid(reason.into())
}

impl TemplateStore {
    pub fn global() -> Result<Self> {
        let appdata =
            std::env::var_os("APPDATA").ok_or_else(|| invalid("APPDATA is unavailable"))?;
        Self::open(
            PathBuf::from(appdata)
                .join("AgentMonitor")
                .join("prd-templates"),
        )
    }
    pub fn open(root: PathBuf) -> Result<Self> {
        fs::create_dir_all(&root).map_err(|e| Error::io(&root, e))?;
        let lock_path = root.join("store.lock");
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|e| Error::io(&lock_path, e))?;
        fs4::FileExt::try_lock(&lock).map_err(|_| invalid("template store busy; retry"))?;
        let index_path = root.join("index.json");
        let index: Index = if index_path.exists() {
            fsutil::read_json(&index_path)?
        } else {
            Index::default()
        };
        if index.version != 1 {
            return Err(invalid("unsupported template index"));
        }
        let mut ids = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for entry in &index.entries {
            if !valid_id(&entry.id)
                || entry.name.trim().is_empty()
                || entry.name.trim() != entry.name
                || !ids.insert(&entry.id)
                || !names.insert(entry.name.to_lowercase())
                || revision(&entry.id, &entry.name, &entry.sha256) != entry.revision
            {
                return Err(invalid("corrupt template index"));
            }
        }
        let mut store = Self {
            root,
            _lock: lock,
            index,
        };
        store.recover()?;
        // Every template is verified here. An entry saved before M27 reads a subsection count of
        // 0: take the real count from the body, in memory only (M27.4, nothing is rewritten).
        let mut counts = Vec::with_capacity(store.index.entries.len());
        for entry in store.entries() {
            counts.push(store.load(&entry.id)?.entry.subsection_count);
        }
        for (entry, count) in store.index.entries.iter_mut().zip(counts) {
            entry.subsection_count = count;
        }
        Ok(store)
    }
    fn body(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.md"))
    }
    fn journal(&self) -> PathBuf {
        self.root.join("recovery.json")
    }
    fn recover(&self) -> Result<()> {
        let journal = self.journal();
        if !journal.exists() {
            return Ok(());
        }
        let rec: Recovery = fsutil::read_json(&journal)?;
        if !valid_id(&rec.id) {
            return Err(invalid("corrupt template recovery"));
        }
        let committed = self
            .index
            .entries
            .iter()
            .find(|e| e.id == rec.id)
            .map(|e| &e.revision)
            == rec.new_revision.as_ref();
        if !committed {
            let path = self.body(&rec.id);
            if let Some(body) = rec.old_body {
                fsutil::atomic_write(&path, body.as_bytes())?;
            } else if path.exists() {
                fs::remove_file(&path).map_err(|e| Error::io(&path, e))?;
            }
        }
        fs::remove_file(&journal).map_err(|e| Error::io(&journal, e))
    }
    pub fn entries(&self) -> &[PrdTemplateEntry] {
        &self.index.entries
    }
    pub fn load(&self, id: &str) -> Result<PrdTemplateLoaded> {
        let mut entry = self
            .index
            .entries
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| Error::NotFound(id.into()))?
            .clone();
        let text = read_text(&self.body(id))?;
        let (section_count, subsection_count) = count_sections(&text);
        if sha(text.as_bytes()) != entry.sha256 || section_count != entry.section_count {
            return Err(invalid("template content hash mismatch"));
        }
        // An entry saved before M27 has no subsection count (reads 0): recount it here. It is
        // not part of the hash or the revision, so nothing fails and nothing is rewritten.
        entry.subsection_count = subsection_count;
        Ok(PrdTemplateLoaded { entry, text })
    }
    pub fn save(
        &mut self,
        id: Option<&str>,
        expected: Option<&str>,
        name: &str,
        text: &str,
    ) -> Result<PrdTemplateEntry> {
        let name = name.trim();
        if name.is_empty()
            || self
                .index
                .entries
                .iter()
                .any(|e| Some(e.id.as_str()) != id && e.name.to_lowercase() == name.to_lowercase())
        {
            return Err(invalid("template name must be nonempty and unique"));
        }
        check_size(text)?;
        let old = id.map(|id| self.load(id)).transpose()?;
        if old.as_ref().map(|t| t.entry.revision.as_str()) != expected {
            return Err(invalid("template revision conflict"));
        }
        let id = id
            .map(str::to_owned)
            .unwrap_or_else(|| format!("tpl-{}", uuid::Uuid::new_v4()));
        let text = preview(text).text;
        let hash = sha(text.as_bytes());
        let (section_count, subsection_count) = count_sections(&text);
        let entry = PrdTemplateEntry {
            revision: revision(&id, name, &hash),
            id: id.clone(),
            name: name.into(),
            section_count,
            subsection_count,
            sha256: hash,
        };
        let mut entries = self.index.entries.clone();
        entries.retain(|e| e.id != id);
        entries.push(entry.clone());
        self.publish(
            &id,
            old.map(|t| t.text),
            Some(&text),
            Some(entry.revision.clone()),
            entries,
        )?;
        Ok(entry)
    }
    pub fn delete(&mut self, id: &str, expected: &str) -> Result<()> {
        let old = self.load(id)?;
        if old.entry.revision != expected {
            return Err(invalid("template revision conflict"));
        }
        let mut entries = self.index.entries.clone();
        entries.retain(|e| e.id != id);
        self.publish(id, Some(old.text), None, None, entries)
    }
    fn publish(
        &mut self,
        id: &str,
        old_body: Option<String>,
        new_body: Option<&str>,
        new_revision: Option<String>,
        entries: Vec<PrdTemplateEntry>,
    ) -> Result<()> {
        fsutil::atomic_write_json(
            &self.journal(),
            &Recovery {
                id: id.into(),
                old_body,
                new_revision,
            },
        )?;
        let path = self.body(id);
        if let Some(body) = new_body {
            fsutil::atomic_write(&path, body.as_bytes())?;
        } else {
            fs::remove_file(&path).map_err(|e| Error::io(&path, e))?;
        }
        let index = Index {
            version: 1,
            entries,
        };
        fsutil::atomic_write_json(&self.root.join("index.json"), &index)?;
        self.index = index;
        self.recover()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_keeps_code_and_removes_image() {
        let text = "## Example\r\n![picture](asset.png) and prose\r\n`![code](asset.png)`\r\n";
        let result = preview(text);
        assert_eq!(result.removed_images, 1);
        assert_eq!(
            result.text,
            "## Example\r\n and prose\r\n`![code](asset.png)`\r\n"
        );
    }
    #[test]
    fn removes_only_image_reference_definitions() {
        let input = "# PRD-1: Title\n- **PRD ID:** PRD-1\n- **Owner:** Alice\n\n## Body\n![one][only] and ![shared][link] [link][link]\n\n[only]: assets/PRD-1/a.png\n[link]: assets/PRD-1/b.png\n";
        let result = preview(input);
        assert_eq!(result.removed_images, 2);
        assert!(!result.text.contains("Alice"));
        assert!(!result.text.contains("[only]:"));
        assert!(result.text.contains("[link]: assets/PRD-1/b.png"));
    }
    #[test]
    fn store_lock_size_and_recovery() {
        let root = crate::testutil::tempdir();
        let mut store = TemplateStore::open(root.clone()).unwrap();
        assert!(TemplateStore::open(root.clone()).is_err());
        let exact = "a".repeat(crate::prd::MAX_PRD_BYTES as usize);
        let entry = store.save(None, None, "Boundary", &exact).unwrap();
        assert!(store.save(None, None, "boundary", "content").is_err());
        assert!(store
            .save(None, None, "Too large", &format!("{exact}a"))
            .is_err());
        let journal = Recovery {
            id: entry.id.clone(),
            old_body: Some(exact.clone()),
            new_revision: Some("uncommitted".into()),
        };
        fsutil::atomic_write_json(&store.journal(), &journal).unwrap();
        fsutil::atomic_write(&store.body(&entry.id), b"interrupted").unwrap();
        drop(store);
        let store = TemplateStore::open(root).unwrap();
        assert_eq!(store.load(&entry.id).unwrap().text, exact);
    }
    #[test]
    fn stale_edit_refused() {
        let root = crate::testutil::tempdir();
        let mut store = TemplateStore::open(root).unwrap();
        let first = store.save(None, None, "Test", "## Test\n").unwrap();
        let second = store
            .save(
                Some(&first.id),
                Some(&first.revision),
                "Renamed",
                "## Test\n",
            )
            .unwrap();
        assert_ne!(first.revision, second.revision);
        assert!(store.delete(&first.id, &first.revision).is_err());
        store.delete(&second.id, &second.revision).unwrap();
    }
}
