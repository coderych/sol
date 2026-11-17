use super::*;
use dbus_secret_service::{EncryptionType, Item, SecretService};
use std::{collections::HashMap, sync::Mutex};

const APPLICATION: &str = "sol.plugin.credentials.v1";
static ACCESS: Mutex<()> = Mutex::new(());

fn connect() -> HostResult<SecretService> {
    SecretService::connect_with_max_prompt_timeout(EncryptionType::Dh, 30)
        .map_err(|_| unavailable())
}
fn items<'a>(service: &'a SecretService, name: Option<&str>) -> HostResult<Vec<Item<'a>>> {
    let mut attributes = HashMap::from([("application", APPLICATION)]);
    if let Some(name) = name {
        attributes.insert("account", name);
    }
    let matches = service
        .search_items(attributes)
        .map_err(|_| unavailable())?;
    Ok(matches.unlocked.into_iter().chain(matches.locked).collect())
}
pub fn has(name: &str) -> HostResult<bool> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
    Ok(!items(&connect()?, Some(name))?.is_empty())
}
pub fn read(name: &str) -> HostResult<Option<String>> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
    let service = connect()?;
    let matches = items(&service, Some(name))?;
    match matches.as_slice() {
        [] => Ok(None),
        [item] => {
            item.unlock().map_err(|_| unavailable())?;
            String::from_utf8(item.get_secret().map_err(|_| unavailable())?)
                .map(Some)
                .map_err(|_| unavailable())
        }
        _ => Err(unavailable()),
    }
}
pub fn write(name: &str, value: &str) -> HostResult<()> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
    let service = connect()?;
    let matches = items(&service, Some(name))?;
    match matches.as_slice() {
        [] => {
            let collection = service
                .get_default_collection()
                .map_err(|_| unavailable())?;
            collection.unlock().map_err(|_| unavailable())?;
            collection
                .create_item(
                    "Sol plugin credential",
                    HashMap::from([("application", APPLICATION), ("account", name)]),
                    value.as_bytes(),
                    false,
                    "text/plain; charset=utf-8",
                )
                .map(|_| ())
                .map_err(|_| unavailable())
        }
        [item] => {
            item.unlock().map_err(|_| unavailable())?;
            item.set_secret(value.as_bytes(), "text/plain; charset=utf-8")
                .map_err(|_| unavailable())
        }
        _ => Err(unavailable()),
    }
}
pub fn remove(name: &str) -> HostResult<()> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
    let service = connect()?;
    for item in items(&service, Some(name))? {
        item.unlock().map_err(|_| unavailable())?;
        item.delete().map_err(|_| unavailable())?;
    }
    Ok(())
}
pub fn list(prefix: &str) -> HostResult<Vec<String>> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
    let service = connect()?;
    let mut names = Vec::new();
    // 锁定和未锁定的项均只读取属性，不为枚举解锁凭据。
    for item in items(&service, None)? {
        let attributes = item.get_attributes().map_err(|_| unavailable())?;
        let name = attributes.get("account").ok_or_else(unavailable)?;
        if name.starts_with(prefix) {
            names.push(name.clone());
        }
    }
    names.sort();
    names.dedup();
    Ok(names)
}
