use super::*;
use security_framework::{
    item::{ItemClass, ItemSearchOptions, Limit},
    os::macos::keychain::{KeychainUserInteractionLock, SecKeychain},
    passwords,
};
use std::sync::Mutex;

const SERVICE: &str = "Sol plugin credentials v1";
const NOT_FOUND: i32 = -25300;
static ACCESS: Mutex<()> = Mutex::new(());

// 交互开关作用于整个进程，只在持有 ACCESS 的同步钥匙串调用期间关闭。
fn interaction(allow: bool) -> HostResult<Option<KeychainUserInteractionLock>> {
    if allow || !SecKeychain::user_interaction_allowed().map_err(|_| unavailable())? {
        return Ok(None);
    }
    SecKeychain::disable_user_interaction()
        .map(Some)
        .map_err(|_| unavailable())
}

#[test]
fn background_keychain_access_never_prompts_and_restores_interaction() {
    let _access = ACCESS.lock().unwrap();
    let before = SecKeychain::user_interaction_allowed().unwrap();
    {
        let _guard = interaction(false).unwrap();
        assert!(!SecKeychain::user_interaction_allowed().unwrap());
    }
    assert_eq!(SecKeychain::user_interaction_allowed().unwrap(), before);
}

fn search(account: Option<&str>) -> HostResult<Vec<security_framework::item::SearchResult>> {
    let mut query = ItemSearchOptions::new();
    query
        .class(ItemClass::generic_password())
        .service(SERVICE)
        .load_attributes(true)
        .limit(Limit::All);
    if let Some(account) = account {
        query.account(account);
    }
    match query.search() {
        Ok(items) => Ok(items),
        Err(error) if error.code() == NOT_FOUND => Ok(vec![]),
        Err(_) => Err(unavailable()),
    }
}
pub fn has(name: &str) -> HostResult<bool> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
    let _interaction = interaction(false)?;
    Ok(!search(Some(name))?.is_empty())
}
pub fn read(name: &str) -> HostResult<Option<String>> {
    read_session(name, true)
}
pub fn read_session(name: &str, interactive: bool) -> HostResult<Option<String>> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
    let _interaction = interaction(interactive)?;
    match passwords::generic_password(passwords::PasswordOptions::new_generic_password(
        SERVICE, name,
    )) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| unavailable()),
        Err(error) if error.code() == NOT_FOUND => Ok(None),
        Err(_) => Err(unavailable()),
    }
}
pub fn write(name: &str, value: &str) -> HostResult<()> {
    write_session(name, value, true)
}
pub fn write_session(name: &str, value: &str, interactive: bool) -> HostResult<()> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
    let _interaction = interaction(interactive)?;
    passwords::set_generic_password(SERVICE, name, value.as_bytes()).map_err(|_| unavailable())
}
pub fn remove(name: &str) -> HostResult<()> {
    delete(name, true)
}
pub fn remove_orphan(name: &str) -> HostResult<()> {
    delete(name, false)
}
fn delete(name: &str, interactive: bool) -> HostResult<()> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
    let _interaction = interaction(interactive)?;
    match passwords::delete_generic_password(SERVICE, name) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == NOT_FOUND => Ok(()),
        Err(_) => Err(unavailable()),
    }
}
pub fn list(prefix: &str) -> HostResult<Vec<String>> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
    let _interaction = interaction(false)?;
    let mut names = Vec::new();
    // 仅查询账户属性；枚举、孤儿恢复和卸载不读取密码内容。
    for item in search(None)? {
        let attributes = item.simplify_dict().ok_or_else(unavailable)?;
        let name = attributes.get("acct").ok_or_else(unavailable)?;
        if name.starts_with(prefix) {
            names.push(name.clone());
        }
    }
    Ok(names)
}
