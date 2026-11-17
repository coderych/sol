use super::*;
use security_framework::{
    item::{ItemClass, ItemSearchOptions, Limit},
    passwords,
};
use std::sync::Mutex;

const SERVICE: &str = "Sol plugin credentials v1";
const NOT_FOUND: i32 = -25300;
static ACCESS: Mutex<()> = Mutex::new(());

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
    Ok(!search(Some(name))?.is_empty())
}
pub fn read(name: &str) -> HostResult<Option<String>> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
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
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
    passwords::set_generic_password(SERVICE, name, value.as_bytes()).map_err(|_| unavailable())
}
pub fn remove(name: &str) -> HostResult<()> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
    match passwords::delete_generic_password(SERVICE, name) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == NOT_FOUND => Ok(()),
        Err(_) => Err(unavailable()),
    }
}
pub fn list(prefix: &str) -> HostResult<Vec<String>> {
    let _access = ACCESS.lock().unwrap_or_else(|error| error.into_inner());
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
