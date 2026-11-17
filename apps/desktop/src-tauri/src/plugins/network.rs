use super::{bridge, sessions::Session};
use crate::error::{HostError, HostResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::IpAddr;
use tauri::AppHandle;

#[derive(Clone, Serialize)]
struct Address {
    address: String,
    family: &'static str,
    scope: &'static str,
}
#[derive(Clone, Serialize)]
struct Interface {
    id: String,
    name: String,
    up: bool,
    loopback: bool,
    addresses: Vec<Address>,
}
fn address(ip: IpAddr, zone: u32) -> Option<Address> {
    if ip.is_unspecified() || ip.is_multicast() || matches!(ip, IpAddr::V4(ip) if ip.is_broadcast())
    {
        return None;
    }
    let scope = if ip.is_loopback() {
        "loopback"
    } else {
        match ip {
            IpAddr::V4(ip) if ip.is_link_local() => "link-local",
            IpAddr::V6(ip) if ip.is_unicast_link_local() => "link-local",
            IpAddr::V4(ip) if ip.is_private() => "private",
            IpAddr::V6(ip) if ip.is_unique_local() => "private",
            _ => "global",
        }
    };
    Some(Address {
        address: if ip.is_ipv6() && scope == "link-local" && zone != 0 {
            format!("{ip}%{zone}")
        } else {
            ip.to_string()
        },
        family: if ip.is_ipv4() { "ipv4" } else { "ipv6" },
        scope,
    })
}

#[cfg(windows)]
fn interfaces() -> HostResult<Vec<Interface>> {
    use std::{
        ffi::CStr,
        net::{Ipv4Addr, Ipv6Addr},
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA},
        NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
        Networking::WinSock::*,
    };
    fn error() -> HostError {
        HostError::new("IO_ERROR", "无法读取系统网卡与地址")
    }
    // IP_ADAPTER_ADDRESSES 要求 8 字节对齐，不能将 Vec<u8> 的指针直接当结构使用。
    let mut size = 15 * 1024_u32;
    for _ in 0..4 {
        if size > 1024 * 1024 {
            return Err(HostError::new("QUOTA_EXCEEDED", "系统网卡快照超过限额"));
        }
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // 输出结构、链表和字符串都位于此次有效缓冲区，复制完成前保持 buffer 存活。
        let result = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_UNSPEC),
                GAA_FLAG_SKIP_ANYCAST
                    | GAA_FLAG_SKIP_MULTICAST
                    | GAA_FLAG_SKIP_DNS_SERVER
                    | GAA_FLAG_INCLUDE_ALL_INTERFACES,
                std::ptr::null(),
                first,
                &mut size,
            )
        };
        if result == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if result == ERROR_NO_DATA {
            return Ok(vec![]);
        }
        if result != 0 {
            return Err(error());
        }
        let mut interfaces = Vec::new();
        let mut current = first;
        while !current.is_null() {
            let adapter = unsafe { &*current };
            if adapter.AdapterName.is_null() {
                return Err(error());
            }
            let id = unsafe { CStr::from_ptr(adapter.AdapterName.cast()) }
                .to_string_lossy()
                .into_owned();
            let mut name = id.clone();
            if !adapter.FriendlyName.is_null() {
                let mut length = 0;
                while length < 4096 && unsafe { *adapter.FriendlyName.add(length) } != 0 {
                    length += 1;
                }
                if length == 4096 {
                    return Err(error());
                }
                name = String::from_utf16_lossy(unsafe {
                    std::slice::from_raw_parts(adapter.FriendlyName, length)
                });
            }
            let mut addresses = Vec::new();
            let mut item = adapter.FirstUnicastAddress;
            while !item.is_null() {
                let unicast = unsafe { &*item };
                let socket = unicast.Address.lpSockaddr;
                if !socket.is_null()
                    && (unicast.DadState == IpDadStatePreferred
                        || unicast.DadState == IpDadStateDeprecated)
                {
                    let family = unsafe { (*socket).sa_family };
                    let ip = if family == AF_INET
                        && unicast.Address.iSockaddrLength as usize
                            >= std::mem::size_of::<SOCKADDR_IN>()
                    {
                        let v4 = unsafe { &*socket.cast::<SOCKADDR_IN>() };
                        address(
                            IpAddr::V4(Ipv4Addr::from(
                                unsafe { v4.sin_addr.S_un.S_addr }.to_ne_bytes(),
                            )),
                            0,
                        )
                    } else if family == AF_INET6
                        && unicast.Address.iSockaddrLength as usize
                            >= std::mem::size_of::<SOCKADDR_IN6>()
                    {
                        let v6 = unsafe { &*socket.cast::<SOCKADDR_IN6>() };
                        address(
                            IpAddr::V6(Ipv6Addr::from(unsafe { v6.sin6_addr.u.Byte })),
                            unsafe { v6.Anonymous.sin6_scope_id },
                        )
                    } else {
                        None
                    };
                    if let Some(ip) = ip
                        && !addresses
                            .iter()
                            .any(|other: &Address| other.address == ip.address)
                    {
                        addresses.push(ip);
                    }
                }
                item = unicast.Next;
            }
            interfaces.push(Interface {
                id,
                name,
                up: adapter.OperStatus == IfOperStatusUp,
                loopback: adapter.IfType == IF_TYPE_SOFTWARE_LOOPBACK,
                addresses,
            });
            current = adapter.Next;
        }
        return Ok(interfaces);
    }
    Err(error())
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn interfaces() -> HostResult<Vec<Interface>> {
    use std::ffi::CStr;
    use std::net::{Ipv4Addr, Ipv6Addr};

    struct Addresses(*mut libc::ifaddrs);
    impl Drop for Addresses {
        fn drop(&mut self) {
            unsafe { libc::freeifaddrs(self.0) };
        }
    }
    let mut first = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut first) } != 0 {
        return Err(HostError::new("IO_ERROR", "无法读取系统网卡与地址"));
    }
    let _addresses = Addresses(first);
    let mut interfaces: Vec<Interface> = Vec::new();
    let mut current = first;
    while !current.is_null() {
        let item = unsafe { &*current };
        current = item.ifa_next;
        if item.ifa_name.is_null() {
            continue;
        }
        let name = unsafe { CStr::from_ptr(item.ifa_name) }
            .to_string_lossy()
            .into_owned();
        let index = unsafe { libc::if_nametoindex(item.ifa_name) };
        let id = format!("unix-interface:{index}:{name}");
        let position = if let Some(position) = interfaces.iter().position(|item| item.id == id) {
            position
        } else {
            interfaces.push(Interface {
                id,
                name,
                up: item.ifa_flags & libc::IFF_UP as u32 != 0,
                loopback: item.ifa_flags & libc::IFF_LOOPBACK as u32 != 0,
                addresses: Vec::new(),
            });
            interfaces.len() - 1
        };
        let socket = item.ifa_addr;
        if socket.is_null() {
            continue;
        }
        // getifaddrs 拥有所列地址及其平台原生 sockaddr 布局，复制前不释放链表。
        let ip = match unsafe { (*socket).sa_family } as i32 {
            libc::AF_INET => {
                let socket = unsafe { &*socket.cast::<libc::sockaddr_in>() };
                address(
                    IpAddr::V4(Ipv4Addr::from(socket.sin_addr.s_addr.to_ne_bytes())),
                    0,
                )
            }
            libc::AF_INET6 => {
                let socket = unsafe { &*socket.cast::<libc::sockaddr_in6>() };
                address(
                    IpAddr::V6(Ipv6Addr::from(socket.sin6_addr.s6_addr)),
                    socket.sin6_scope_id,
                )
            }
            _ => None,
        };
        if let Some(ip) = ip {
            let addresses = &mut interfaces[position].addresses;
            if !addresses.iter().any(|other| other.address == ip.address) {
                addresses.push(ip);
            }
        }
    }
    Ok(interfaces)
}
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn interfaces() -> HostResult<Vec<Interface>> {
    Err(HostError::new(
        "UNSUPPORTED_PLATFORM",
        "此平台尚未提供网卡查询",
    ))
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Selection {
    interface_id: Option<String>,
    family: Option<String>,
}
fn select(interfaces: &[Interface], selection: &Selection) -> HostResult<String> {
    if selection
        .family
        .as_deref()
        .is_some_and(|family| !matches!(family, "ipv4" | "ipv6"))
    {
        return Err(HostError::new("INVALID_ARGUMENT", "IP 地址族无效"));
    }
    interfaces
        .iter()
        .filter(|interface| interface.up)
        .flat_map(|interface| {
            let preferred = selection.interface_id.as_deref() == Some(&interface.id);
            interface
                .addresses
                .iter()
                .filter(move |address| {
                    (preferred || (!interface.loopback && address.scope != "loopback"))
                        && selection
                            .family
                            .as_deref()
                            .is_none_or(|family| family == address.family)
                })
                .map(move |address| {
                    (
                        (
                            !preferred,
                            address.family != "ipv4",
                            address.scope == "link-local",
                        ),
                        address,
                    )
                })
        })
        .min_by_key(|(priority, _)| *priority)
        .map(|(_, address)| address.address.clone())
        .ok_or_else(|| HostError::new("NOT_FOUND", "未找到可用的本机 IP 地址"))
}
pub async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let interfaces = tauri::async_runtime::spawn_blocking(interfaces)
        .await
        .map_err(|_| HostError::new("IO_ERROR", "网卡查询失败"))??;
    bridge::ensure_active(app, &session.id, request)?;
    if request.method == "network.interfaces" {
        return Ok(json!(interfaces));
    }
    let selection = if request.params["selection"].is_null() {
        Selection::default()
    } else {
        serde_json::from_value(request.params["selection"].clone())
            .map_err(|_| HostError::new("INVALID_ARGUMENT", "LocalIpOptions 无效"))?
    };
    Ok(json!(select(&interfaces, &selection)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn interface(id: &str, up: bool, ip: &str) -> Interface {
        let address = address(ip.parse().unwrap(), 0).unwrap();
        Interface {
            id: id.into(),
            name: id.into(),
            up,
            loopback: address.scope == "loopback",
            addresses: vec![address],
        }
    }
    #[test]
    fn selection_prefers_requested_valid_interfaces_and_falls_back_to_non_loopback() {
        let interfaces = vec![
            interface("loop", true, "127.0.0.1"),
            interface("down", false, "192.168.1.2"),
            interface("local", true, "169.254.1.2"),
            interface("lan", true, "192.168.1.3"),
            interface("v6", true, "2001:db8::1"),
        ];
        assert_eq!(
            select(&interfaces, &Selection::default()).unwrap(),
            "192.168.1.3"
        );
        assert_eq!(
            select(
                &interfaces,
                &Selection {
                    interface_id: Some("loop".into()),
                    family: None
                }
            )
            .unwrap(),
            "127.0.0.1"
        );
        assert_eq!(
            select(
                &interfaces,
                &Selection {
                    interface_id: Some("down".into()),
                    family: None
                }
            )
            .unwrap(),
            "192.168.1.3"
        );
        assert_eq!(
            select(
                &interfaces,
                &Selection {
                    interface_id: None,
                    family: Some("ipv6".into())
                }
            )
            .unwrap(),
            "2001:db8::1"
        );
        assert!(select(&interfaces[..1], &Selection::default()).is_err());
    }
    #[test]
    fn address_scope_and_zone_preserve_ipv6_link_local_identity() {
        assert_eq!(
            address("fe80::1".parse().unwrap(), 12).unwrap().address,
            "fe80::1%12"
        );
        assert_eq!(
            address("fd00::1".parse().unwrap(), 0).unwrap().scope,
            "private"
        );
        assert!(address("0.0.0.0".parse().unwrap(), 0).is_none());
        assert!(address("224.0.0.1".parse().unwrap(), 0).is_none());
    }
}
