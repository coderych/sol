use std::collections::BTreeMap;
use std::path::PathBuf;

fn credential_path(plugin_id: &str) -> PathBuf {
    crate::paths::config_dir()
        .join("credentials")
        .join(format!("{plugin_id}.bin"))
}

fn read_map(plugin_id: &str) -> Result<BTreeMap<String, String>, String> {
    let path = credential_path(plugin_id);
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let encrypted = std::fs::read(&path).map_err(|error| format!("读取凭据失败：{error}"))?;
    let plain = decrypt(&encrypted)?;
    serde_json::from_slice(&plain).map_err(|error| format!("凭据格式无效：{error}"))
}

fn write_map(plugin_id: &str, map: &BTreeMap<String, String>) -> Result<(), String> {
    let path = credential_path(plugin_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建凭据目录失败：{error}"))?;
    }
    let plain = serde_json::to_vec(map).map_err(|error| format!("序列化凭据失败：{error}"))?;
    let encrypted = encrypt(&plain)?;
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, encrypted).map_err(|error| format!("写入凭据失败：{error}"))?;
    std::fs::rename(&temp, &path).map_err(|error| format!("替换凭据失败：{error}"))?;
    Ok(())
}

pub fn has(plugin_id: &str, field: &str) -> bool {
    read_map(plugin_id)
        .map(|map| map.contains_key(field))
        .unwrap_or(false)
}

pub fn set(plugin_id: &str, field: &str, value: &str) -> Result<(), String> {
    let mut map = read_map(plugin_id)?;
    map.insert(field.to_string(), value.to_string());
    write_map(plugin_id, &map)
}

pub fn get(plugin_id: &str, field: &str) -> Result<Option<String>, String> {
    Ok(read_map(plugin_id)?.get(field).cloned())
}

pub fn remove(plugin_id: &str, field: &str) -> Result<(), String> {
    let mut map = read_map(plugin_id)?;
    if map.remove(field).is_some() {
        write_map(plugin_id, &map)?;
    }
    Ok(())
}

pub fn clear(plugin_id: &str) -> Result<(), String> {
    let path = credential_path(plugin_id);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|error| format!("清除凭据失败：{error}"))?;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn encrypt(plain: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err("系统凭据保护失败".into());
    }
    let encrypted =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        LocalFree(output.pbData as *mut std::ffi::c_void);
    }
    Ok(encrypted)
}

#[cfg(target_os = "windows")]
fn decrypt(encrypted: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: encrypted.len() as u32,
        pbData: encrypted.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err("系统凭据解密失败".into());
    }
    let plain =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        LocalFree(output.pbData as *mut std::ffi::c_void);
    }
    Ok(plain)
}

#[cfg(not(target_os = "windows"))]
fn encrypt(_plain: &[u8]) -> Result<Vec<u8>, String> {
    Err("当前平台尚未接入系统凭据服务".into())
}

#[cfg(not(target_os = "windows"))]
fn decrypt(_encrypted: &[u8]) -> Result<Vec<u8>, String> {
    Err("当前平台尚未接入系统凭据服务".into())
}
