//! M26a.3 managed PRD image inventory and bounded decoding.
use crate::{api::*, floor::Floor};
use am_core::{
    fsutil,
    prd::{normalize_prd_id, PrdIndex},
    prd_asset::{MAX_ASSET_BYTES, MAX_PRD_ASSET_BYTES},
    prd_template::{read_text, sha},
};
use image::{DynamicImage, ImageFormat, ImageReader};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

#[derive(serde::Serialize, serde::Deserialize)]
struct DuplicateRecovery {
    id: String,
    keys: Vec<String>,
}

type Outcome<T> = Result<T, String>;
pub(crate) enum AssetJob {
    Import {
        request_id: u64,
        id: String,
        prepared: Vec<(PathBuf, Vec<u8>)>,
        errors: Vec<PrdAssetError>,
    },
    Read {
        size: PrdAssetSize,
        request_id: u64,
        id: String,
        result: Outcome<PrdEvent>,
    },
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn safe_metadata(path: &Path) -> Outcome<fs::Metadata> {
    let meta = fs::symlink_metadata(path).map_err(err)?;
    if meta.file_type().is_symlink() {
        return Err("symbolic links are refused".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("reparse points are refused".into());
        }
    }
    Ok(meta)
}
/// Hold ancestor handles without delete sharing on Windows so directories cannot be
/// replaced with junctions between validation and file access.
fn directory(path: &Path, create: bool) -> Outcome<Vec<fs::File>> {
    let mut guards = if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            directory(parent, false)?
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    if create && !path.exists() {
        fs::create_dir(path).map_err(err)?;
    }
    if !safe_metadata(path)?.is_dir() {
        return Err("asset directory is invalid".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        let handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .custom_flags(0x02000000 | 0x00200000)
            .open(path)
            .map_err(err)?;
        let actual = handle.metadata().map_err(err)?;
        if !actual.is_dir() || actual.file_attributes() & 0x400 != 0 {
            return Err("linked directory is refused".into());
        }
        guards.push(handle);
    }
    Ok(guards)
}
fn read_bounded(path: &Path, max: u64) -> Outcome<Vec<u8>> {
    let _guards = directory(path.parent().ok_or("file has no parent")?, false)?;
    let meta = safe_metadata(path)?;
    if !meta.is_file() || meta.len() > max {
        return Err("invalid file or size limit exceeded".into());
    }
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000).share_mode(1);
    }
    let file = opts.open(path).map_err(err)?;
    let actual = file.metadata().map_err(err)?;
    if !actual.is_file() || actual.len() != meta.len() {
        return Err("file changed during read".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if actual.file_attributes() & 0x400 != 0
            || unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
            || info.nNumberOfLinks != 1
        {
            return Err("linked files are refused".into());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if actual.nlink() != 1 || actual.ino() != meta.ino() || actual.dev() != meta.dev() {
            return Err("linked or replaced file".into());
        }
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).map_err(err)?;
    if bytes.len() as u64 != actual.len() || bytes.len() as u64 > max {
        return Err("file changed or exceeds limit".into());
    }
    Ok(bytes)
}
fn key_valid(key: &str) -> bool {
    let Some((stem, ext)) = key.rsplit_once('.') else {
        return false;
    };
    stem.strip_prefix("img-")
        .and_then(|s| uuid::Uuid::parse_str(s).ok())
        .is_some_and(|u| format!("img-{u}") == stem)
        && matches!(ext, "png" | "jpg" | "webp" | "gif")
}
fn decode(bytes: &[u8], ext: &str) -> Outcome<DynamicImage> {
    let expected = match ext.to_ascii_lowercase().as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        "gif" => ImageFormat::Gif,
        _ => return Err("unsupported image extension".into()),
    };
    if image::guess_format(bytes).map_err(err)? != expected {
        return Err("image format does not match extension".into());
    }
    let reader = ImageReader::with_format(Cursor::new(bytes), expected);
    let (w, h) = reader.into_dimensions().map_err(err)?;
    if w > 8192 || h > 8192 || u64::from(w) * u64::from(h) > 16_000_000 {
        return Err("image dimensions exceed limit".into());
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), expected);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(err)
}

