use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const MAX_GRANTS: usize = 2048;
const GRANT_TTL: Duration = Duration::from_secs(3600);

struct GrantEntry {
    path: PathBuf,
    granted_at: Instant,
    seq: u64,
}

/// 仅向页面发放显式路径句柄；图标等资源读取不再接受任意路径。
#[derive(Default)]
pub struct PathGrants {
    next: AtomicU64,
    grants: Mutex<HashMap<String, GrantEntry>>,
}

impl PathGrants {
    pub fn grant(&self, path: &Path) -> String {
        let seq = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let token = format!("path-{}", uuid::Uuid::new_v4().simple());
        let now = Instant::now();
        let mut grants = self
            .grants
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        grants.retain(|_, entry| now.duration_since(entry.granted_at) < GRANT_TTL);
        while grants.len() >= MAX_GRANTS {
            let Some(oldest_key) = grants
                .iter()
                .min_by_key(|(_, entry)| entry.seq)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            grants.remove(&oldest_key);
        }
        grants.insert(
            token.clone(),
            GrantEntry {
                path: path.to_path_buf(),
                granted_at: now,
                seq,
            },
        );
        token
    }

    pub fn resolve(&self, token: &str) -> Option<PathBuf> {
        let mut grants = self
            .grants
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = grants.get(token)?;
        if Instant::now().duration_since(entry.granted_at) >= GRANT_TTL {
            grants.remove(token);
            return None;
        }
        Some(entry.path.clone())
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
            .retain(|_, entry| entry.path != path);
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

    #[test]
    fn capacity_limit_evicts_oldest_grants() {
        let grants = PathGrants::default();
        let first = grants.grant(Path::new(r"C:\fixture\0.exe"));
        let mut last = String::new();
        for index in 1..=(MAX_GRANTS + 3) {
            last = grants.grant(Path::new(&format!(r"C:\fixture\{index}.exe")));
        }
        assert_eq!(grants.resolve(&first), None);
        assert!(grants.resolve(&last).is_some());
        assert_eq!(grants.grants.lock().unwrap().len(), MAX_GRANTS);
    }
}
