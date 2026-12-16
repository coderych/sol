use crate::error::{HostError, HostResult};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    path::Path,
};

const TOTAL_LIMIT: u64 = 8 * 1024 * 1024 * 1024;
const ENTRY_LIMIT: usize = 20000;
const MANIFEST_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Manifest {
    pub schema_version: u32,
    pub app_version: String,
    pub created_at: u64,
    pub files: Vec<File>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct File {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

fn io(error: impl std::fmt::Display) -> HostError {
    log::warn!("备份归档 IO 错误：{error}");
    HostError::with_detail("IO_ERROR", "备份文件读取或写入失败", error)
}
fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "备份格式、路径、大小或摘要无效")
}
fn allowed(path: &str) -> HostResult<()> {
    crate::plugins::manifest::relative_path(path)?;
    if matches!(path, "settings.json" | "sol.db") {
        return Ok(());
    }
    if let Some(id) = path
        .strip_prefix("data/settings/")
        .and_then(|path| path.strip_suffix(".json"))
        && crate::settings::is_plugin_command(&format!("{id}:check"))
    {
        return Ok(());
    }
    if let Some(id) = path.strip_prefix("assets/asset-")
        && uuid::Uuid::parse_str(id).is_ok()
    {
        return Ok(());
    }
    Err(invalid())
}

pub(super) fn copy(
    input: &mut impl Read,
    output: &mut impl Write,
    limit: u64,
) -> HostResult<(u64, String)> {
    let mut hash = Sha256::new();
    let mut size = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let length = input.read(&mut buffer).map_err(io)?;
        if length == 0 {
            break;
        }
        size += length as u64;
        if size > limit {
            return Err(HostError::new("QUOTA_EXCEEDED", "备份超过大小上限"));
        }
        hash.update(&buffer[..length]);
        output.write_all(&buffer[..length]).map_err(io)?;
    }
    Ok((
        size,
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    ))
}

pub(super) fn pack(root: &Path, target: &Path, app_version: &str) -> HostResult<Manifest> {
    let mut manifest = Manifest {
        schema_version: 1,
        app_version: app_version.into(),
        created_at: crate::plugins::now(),
        files: Vec::new(),
    };
    let output = std::fs::File::create_new(target).map_err(io)?;
    let result = (|| {
        let mut zip = zip::ZipWriter::new(output);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut total = 0;
        for entry in walkdir::WalkDir::new(root).min_depth(1).sort_by_file_name() {
            let entry = entry.map_err(io)?;
            if entry.file_type().is_dir() {
                continue;
            }
            if !entry.file_type().is_file() {
                return Err(invalid());
            }
            let path = entry
                .path()
                .strip_prefix(root)
                .map_err(io)?
                .to_str()
                .ok_or_else(invalid)?
                .replace(std::path::MAIN_SEPARATOR, "/");
            allowed(&path)?;
            if manifest.files.len() >= ENTRY_LIMIT {
                return Err(HostError::new("QUOTA_EXCEEDED", "备份文件数量超过上限"));
            }
            zip.start_file(&path, options).map_err(io)?;
            let mut input =
                std::fs::File::open(crate::plugins::files::checked(entry.path())?).map_err(io)?;
            let (size, sha256) = copy(&mut input, &mut zip, TOTAL_LIMIT - total)?;
            total += size;
            manifest.files.push(File { path, size, sha256 });
        }
        let bytes = serde_json::to_vec(&manifest).map_err(io)?;
        if bytes.len() as u64 > MANIFEST_LIMIT {
            return Err(invalid());
        }
        zip.start_file("backup.json", options).map_err(io)?;
        zip.write_all(&bytes).map_err(io)?;
        zip.finish().map_err(io)?.sync_all().map_err(io)?;
        Ok(manifest)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(target);
    }
    result
}

pub(super) fn unpack(archive: &Path, target: &Path) -> HostResult<Manifest> {
    let input = std::fs::File::open(crate::plugins::files::checked(archive)?).map_err(io)?;
    if input.metadata().map_err(io)?.len() > TOTAL_LIMIT {
        return Err(invalid());
    }
    let mut zip = zip::ZipArchive::new(input).map_err(io)?;
    if zip.len() > ENTRY_LIMIT + 1 {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    zip.by_name("backup.json")
        .map_err(io)?
        .take(MANIFEST_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() as u64 > MANIFEST_LIMIT {
        return Err(invalid());
    }
    let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if manifest.schema_version != 1
        || semver::Version::parse(&manifest.app_version).is_err()
        || manifest.files.len() > ENTRY_LIMIT
        || zip.len() != manifest.files.len() + 1
    {
        return Err(invalid());
    }
    let mut names = BTreeSet::new();
    let mut total = 0u64;
    for file in &manifest.files {
        allowed(&file.path)?;
        if !names.insert(file.path.to_ascii_lowercase())
            || file.sha256.len() != 64
            || !file.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(invalid());
        }
        total = total.checked_add(file.size).ok_or_else(invalid)?;
        if total > TOTAL_LIMIT {
            return Err(invalid());
        }
    }
    let mut entries = BTreeSet::new();
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(io)?;
        let name = entry.name().map_err(io)?.to_string();
        if !entries.insert(name.to_ascii_lowercase())
            || entry.is_dir()
            || entry
                .unix_mode()
                .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(invalid());
        }
        if name == "backup.json" {
            continue;
        }
        let file = manifest
            .files
            .iter()
            .find(|file| file.path == name)
            .ok_or_else(invalid)?;
        if entry.size() != file.size {
            return Err(invalid());
        }
        let output = target.join(crate::plugins::manifest::relative_path(&name)?);
        let parent = output.parent().ok_or_else(invalid)?;
        std::fs::create_dir_all(parent).map_err(io)?;
        let mut writer = std::fs::File::create_new(output).map_err(io)?;
        let (size, hash) = copy(&mut entry, &mut writer, file.size)?;
        if size != file.size || !hash.eq_ignore_ascii_case(&file.sha256) {
            return Err(invalid());
        }
        writer.sync_all().map_err(io)?;
    }
    Ok(manifest)
}

