use super::{Snapshot, digest, invalid, remote::ATTACHMENT_LIMIT};
use crate::{clipboard::history, error::HostResult, plugins};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Clip {
    pub copied_at: u64,
    pub pinned: bool,
    text: Option<String>,
    pub image: Option<Picture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<ClipFile>,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    digest: String,
    pub mime: String,
    bytes: usize,
    width: u32,
    height: u32,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct ClipFile {
    name: String,
    digest: String,
    bytes: usize,
}

impl ClipFile {
    fn valid(&self) -> bool {
        crate::clipboard::api::safe_name(&self.name).is_ok()
            && self.bytes <= ATTACHMENT_LIMIT
            && super::is_digest(&self.digest)
    }
}

pub struct Blob<'a> {
    pub key: String,
    pub mime: &'a str,
    pub bytes: usize,
    digest: &'a str,
    picture: Option<&'a Picture>,
}

impl Picture {
    fn format(&self) -> Option<image::ImageFormat> {
        use image::ImageFormat::*;
        match self.mime.as_str() {
            "image/png" => Some(Png),
            "image/jpeg" => Some(Jpeg),
            "image/gif" => Some(Gif),
            "image/webp" => Some(WebP),
            "image/bmp" => Some(Bmp),
            "image/tiff" => Some(Tiff),
            "image/x-icon" => Some(Ico),
            _ => None,
        }
    }

    fn valid(&self) -> bool {
        (1..=ATTACHMENT_LIMIT).contains(&self.bytes)
            && (1..=8192).contains(&self.width)
            && (1..=8192).contains(&self.height)
            && self.width * self.height <= 20_000_000
            && super::is_digest(&self.digest)
            && self.format().is_some()
    }

    fn validate_format(&self, bytes: &[u8]) -> HostResult<()> {
        let reader = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(invalid)?;
        if reader.format() != self.format()
            || reader.into_dimensions().map_err(invalid)? != (self.width, self.height)
        {
            return Err(invalid("clipboard image dimensions or format"));
        }
        Ok(())
    }
}

impl Blob<'_> {
    pub fn read_file(&self, path: &Path) -> HostResult<Vec<u8>> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(history::io)?
            .take(self.bytes as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(history::io)?;
        if bytes.len() != self.bytes || digest(&bytes) != self.digest {
            return Err(invalid("clipboard attachment checksum"));
        }
        if let Some(image) = self.picture {
            image.validate_format(&bytes)?;
        }
        Ok(bytes)
    }
}

fn portable_text(text: &str) -> bool {
    !text.is_empty() && text.len() <= 256 * 1024 && !text.contains('\0')
}

impl Clip {
    pub fn blobs(&self) -> impl Iterator<Item = Blob<'_>> {
        self.image
            .iter()
            .map(|p| Blob {
                key: p.digest.clone(),
                digest: &p.digest,
                bytes: p.bytes,
                mime: &p.mime,
                picture: Some(p),
            })
            .chain(self.files.iter().enumerate().map(|(i, f)| Blob {
                key: format!("file-{i}-{}", f.digest),
                digest: &f.digest,
                bytes: f.bytes,
                mime: "application/octet-stream",
                picture: None,
            }))
    }

    pub fn fits_device(
        &self,
        db: &Connection,
        id: &str,
        limits: &crate::settings::ClipboardHistorySettings,
    ) -> HostResult<bool> {
        if self.files.is_empty() {
            return Ok(true);
        }
        if self
            .files
            .iter()
            .any(|f| f.bytes as u64 > limits.max_file_bytes)
        {
            return Ok(false);
        }
        let used:i64=db.query_row("SELECT COALESCE(SUM(a.byte_size),0) FROM asset a WHERE EXISTS (SELECT 1 FROM clipboard_asset c WHERE c.asset_id=a.id AND c.role='file-snapshot' AND c.item_id<>?1)",[id],|r|r.get(0)).map_err(history::io)?;
        Ok(
            used as u64 + self.files.iter().map(|f| f.bytes as u64).sum::<u64>()
                <= limits.max_total_file_bytes,
        )
    }

    pub fn decode(value: &Value) -> HostResult<Self> {
        let clip: Self = serde_json::from_value(value.clone()).map_err(invalid)?;
        if clip.copied_at > 253_402_300_799_999
            || (clip.text.is_none() && clip.image.is_none() && clip.files.is_empty())
            || clip.files.len() > 256
            || clip.files.iter().any(|f| !f.valid())
            || clip.blobs().map(|b| b.bytes as u64).sum::<u64>() > 1024 * 1024 * 1024
            || clip
                .text
                .as_deref()
                .is_some_and(|text| !portable_text(text))
            || clip.image.as_ref().is_some_and(|image| !image.valid())
        {
            return Err(invalid("clipboard item"));
        }
        Ok(clip)
    }
}