impl Floor {
    pub(crate) fn prd_prompt_assets(&self, id: &str) -> Option<PathBuf> {
        self.asset_inventory(id)
            .ok()
            .filter(|inventory| !inventory.assets.is_empty())
            .map(|_| self.layout.prd_asset_dir(id))
    }
    fn asset_inventory(&self, id: &str) -> Outcome<PrdAssetInventory> {
        if normalize_prd_id(id).as_deref() != Some(id) {
            return Err("invalid PRD ID".into());
        }
        let index = PrdIndex::load(&self.layout).map_err(err)?;
        let meta = index.find(id).ok_or("PRD not found")?;
        let path = self.layout.prd_asset_dir(id);
        let mut assets: Vec<PrdAsset> = Vec::new();
        if path.exists() {
            let _guards = directory(&path, false)?;
            let manifest = self.layout.prd_asset_manifest(id);
            if manifest.exists() {
                assets =
                    serde_json::from_slice(&read_bounded(&manifest, 1_048_576)?).map_err(err)?;
            }
            let mut keys = std::collections::HashSet::new();
            let mut total = 0u64;
            for asset in &assets {
                if !key_valid(&asset.key) || !keys.insert(&asset.key) {
                    return Err("invalid asset manifest".into());
                }
                let bytes = read_bounded(&path.join(&asset.key), MAX_ASSET_BYTES)?;
                if sha(&bytes) != asset.sha256 || bytes.len() as u64 != asset.bytes {
                    return Err("asset bytes changed".into());
                }
                total += asset.bytes;
                if total > MAX_PRD_ASSET_BYTES {
                    return Err("asset inventory exceeds limit".into());
                }
            }
            for entry in fs::read_dir(&path).map_err(err)? {
                let entry = entry.map_err(err)?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if name != "manifest.json" && !keys.iter().any(|k| k.as_str() == name) {
                    return Err("unexpected file in asset directory".into());
                }
            }
        }
        let revision = sha(&serde_json::to_vec(&assets).map_err(err)?);
        let hash = sha(read_text(&self.layout.prd_file(id))
            .map_err(err)?
            .as_bytes());
        let prd_revision = sha(&serde_json::to_vec(&(meta, &hash, &revision)).map_err(err)?);
        Ok(PrdAssetInventory {
            id: id.into(),
            revision,
            prd_revision,
            assets,
        })
    }
    fn asset_reply(
        &self,
        request_id: u64,
        id: &str,
        result: Outcome<PrdAssetInventory>,
        errors: Vec<PrdAssetError>,
    ) {
        match result {
            Ok(inventory) => self.emit(EngineEvent::Prd(PrdEvent::Assets {
                request_id,
                inventory,
                errors,
            })),
            Err(reason) => self.prd_refused(request_id, id, reason),
        }
    }
    pub(crate) fn prd_asset_list(&self, request_id: u64, id: &str) {
        self.asset_reply(request_id, id, self.asset_inventory(id), Vec::new());
    }
    fn ensure_asset_dir(&self, id: &str) -> Outcome<PathBuf> {
        directory(&self.layout.prds_dir(), false)?;
        directory(&self.layout.prd_assets_dir(), true)?;
        let dir = self.layout.prd_asset_dir(id);
        directory(&dir, true)?;
        Ok(dir)
    }
    fn import_prepared(
        &self,
        id: &str,
        source: &Path,
        bytes: Vec<u8>,
        assets: &mut Vec<PrdAsset>,
    ) -> Outcome<()> {
        let ext = source
            .extension()
            .and_then(|s| s.to_str())
            .ok_or("image has no extension")?;
        if assets.iter().map(|a| a.bytes).sum::<u64>() + bytes.len() as u64 > MAX_PRD_ASSET_BYTES {
            return Err("PRD asset limit exceeded".into());
        }
        let ext = ext.to_ascii_lowercase();
        let ext = if ext == "jpeg" { "jpg" } else { &ext };
        let key = format!("img-{}.{ext}", uuid::Uuid::new_v4());
        let dir = self.ensure_asset_dir(id)?;
        let _guards = directory(&dir, false)?;
        let path = dir.join(&key);
        fsutil::atomic_write(&path, &bytes).map_err(err)?;
        assets.push(PrdAsset {
            key,
            alt: source
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            bytes: bytes.len() as u64,
            sha256: sha(&bytes),
        });
        if let Err(e) = fsutil::atomic_write_json(&self.layout.prd_asset_manifest(id), assets) {
            assets.pop();
            fs::remove_file(&path).map_err(err)?;
            return Err(err(e));
        }
        Ok(())
    }
    pub(crate) fn prd_asset_import(&mut self, request_id: u64, id: &str, sources: Vec<PathBuf>) {
        if self.prds.asset_job.is_some() {
            self.prd_refused(request_id, id, "asset worker busy; retry".into());
            return;
        }
        let inv = match self.asset_inventory(id) {
            Ok(i) => i,
            Err(e) => {
                self.prd_refused(request_id, id, e);
                return;
            }
        };
        let id = id.to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        self.prds.asset_job = Some(rx);
        std::thread::spawn(move || {
            let mut prepared = Vec::new();
            let mut errors = Vec::new();
            let mut total = inv.assets.iter().map(|a| a.bytes).sum::<u64>();
            for source in sources {
                let result = (|| {
                    let ext = source
                        .extension()
                        .and_then(|s| s.to_str())
                        .ok_or("image has no extension")?;
                    let bytes = read_bounded(&source, MAX_ASSET_BYTES)?;
                    if total + bytes.len() as u64 > MAX_PRD_ASSET_BYTES {
                        return Err("PRD asset limit exceeded".into());
                    }
                    decode(&bytes, ext)?;
                    Ok(bytes)
                })();
                match result {
                    Ok(bytes) => {
                        total += bytes.len() as u64;
                        prepared.push((source, bytes));
                    }
                    Err(reason) => errors.push(PrdAssetError { source, reason }),
                }
            }
            let _ = tx.send(AssetJob::Import {
                request_id,
                id,
                prepared,
                errors,
            });
        });
    }
    pub(crate) fn prd_asset_read(
        &mut self,
        request_id: u64,
        id: &str,
        key: &str,
        size: PrdAssetSize,
    ) {
        if self.prds.asset_job.is_some() {
            if self.prds.pending_asset_reads.len() >= 128 {
                self.prd_refused(request_id, id, "asset worker queue full; retry".into());
            } else {
                self.prds
                    .pending_asset_reads
                    .push_back((request_id, id.into(), key.into(), size));
            }
            return;
        }
        let inv = match self.asset_inventory(id) {
            Ok(i) => i,
            Err(e) => {
                self.prd_refused(request_id, id, e);
                return;
            }
        };
        let Some(asset) = inv.assets.iter().find(|a| a.key == key).cloned() else {
            self.prd_refused(request_id, id, "asset not found".into());
            return;
        };
        if size == PrdAssetSize::Thumbnail {
            for cached in &self.prds.asset_cache {
                if let PrdEvent::AssetPixels {
                    id: cached_id,
                    key: cached_key,
                    revision,
                    width,
                    height,
                    rgba,
                    ..
                } = cached
                {
                    if cached_id == id && cached_key == key && revision == &inv.revision {
                        self.emit(EngineEvent::Prd(PrdEvent::AssetPixels {
                            request_id,
                            id: id.into(),
                            key: key.into(),
                            revision: revision.clone(),
                            width: *width,
                            height: *height,
                            rgba: rgba.clone(),
                        }));
                        return;
                    }
                }
            }
        }
        let path = self.layout.prd_asset_dir(id).join(key);
        let id = id.to_owned();
        let key = key.to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        self.prds.asset_job = Some(rx);
        std::thread::spawn(move || {
            let result = (|| {
                let bytes = read_bounded(&path, MAX_ASSET_BYTES)?;
                if sha(&bytes) != asset.sha256 {
                    return Err("asset changed".into());
                }
                let decoded = decode(&bytes, key.rsplit_once('.').ok_or("invalid key")?.1)?;
                let decoded = match size {
                    PrdAssetSize::Thumbnail if decoded.width() > 256 || decoded.height() > 256 => {
                        decoded.thumbnail(256, 256)
                    }
                    PrdAssetSize::Thumbnail => decoded,
                    PrdAssetSize::Full => decoded,
                };
                let pixels = decoded.into_rgba8();
                Ok(PrdEvent::AssetPixels {
                    request_id,
                    id: id.clone(),
                    key: key.clone(),
                    revision: inv.revision,
                    width: pixels.width(),
                    height: pixels.height(),
                    rgba: pixels.into_raw(),
                })
            })();
            let _ = tx.send(AssetJob::Read {
                size,
                request_id,
                id,
                result,
            });
        });
    }
    pub(crate) fn poll_asset_job(&mut self) {
        let Some(rx) = &self.prds.asset_job else {
            if let Some((request_id, id, key, size)) = self.prds.pending_asset_reads.pop_front() {
                self.prd_asset_read(request_id, &id, &key, size);
            }
            return;
        };
        let job = match rx.try_recv() {
            Ok(job) => job,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.prds.asset_job = None;
                self.fault("prd.save", None, "asset worker disconnected");
                return;
            }
        };
        self.prds.asset_job = None;
        match job {
            AssetJob::Import {
                request_id,
                id,
                prepared,
                mut errors,
            } => {
                let mut inv = match self.asset_inventory(&id) {
                    Ok(i) => i,
                    Err(e) => {
                        self.prd_refused(request_id, &id, e);
                        return;
                    }
                };
                for (source, bytes) in prepared {
                    if let Err(reason) = self.import_prepared(&id, &source, bytes, &mut inv.assets)
                    {
                        errors.push(PrdAssetError { source, reason });
                    }
                }
                self.log(
                    am_core::eventlog::EventKind::Prd,
                    None,
                    serde_json::json!({"action":"asset_import","id":id,"errors":errors.len()}),
                );
                self.asset_reply(request_id, &id, self.asset_inventory(&id), errors);
            }
            AssetJob::Read {
                size,
                request_id,
                id,
                result,
            } => match result {
                Ok(event @ PrdEvent::AssetPixels { .. }) => {
                    if let PrdEvent::AssetPixels { revision, .. } = &event {
                        if self
                            .asset_inventory(&id)
                            .is_ok_and(|i| i.revision == *revision)
                        {
                            if size == PrdAssetSize::Thumbnail {
                                if self.prds.asset_cache.len() >= 32 {
                                    self.prds.asset_cache.pop_front();
                                }
                                self.prds.asset_cache.push_back(event.clone());
                            }
                            self.emit(EngineEvent::Prd(event));
                        } else {
                            self.prd_refused(request_id, &id, "asset revision conflict".into());
                        }
                    }
                }
                Ok(_) => unreachable!(),
                Err(reason) => self.prd_refused(request_id, &id, reason),
            },
        }
    }
    pub(crate) fn prd_asset_change(
        &self,
        request_id: u64,
        id: &str,
        key: &str,
        revision: &str,
        alt: Option<String>,
    ) {
        let result = (|| {
            let mut inv = self.asset_inventory(id)?;
            if inv.revision != revision {
                return Err("asset revision conflict".into());
            }
            let pos = inv
                .assets
                .iter()
                .position(|a| a.key == key)
                .ok_or("asset not found")?;
            let dir = self.layout.prd_asset_dir(id);
            let _guards = directory(&dir, false)?;
            let path = dir.join(key);
            if let Some(alt) = alt {
                inv.assets[pos].alt = alt;
                fsutil::atomic_write_json(&self.layout.prd_asset_manifest(id), &inv.assets)
                    .map_err(err)?;
            } else {
                let bytes = read_bounded(&path, MAX_ASSET_BYTES)?;
                inv.assets.remove(pos);
                fs::remove_file(&path).map_err(err)?;
                if let Err(e) =
                    fsutil::atomic_write_json(&self.layout.prd_asset_manifest(id), &inv.assets)
                {
                    fsutil::atomic_write(&path, &bytes).map_err(err)?;
                    return Err(err(e));
                }
            }
            self.asset_inventory(id)
        })();
        if result.is_ok() {
            self.log(
                am_core::eventlog::EventKind::Prd,
                None,
                serde_json::json!({"action":"asset_change","id":id,"key":key}),
            );
        }
        self.asset_reply(request_id, id, result, Vec::new());
    }
    pub(crate) fn recover_prd_duplicate(&self) -> Outcome<()> {
        let marker = self.layout.prd_duplicate_marker();
        if !marker.exists() {
            return Ok(());
        }
        let rec: DuplicateRecovery =
            serde_json::from_slice(&read_bounded(&marker, 1_048_576)?).map_err(err)?;
        if normalize_prd_id(&rec.id).as_deref() != Some(&rec.id)
            || rec.keys.iter().any(|k| !key_valid(k))
        {
            return Err("invalid duplicate recovery marker".into());
        }
        let index = PrdIndex::load(&self.layout).map_err(err)?;
        if index.find(&rec.id).is_none() {
            let path = self.layout.prd_file(&rec.id);
            if path.exists() {
                read_bounded(&path, am_core::prd::MAX_PRD_BYTES)?;
                fs::remove_file(&path).map_err(err)?;
            }
            self.remove_owned_assets(&rec.id, &rec.keys)?;
        }
        fs::remove_file(&marker).map_err(err)
    }
    fn remove_owned_assets(&self, id: &str, keys: &[String]) -> Outcome<()> {
        let dir = self.layout.prd_asset_dir(id);
        if !dir.exists() {
            return Ok(());
        }
        let guards = directory(&dir, false)?;
        for item in fs::read_dir(&dir).map_err(err)? {
            let item = item.map_err(err)?;
            let key = item.file_name().to_string_lossy().into_owned();
            if key != "manifest.json" && !keys.contains(&key) {
                return Err("unexpected asset during cleanup".into());
            }
            read_bounded(&item.path(), MAX_ASSET_BYTES)?;
        }
        for key in keys
            .iter()
            .map(String::as_str)
            .chain(std::iter::once("manifest.json"))
        {
            let path = dir.join(key);
            if path.exists() {
                fs::remove_file(&path).map_err(err)?;
            }
        }
        drop(guards);
        fs::remove_dir(&dir).map_err(err)
    }
    fn pending_cleanups(&self) -> Outcome<std::collections::BTreeSet<String>> {
        let path = self.layout.prd_asset_cleanup_marker();
        if !path.exists() {
            return Ok(Default::default());
        }
        let ids: std::collections::BTreeSet<String> =
            serde_json::from_slice(&read_bounded(&path, 1_048_576)?).map_err(err)?;
        if ids
            .iter()
            .any(|id| normalize_prd_id(id).as_deref() != Some(id))
        {
            return Err("invalid cleanup marker".into());
        }
        Ok(ids)
    }
    pub(crate) fn mark_prd_asset_cleanup(&self, id: &str) -> Outcome<()> {
        if !self.layout.prd_asset_dir(id).exists() {
            return Ok(());
        }
        let mut ids = self.pending_cleanups()?;
        ids.insert(id.into());
        fsutil::atomic_write_json(&self.layout.prd_asset_cleanup_marker(), &ids).map_err(err)
    }
    pub(crate) fn retry_prd_asset_cleanup(&self) -> Outcome<()> {
        let mut ids = self.pending_cleanups()?;
        if ids.is_empty() {
            return Ok(());
        }
        let index = PrdIndex::load(&self.layout).map_err(err)?;
        let mut error = None;
        ids.retain(|id| {
            if index.find(id).is_some() {
                return false;
            }
            match self.cleanup_prd_assets(id) {
                Ok(()) => false,
                Err(reason) => {
                    error = Some(reason);
                    true
                }
            }
        });
        fsutil::atomic_write_json(&self.layout.prd_asset_cleanup_marker(), &ids).map_err(err)?;
        if let Some(reason) = error {
            return Err(reason);
        }
        Ok(())
    }
    pub(crate) fn cleanup_prd_assets(&self, id: &str) -> Outcome<()> {
        let dir = self.layout.prd_asset_dir(id);
        if !dir.exists() {
            return Ok(());
        }
        directory(&dir, false)?;
        let manifest = self.layout.prd_asset_manifest(id);
        let assets: Vec<PrdAsset> = if manifest.exists() {
            serde_json::from_slice(&read_bounded(&manifest, 1_048_576)?).map_err(err)?
        } else {
            Vec::new()
        };
        let keys: Vec<_> = assets.into_iter().map(|a| a.key).collect();
        if keys.iter().any(|key| !key_valid(key)) {
            return Err("invalid asset cleanup manifest".into());
        }
        self.remove_owned_assets(id, &keys)
    }
    pub(crate) fn prd_duplicate(
        &mut self,
        request_id: u64,
        id: &str,
        expect_hash: &str,
        expected_revision: &str,
    ) {
        let result = self.duplicate_document(id, expect_hash, expected_revision);
        match result {
            Ok((new_id, revision)) => {
                self.log(
                    am_core::eventlog::EventKind::Prd,
                    None,
                    serde_json::json!({"action":"duplicate","source":id,"id":new_id}),
                );
                self.scan_prds(true);
                self.emit(EngineEvent::Prd(PrdEvent::Duplicated {
                    request_id,
                    source: id.into(),
                    new_id,
                    revision,
                }));
            }
            Err(reason) => self.prd_refused(request_id, id, reason),
        }
    }
    fn duplicate_document(
        &self,
        id: &str,
        expect_hash: &str,
        expected_revision: &str,
    ) -> Outcome<(String, String)> {
        self.recover_prd_duplicate()?;
        let inv = self.asset_inventory(id)?;
        if inv.prd_revision != expected_revision {
            return Err("PRD revision conflict".into());
        }
        let text = read_text(&self.layout.prd_file(id)).map_err(err)?;
        if sha(text.as_bytes()) != expect_hash {
            return Err("PRD hash conflict".into());
        }
        let mut index = PrdIndex::load(&self.layout).map_err(err)?;
        let mut meta = index.find(id).ok_or("PRD not found")?.clone();
        let (new_id, num) = self.next_prd_id(&index)?;
        meta.id = new_id.clone();
        meta.file = format!("{new_id}.md");
        meta.title = format!("Copy of {}", meta.title);
        meta.status = PrdStatus::Draft;
        meta.created_at = fsutil::now_iso();
        meta.updated_at = meta.created_at.clone();
        let text = am_core::prd_asset::rewrite_destinations(&text, id, &new_id);
        let mut doc = am_core::prd::parse(&text);
        am_core::prd::sync_metadata_header(&mut doc, &meta, true);
        let text = am_core::prd::render(&doc);
        if text.len() as u64 > am_core::prd::MAX_PRD_BYTES {
            return Err("PRD exceeds 1 MiB".into());
        }
        let path = self.layout.prd_file(&new_id);
        let dir = self.layout.prd_asset_dir(&new_id);
        let marker = self.layout.prd_duplicate_marker();
        let recovery = DuplicateRecovery {
            id: new_id.clone(),
            keys: inv.assets.iter().map(|a| a.key.clone()).collect(),
        };
        fsutil::atomic_write_json(&marker, &recovery).map_err(err)?;
        index.next_id = num.checked_add(1).ok_or("PRD IDs exhausted")?;
        index.save(&self.layout).map_err(err)?;
        let publish = (|| {
            if !inv.assets.is_empty() {
                self.ensure_asset_dir(&new_id)?;
                let _guards = directory(&dir, false)?;
                for asset in &inv.assets {
                    let bytes = read_bounded(
                        &self.layout.prd_asset_dir(id).join(&asset.key),
                        MAX_ASSET_BYTES,
                    )?;
                    if sha(&bytes) != asset.sha256 {
                        return Err("source asset changed".into());
                    }
                    fsutil::atomic_write(&dir.join(&asset.key), &bytes).map_err(err)?;
                }
                fsutil::atomic_write_json(&self.layout.prd_asset_manifest(&new_id), &inv.assets)
                    .map_err(err)?;
            }
            if self.asset_inventory(id)?.prd_revision != expected_revision {
                return Err("PRD revision conflict".into());
            }
            fsutil::atomic_write(&path, text.as_bytes()).map_err(err)?;
            index.next_id = num.checked_add(1).ok_or("PRD IDs exhausted")?;
            index.prds.push(meta);
            index.save(&self.layout).map_err(err)
        })();
        if let Err(reason) = publish {
            self.recover_prd_duplicate()
                .map_err(|e| format!("{reason}; recovery: {e}"))?;
            return Err(reason);
        }
        self.recover_prd_duplicate()?;
        Ok((new_id.clone(), self.asset_inventory(&new_id)?.prd_revision))
    }
}
