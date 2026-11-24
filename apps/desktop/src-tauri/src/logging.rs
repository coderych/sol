use std::sync::atomic::{AtomicUsize, Ordering};

use log::LevelFilter;

/// 过滤器保持 Trace 上限，实际等级在运行期通过此原子值调整。
static MAX_LEVEL: AtomicUsize = AtomicUsize::new(LevelFilter::Info as usize);

pub fn level_for(value: &str) -> LevelFilter {
    match value {
        "error" => LevelFilter::Error,
        "warn" => LevelFilter::Warn,
        "debug" => LevelFilter::Debug,
        _ => LevelFilter::Info,
    }
}

pub fn set_level(value: &str) {
    let filter = level_for(value);
    MAX_LEVEL.store(filter as usize, Ordering::SeqCst);
    log::set_max_level(filter);
}

pub fn allows(level: log::Level) -> bool {
    level as usize <= MAX_LEVEL.load(Ordering::SeqCst)
}

pub fn enabled(metadata: &log::Metadata<'_>) -> bool {
    allows(metadata.level())
}

#[cfg(test)]
mod tests {
    use log::Level;

    #[test]
    fn runtime_level_allows_debug_after_switching_to_debug() {
        super::set_level("info");
        assert!(!super::allows(Level::Debug));
        assert!(super::allows(Level::Info));

        super::set_level("debug");
        assert!(super::allows(Level::Debug));
        assert!(!super::allows(Level::Trace));

        super::set_level("error");
        assert!(!super::allows(Level::Warn));
        assert!(super::allows(Level::Error));

        super::set_level("info");
    }
}