pub fn id_valid(id: &str) -> bool {
    id.strip_prefix("clipboard-")
        .is_some_and(|value| uuid::Uuid::parse_str(value).is_ok_and(|id| id.to_string() == value))
}

fn project(
    connection: &Connection,
    item: &history::Item,
    root: &Path,
) -> HostResult<Option<(Value, Vec<PathBuf>)>> {
    if item.snapshot_state != "ready" || item.content.paths.len() > 256 {
        return Ok(None);
    }
    // File copies can carry their original full paths in the platform's text representation.
    let text = item
        .content
        .text
        .as_deref()
        .filter(|text| item.content.paths.is_empty() && !text.is_empty());
    if text.is_some_and(|text| !portable_text(text)) {
        return Ok(None);
    }
    let mut paths = Vec::new();
    let mut asset = |id: &str, role: &str| -> HostResult<Option<(String, usize, String)>> {
        if !id
            .strip_prefix("asset-")
            .is_some_and(|s| uuid::Uuid::parse_str(s).is_ok_and(|u| u.to_string() == s))
        {
            return Ok(None);
        }
        let row = connection.query_row("SELECT a.mime_type,a.byte_size,a.content_hash FROM asset a JOIN clipboard_asset c ON c.asset_id=a.id
            WHERE c.item_id=?1 AND a.id=?2 AND c.role=?3 AND a.relative_path=a.id AND a.owner_plugin_id IS NULL",params![item.id,id,role], |r| Ok((r.get(0)?,r.get::<_,u32>(1)? as usize,r.get(2)?))).optional().map_err(history::io)?;
        paths.push(root.join(id));
        Ok(row)
    };
    let image = if let Some(p) = &item.content.image {
        let Some((mime, bytes, digest)) = asset(&p.asset_id, "image")? else {
            return Ok(None);
        };
        let picture = Picture {
            digest,
            mime,
            bytes,
            width: p.width,
            height: p.height,
        };
        if !picture.valid() {
            return Ok(None);
        }
        Some(picture)
    } else {
        None
    };
    let mut files = Vec::new();
    for path in &item.content.paths {
        let Some(id) = path
            .snapshot_asset_id
            .as_deref()
            .filter(|_| path.kind == "file" && path.availability == "available")
        else {
            return Ok(None);
        };
        let Some((_, bytes, digest)) = asset(id, "file-snapshot")? else {
            return Ok(None);
        };
        let file = ClipFile {
            name: path.name.clone(),
            bytes,
            digest,
        };
        if !file.valid() {
            return Ok(None);
        }
        files.push(file);
    }
    if text.is_none() && image.is_none() && files.is_empty() {
        return Ok(None);
    }
    let clip = Clip {
        copied_at: item.created_at,
        pinned: item.pinned,
        text: text.map(str::to_owned),
        image,
        files,
    };
    Ok(Some((serde_json::to_value(clip).map_err(invalid)?, paths)))
}

pub fn snapshot(connection: &Connection, root: &Path) -> HostResult<Snapshot> {
    let mut data = Snapshot::default();
    let mut all = connection
        .prepare("SELECT id FROM clipboard_item")
        .map_err(history::io)?;
    for id in all
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(history::io)?
    {
        let id = id.map_err(history::io)?;
        if !id_valid(&id) {
            continue;
        }
        let Some(item) = history::get(connection, &id)? else {
            continue;
        };
        let key = vec![id];
        if let Some((body, sources)) = project(connection, &item, root)? {
            if !sources.is_empty() {
                data.clip_sources.insert(key.clone(), sources);
            }
            data.values.insert(key, body);
        } else {
            data.ignored.insert(key);
        }
    }
    let mut removed = connection
        .prepare("SELECT clip_id FROM workspace_clipboard_removal")
        .map_err(history::io)?;
    for id in removed
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(history::io)?
    {
        data.removed.insert(vec![id.map_err(history::io)?]);
    }
    Ok(data)
}

pub fn apply(
    connection: &mut Connection,
    root: &Path,
    id: &str,
    expected: Option<&Value>,
    next: Option<&Clip>,
    staging: Option<&Path>,
    keep_cloud: bool,
) -> HostResult<bool> {
    let previous = history::get(connection, id)?;
    let restore_removed = keep_cloud && previous.is_none();
    if let Some(item) = &previous {
        if project(connection, item, root)?
            .as_ref()
            .map(|(value, _)| value)
            != expected
            || expected.is_none()
        {
            return Ok(false);
        }
    } else if expected.is_some()
        || connection
            .prepare("SELECT 1 FROM workspace_clipboard_removal WHERE clip_id=?1")
            .map_err(history::io)?
            .exists([id])
            .map_err(history::io)?
            != restore_removed
    {
        return Ok(false);
    }
    let Some(next) = next else {
        connection
            .execute("DELETE FROM clipboard_item WHERE id=?1", [id])
            .map_err(history::io)?;
        return Ok(true);
    };
    if let Some(expected) = expected {
        let mut prior = Clip::decode(expected)?;
        prior.pinned = next.pinned;
        if &prior == next {
            connection
                .execute(
                    "UPDATE clipboard_item SET pinned=?2 WHERE id=?1",
                    params![id, next.pinned],
                )
                .map_err(history::io)?;
            return Ok(true);
        }
        if !keep_cloud {
            return Ok(false);
        }
    }

    let mut content = history::Content {
        text: next.text.clone(),
        ..Default::default()
    };
    let signature = digest(
        &serde_json::to_vec(&serde_json::json!([
            &content,
            next.image.as_ref().map(|image| &image.digest),
            &next.files
        ]))
        .map_err(invalid)?,
    );
    let preview: String = next
        .text
        .as_deref()
        .unwrap_or_else(|| next.files.first().map_or("图片", |file| &file.name))
        .chars()
        .take(256)
        .collect();
    let tx = connection.transaction().map_err(history::io)?;
    let mut created_files = Vec::new();
    let result = (|| {
        if previous.is_some() {
            tx.execute("DELETE FROM clipboard_item WHERE id=?1", [id])
                .map_err(history::io)?;
        }
        if restore_removed {
            tx.execute(
                "DELETE FROM workspace_clipboard_removal WHERE clip_id=?1",
                [id],
            )
            .map_err(history::io)?;
        }
        let mut links = Vec::new();
        for blob in next.blobs() {
            let stage = staging.ok_or_else(|| invalid("missing clipboard attachment"))?;
            let bytes = blob.read_file(&stage.join(&blob.key))?;
            let asset = plugins::id("asset");
            std::fs::create_dir_all(root).map_err(history::io)?;
            let path = root.join(&asset);
            let mut file = std::fs::File::create_new(&path).map_err(history::io)?;
            created_files.push(path);
            file.write_all(&bytes)
                .and_then(|()| file.sync_all())
                .map_err(history::io)?;
            tx.execute("INSERT INTO asset(id,relative_path,mime_type,byte_size,content_hash,created_at,width,height)
                VALUES(?1,?1,?2,?3,?4,?5,?6,?7)", params![asset,blob.mime,blob.bytes as i64,blob.digest,next.copied_at as i64,blob.picture.map(|p|p.width),blob.picture.map(|p|p.height)]).map_err(history::io)?;
            if let Some(image) = blob.picture {
                links.push((asset.clone(), "image"));
                content.image = Some(history::StoredImage {
                    asset_id: asset,
                    mime_type: image.mime.clone(),
                    width: image.width,
                    height: image.height,
                    name: None,
                });
            } else {
                let f = &next.files[content.paths.len()];
                links.push((asset.clone(), "file-snapshot"));
                content.paths.push(history::StoredPath {
                    path: f.name.clone(),
                    name: f.name.clone(),
                    kind: "file".into(),
                    availability: "available".into(),
                    snapshot_asset_id: Some(asset),
                    error: None,
                    byte_size: Some(f.bytes as u64),
                    modified_at: None,
                });
            }
        }
        tx.execute("INSERT INTO clipboard_item(id,primary_kind,payload_json,preview,content_hash,snapshot_state,created_at,pinned)
            VALUES(?1,?2,?3,?4,?5,'ready',?6,?7)", params![id, if !next.files.is_empty() {"paths"} else if next.image.is_some() {"image"} else {"text"}, serde_json::to_string(&content).map_err(invalid)?, preview, signature, next.copied_at as i64, next.pinned]).map_err(history::io)?;
        for (asset, role) in links {
            tx.execute(
                "INSERT INTO clipboard_asset VALUES(?1,?2,?3)",
                params![id, asset, role],
            )
            .map_err(history::io)?;
        }
        tx.commit().map_err(history::io)
    })();
    if result.is_err() {
        for path in created_files {
            let _ = std::fs::remove_file(path);
        }
    }
    result.map(|()| true)
}

// Keep a local item under a new identity when the original ID was permanently retired.
pub fn fork_item(
    connection: &mut Connection,
    root: &Path,
    id: &str,
    expected: &Value,
) -> HostResult<Option<String>> {
    let Some(item) = history::get(connection, id)? else {
        return Ok(None);
    };
    if project(connection, &item, root)?
        .as_ref()
        .map(|(value, _)| value)
        != Some(expected)
    {
        return Ok(None);
    }
    let new = plugins::id("clipboard");
    let tx = connection.transaction().map_err(history::io)?;
    tx.execute("INSERT INTO clipboard_item SELECT ?2,primary_kind,payload_json,preview,content_hash,snapshot_state,snapshot_error,created_at,last_used_at,pinned
        FROM clipboard_item WHERE id=?1", params![id,new]).map_err(history::io)?;
    tx.execute(
        "UPDATE clipboard_asset SET item_id=?2 WHERE item_id=?1",
        params![id, new],
    )
    .map_err(history::io)?;
    tx.execute("DELETE FROM clipboard_item WHERE id=?1", [id])
        .map_err(history::io)?;
    tx.commit().map_err(history::io)?;
    Ok(Some(new))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn applies_clipboard_text_and_delete_and_does_not_restore_explicit_removals() {
        let mut db = crate::usage::try_open(Path::new(":memory:")).unwrap();
        let id = plugins::id("clipboard");
        assert!(id_valid(&id));
        let body = json!({"copiedAt":1,"pinned":true,"text":"hello","image":null});
        let text = Clip::decode(&body).unwrap();
        let root = Path::new("unused-for-text");
        assert!(apply(&mut db, root, &id, None, Some(&text), None, false).unwrap());
        let item = history::get(&db, &id).unwrap().unwrap();
        assert_eq!(item.content.text.as_deref(), Some("hello"));
        assert!(item.pinned);
        assert!(!apply(&mut db, root, &id, None, None, None, false).unwrap());
        assert!(apply(&mut db, root, &id, Some(&body), None, None, false).unwrap());
        db.execute("INSERT INTO workspace_clipboard_removal VALUES (?1)", [&id])
            .unwrap();
        assert!(!apply(&mut db, root, &id, None, Some(&text), None, false).unwrap());
        assert!(apply(&mut db, root, &id, None, Some(&text), None, true).unwrap());
        assert!(
            !db.prepare("SELECT 1 FROM workspace_clipboard_removal")
                .unwrap()
                .exists([])
                .unwrap()
        );
    }

    #[test]
    fn files_roundtrip_together_without_source_paths_and_rollback_on_corruption() {
        let root = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir().unwrap();
        let mut db = crate::usage::try_open(Path::new(":memory:")).unwrap();
        let id = plugins::id("clipboard");
        let body = json!({"copiedAt":5,"pinned":true,"text":null,"image":null,"files":[
            {"name":"notes.txt","bytes":3,"digest":digest(b"one")}, {"name":"notes.txt","bytes":3,"digest":digest(b"two")}]});
        let clip = Clip::decode(&body).unwrap();
        let objects: Vec<_> = clip.blobs().collect();
        std::fs::write(stage.path().join(&objects[0].key), b"one").unwrap();
        std::fs::write(stage.path().join(&objects[1].key), b"bad").unwrap();
        assert!(
            apply(
                &mut db,
                root.path(),
                &id,
                None,
                Some(&clip),
                Some(stage.path()),
                false
            )
            .is_err()
        );
        assert!(history::get(&db, &id).unwrap().is_none());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
        std::fs::write(stage.path().join(&objects[1].key), b"two").unwrap();
        assert!(
            apply(
                &mut db,
                root.path(),
                &id,
                None,
                Some(&clip),
                Some(stage.path()),
                false
            )
            .unwrap()
        );
        history::validate(&db).unwrap();
        let mut item = history::get(&db, &id).unwrap().unwrap();
        item.content.paths[0].path = "/home/private/notes.txt".into();
        item.content.text = Some(item.content.paths[0].path.clone());
        let (wire, files) = project(&db, &item, root.path()).unwrap().unwrap();
        assert_eq!(wire, body);
        assert_eq!(std::fs::read(&files[1]).unwrap(), b"two");
        let limits = crate::settings::ClipboardHistorySettings {
            max_file_bytes: 3,
            max_total_file_bytes: 6,
            ..Default::default()
        };
        assert!(clip.fits_device(&db, &id, &limits).unwrap());
        assert!(!clip.fits_device(&db, "new", &limits).unwrap());
        let mut invalid = body.clone();
        invalid["files"][0]["name"] = json!("../escape");
        assert!(Clip::decode(&invalid).is_err());
        invalid = body;
        invalid["files"][0]["bytes"] = json!(ATTACHMENT_LIMIT + 1);
        assert!(Clip::decode(&invalid).is_err());
    }

    #[test]
    fn image_write_checks_bytes_and_only_clears_the_removal_after_success() {
        let directory = std::env::temp_dir().join(plugins::id("sol-workspace-image-test"));
        std::fs::create_dir(&directory).unwrap();
        let mut db = crate::usage::try_open(Path::new(":memory:")).unwrap();
        let id = plugins::id("clipboard");
        let mut png = Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(2, 1)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let bytes = png.into_inner();
        let body = json!({"copiedAt":1,"pinned":false,"text":null,"image":{
            "digest":digest(&bytes),"mime":"image/png","bytes":bytes.len(),"width":2,"height":1
        }});
        let image = Clip::decode(&body).unwrap();
        let staged = tempfile::tempdir().unwrap();
        let staged_path = staged.path().join(digest(&bytes));
        std::fs::write(&staged_path, b"wrong").unwrap();
        db.execute("INSERT INTO workspace_clipboard_removal VALUES (?1)", [&id])
            .unwrap();
        assert!(
            apply(
                &mut db,
                &directory,
                &id,
                None,
                Some(&image),
                Some(staged.path()),
                true
            )
            .is_err()
        );
        assert!(
            snapshot(&db, &directory)
                .unwrap()
                .removed
                .contains(&vec![id.clone()])
        );
        assert!(std::fs::read_dir(&directory).unwrap().next().is_none());
        std::fs::write(staged_path, &bytes).unwrap();

        assert!(
            apply(
                &mut db,
                &directory,
                &id,
                None,
                Some(&image),
                Some(staged.path()),
                true
            )
            .unwrap()
        );
        let data = snapshot(&db, &directory).unwrap();
        let key = vec![id.clone()];
        assert_eq!(data.values[&key], body);
        assert_eq!(std::fs::read(&data.clip_sources[&key][0]).unwrap(), bytes);
        assert!(data.removed.is_empty());

        let replacement = json!({"copiedAt":1,"pinned":false,"text":"from cloud","image":null});
        let clip = Clip::decode(&replacement).unwrap();
        assert!(
            !apply(
                &mut db,
                &directory,
                &id,
                Some(&body),
                Some(&clip),
                None,
                false
            )
            .unwrap()
        );
        assert!(
            apply(
                &mut db,
                &directory,
                &id,
                Some(&body),
                Some(&clip),
                None,
                true
            )
            .unwrap()
        );
        assert_eq!(snapshot(&db, &directory).unwrap().values[&key], replacement);
        std::fs::remove_file(&data.clip_sources[&key][0]).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
}
