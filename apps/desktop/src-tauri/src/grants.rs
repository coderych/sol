use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// 仅向页面发放显式路径句柄；图标等资源读取不再接受任意路径。
#[derive(Default)]
pub struct PathGrants {
    next: AtomicU64,
    grants: Mutex<HashMap<String, PathBuf>>,
}

impl PathGrants {
    pub fn grant(&self, path: &Path) -> String {
        let token = format!("path-{}", self.next.fetch_add(1, Ordering::SeqCst) + 1);
        self.grants
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(token.clone(), path.to_path_buf());
        token
    }

    pub fn resolve(&self, token: &str) -> Option<PathBuf> {
        self.grants
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(token)
            .cloned()
    }

    pub fn revoke(&self, token: &str) {
        self.grants
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(token);
    }
    pub fn revoke_path(&self, path: &Path) {
        self.grants
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, granted| granted != path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_resolve_and_revoke() {
        let grants = PathGrants::default();
        let token = grants.grant(Path::new(r"C:\fixture\app.exe"));
        assert_eq!(
            grants.resolve(&token),
            Some(PathBuf::from(r"C:\fixture\app.exe"))
        );
        grants.revoke(&token);
        assert_eq!(grants.resolve(&token), None);
    }

    #[test]
    fn unknown_token_has_no_path() {
        assert_eq!(PathGrants::default().resolve("path-404"), None);
    }
}