// 排队和启动时再次检查暂存内容；预览不能授权被替换的文件。
pub(super) fn verify(root: &Path, manifest: &Manifest) -> HostResult<()> {
    if manifest.schema_version != 1
        || semver::Version::parse(&manifest.app_version).is_err()
        || manifest.files.len() > ENTRY_LIMIT
    {
        return Err(invalid());
    }
    let root = crate::plugins::files::checked(root)?;
    let mut names = BTreeSet::new();
    let mut total = 0u64;
    for file in &manifest.files {
        allowed(&file.path)?;
        if !names.insert(file.path.to_ascii_lowercase())
            || file.sha256.len() != 64
            || !file.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(invalid());
        }
        total = total.checked_add(file.size).ok_or_else(invalid)?;
        if total > TOTAL_LIMIT {
            return Err(invalid());
        }
        let path = crate::plugins::files::checked(&root.join(&file.path))?;
        if !path.starts_with(&root) {
            return Err(invalid());
        }
        let mut input = std::fs::File::open(path).map_err(io)?;
        let (size, hash) = copy(&mut input, &mut std::io::sink(), file.size)?;
        if size != file.size || !hash.eq_ignore_ascii_case(&file.sha256) {
            return Err(invalid());
        }
    }
    let mut count = 0;
    for entry in walkdir::WalkDir::new(&root).min_depth(1) {
        let entry = entry.map_err(io)?;
        crate::plugins::files::checked(entry.path())?;
        if entry.file_type().is_dir() {
            continue;
        }
        if !entry.file_type().is_file() {
            return Err(invalid());
        }
        let name = entry
            .path()
            .strip_prefix(&root)
            .map_err(io)?
            .to_str()
            .ok_or_else(invalid)?
            .replace(std::path::MAIN_SEPARATOR, "/");
        if !manifest.files.iter().any(|file| file.path == name) {
            return Err(invalid());
        }
        count += 1;
    }
    if count != manifest.files.len() {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_current_plugin_settings_paths_are_allowed() {
        assert!(allowed("data/settings/com.sol.test.json").is_ok());
        assert!(allowed("plugin-settings/com.sol.test.json").is_err());
    }

    #[test]
    fn archive_round_trip_checks_identity_paths_and_file_hashes() {
        let root = std::env::temp_dir().join(format!("sol-backup-{}", uuid::Uuid::new_v4()));
        let source = root.join("source");
        let target = root.join("target");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::create_dir(&target).unwrap();
        std::fs::write(source.join("settings.json"), b"{\"values\":{}}").unwrap();
        let archive = root.join("backup.zip");
        let manifest = pack(&source, &archive, "0.1.0").unwrap();
        assert_eq!(manifest.files.len(), 1);
        let restored = unpack(&archive, &target).unwrap();
        assert_eq!(restored.files[0].sha256, manifest.files[0].sha256);
        assert_eq!(
            std::fs::read(target.join("settings.json")).unwrap(),
            b"{\"values\":{}}"
        );
        for path in [
            "../settings.json",
            "plugin_grant.json",
            "assets/../../settings.json",
            "plugins/org.sol.test/code.js",
        ] {
            assert!(allowed(path).is_err());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn wrong_hash_undeclared_paths_and_duplicate_entries_fail_before_restore() {
        let root = std::env::temp_dir().join(format!("sol-backup-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        for (index, (name, hash, duplicate)) in [
            ("settings.json", "0".repeat(64), false),
            ("../settings.json", "0".repeat(64), false),
            ("settings.json", "0".repeat(64), true),
        ]
        .into_iter()
        .enumerate()
        {
            let file = root.join(format!("{index}.zip"));
            let manifest = Manifest {
                schema_version: 1,
                app_version: "0.1.0".into(),
                created_at: 0,
                files: vec![File {
                    path: name.into(),
                    size: 1,
                    sha256: hash,
                }],
            };
            let mut writer = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("backup.json", options).unwrap();
            writer
                .write_all(&serde_json::to_vec(&manifest).unwrap())
                .unwrap();
            writer.start_file(name, options).unwrap();
            writer.write_all(b"x").unwrap();
            if duplicate {
                writer.start_file("SETTINGS.JSON", options).unwrap();
                writer.write_all(b"x").unwrap();
            }
            writer.finish().unwrap();
            let target = root.join(index.to_string());
            std::fs::create_dir(&target).unwrap();
            assert!(unpack(&file, &target).is_err());
            assert!(!root.join("settings.json").exists());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
