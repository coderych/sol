use serde::{Deserialize, Serialize};
use tauri::{PhysicalPosition, PhysicalSize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RememberedWindow {
    pub x: i32,
    pub y: i32,
    pub monitor: Option<String>,
    pub origin_x: i32,
    pub origin_y: i32,
    pub scale: f64,
}

pub struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

impl WorkArea {
    pub fn from_monitor(monitor: &tauri::Monitor) -> Self {
        let area = monitor.work_area();
        Self {
            x: area.position.x,
            y: area.position.y,
            width: area.size.width,
            height: area.size.height,
            scale: monitor.scale_factor(),
        }
    }

    /// 光标坐标按 `ratio` 换算到工作区坐标空间后判断命中。
    /// macOS 光标是全局逻辑点，工作区按所在屏缩放存储，需要传入该屏缩放；
    /// Windows/Linux 光标与工作区同为物理像素，传入 1。
    pub fn contains_point(&self, x: f64, y: f64, ratio: f64) -> bool {
        let left = self.x as f64 / ratio;
        let top = self.y as f64 / ratio;
        x >= left
            && x < left + self.width as f64 / ratio
            && y >= top
            && y < top + self.height as f64 / ratio
    }

    /// 按窗口外框尺寸计算工作区正中位置，供插件声明 center 时使用。
    pub fn centered(&self, size: PhysicalSize<u32>) -> PhysicalPosition<i32> {
        PhysicalPosition::new(
            self.x + self.width.saturating_sub(size.width) as i32 / 2,
            self.y + self.height.saturating_sub(size.height) as i32 / 2,
        )
    }

    pub fn center_distance(&self, x: f64, y: f64, ratio: f64) -> f64 {
        let center_x = (self.x as f64 + self.width as f64 / 2.0) / ratio;
        let center_y = (self.y as f64 + self.height as f64 / 2.0) / ratio;
        (center_x - x).powi(2) + (center_y - y).powi(2)
    }

    pub fn fit_size(&self, width: f64, height: f64) -> PhysicalSize<u32> {
        let max_width = (self.width as f64 / self.scale - 24.0).max(1.0);
        let max_height = (self.height as f64 / self.scale - 24.0).max(1.0);
        PhysicalSize::new(
            (width.clamp(40.0_f64.min(max_width), max_width) * self.scale).round() as u32,
            (height.clamp(40.0_f64.min(max_height), max_height) * self.scale).round() as u32,
        )
    }

    /// 先保证搜索行可见，再按所在屏幕的逻辑像素计算结果区预算。
    pub fn search_layout(
        &self,
        position: PhysicalPosition<i32>,
        width: u32,
    ) -> (PhysicalPosition<i32>, f64) {
        let search_height = (58.0 * self.scale).ceil() as u32;
        let position = PhysicalPosition::new(
            position
                .x
                .clamp(self.x, self.x + self.width.saturating_sub(width) as i32),
            position.y.clamp(
                self.y,
                self.y + self.height.saturating_sub(search_height) as i32,
            ),
        );
        let remaining = (self.y as f64 + self.height as f64 - position.y as f64) / self.scale;
        // 56px 输入行、2px 外框、1px 分隔与底部 8px 留白。
        (position, (remaining - 67.0).max(0.0))
    }

    pub fn position(
        &self,
        size: PhysicalSize<u32>,
        remembered: Option<&RememberedWindow>,
        top: i64,
    ) -> PhysicalPosition<i32> {
        let (x, y) = if let Some(saved) =
            remembered.filter(|saved| saved.scale.is_finite() && saved.scale > 0.0)
        {
            (
                self.x
                    + ((saved.x as f64 - saved.origin_x as f64) / saved.scale * self.scale).round()
                        as i32,
                self.y
                    + ((saved.y as f64 - saved.origin_y as f64) / saved.scale * self.scale).round()
                        as i32,
            )
        } else {
            (
                self.x + (self.width as i32 - size.width as i32) / 2,
                self.y + (top as f64 * self.scale).round() as i32,
            )
        };
        PhysicalPosition::new(
            x.clamp(
                self.x,
                self.x + self.width.saturating_sub(size.width) as i32,
            ),
            y.clamp(
                self.y,
                self.y + self.height.saturating_sub(size.height) as i32,
            ),
        )
    }
}

pub fn load(path: &std::path::Path) -> Option<RememberedWindow> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

pub fn save(path: &std::path::Path, state: &RememberedWindow) -> std::io::Result<()> {
    use std::io::Write;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("window-state.json");
    let temp = path.with_file_name(format!(".{file_name}.{}.tmp", uuid::Uuid::new_v4()));
    let bytes = serde_json::to_vec(state)?;
    let result = (|| {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_budget_uses_work_area_origin_dpi_and_keeps_small_budgets() {
        let area = WorkArea {
            x: -2560,
            y: -200,
            width: 2560,
            height: 1400,
            scale: 2.0,
        };
        let (position, height) = area.search_layout(PhysicalPosition::new(-2000, 800), 1440);
        assert_eq!(position, PhysicalPosition::new(-2000, 800));
        assert_eq!(height, 133.0);
        let (position, height) = area.search_layout(PhysicalPosition::new(9999, 9999), 1440);
        assert_eq!(position, PhysicalPosition::new(-1440, 1084));
        assert_eq!(height, 0.0);
        let (_, height) = area.search_layout(PhysicalPosition::new(-2000, -200), 1440);
        assert_eq!(height, 633.0);
    }

    #[test]
    fn negative_coordinates_and_target_dpi_use_physical_pixels() {
        let area = WorkArea {
            x: -2560,
            y: -200,
            width: 2560,
            height: 1400,
            scale: 2.0,
        };
        let size = area.fit_size(720.0, 500.0);
        assert_eq!(size, PhysicalSize::new(1440, 1000));
        assert_eq!(
            area.position(size, None, 120),
            PhysicalPosition::new(-2000, 40)
        );
    }

    #[test]
    fn centered_uses_work_area_origin_and_window_frame() {
        let area = WorkArea {
            x: -1920,
            y: -100,
            width: 1920,
            height: 1080,
            scale: 1.0,
        };
        assert_eq!(
            area.centered(PhysicalSize::new(1200, 800)),
            PhysicalPosition::new(-1560, 40)
        );
    }

    #[test]
    fn default_positions_stay_centered_with_a_fixed_logical_top_offset() {
        let area = WorkArea {
            x: 1920,
            y: 48,
            width: 2560,
            height: 1400,
            scale: 1.5,
        };
        for height in [400, 620] {
            let size = area.fit_size(720.0, height as f64);
            assert_eq!(
                area.position(size, None, 120),
                PhysicalPosition::new(2660, 228)
            );
            assert_eq!(
                area.position(size, None, 200),
                PhysicalPosition::new(2660, 348)
            );
        }
    }

    #[test]
    fn small_screens_and_stale_positions_remain_in_the_work_area() {
        let area = WorkArea {
            x: -320,
            y: 0,
            width: 320,
            height: 240,
            scale: 1.5,
        };
        let size = area.fit_size(720.0, 620.0);
        assert!(size.width <= 320 && size.height <= 240);
        let saved = RememberedWindow {
            x: 9999,
            y: -9999,
            monitor: None,
            origin_x: 0,
            origin_y: 0,
            scale: 1.0,
        };
        let position = area.position(size, Some(&saved), 120);
        assert!(position.x >= -320 && position.x + size.width as i32 <= 0);
        assert!(position.y >= 0 && position.y + size.height as i32 <= 240);
        let position = area.position(size, None, 2000);
        assert_eq!(position.x, -320 + (320 - size.width as i32) / 2);
        assert_eq!(position.y + size.height as i32, 240);
    }

    #[test]
    fn remembered_offsets_survive_dpi_and_monitor_origin_changes() {
        let area = WorkArea {
            x: 1920,
            y: 0,
            width: 3840,
            height: 2160,
            scale: 2.0,
        };
        let saved = RememberedWindow {
            x: -1800,
            y: 200,
            monitor: Some("screen".into()),
            origin_x: -1920,
            origin_y: 0,
            scale: 1.0,
        };
        assert_eq!(
            area.position(PhysicalSize::new(1440, 600), Some(&saved), 120),
            PhysicalPosition::new(2160, 400)
        );
    }

    #[test]
    fn cursor_hit_test_maps_logical_points_per_monitor() {
        let retina = WorkArea {
            x: -2560,
            y: -200,
            width: 2560,
            height: 1400,
            scale: 2.0,
        };
        // macOS 光标是全局逻辑点：工作区换算为 (-1280..0, -100..600)。
        assert!(retina.contains_point(-1000.0, 100.0, 2.0));
        assert!(!retina.contains_point(-2000.0, 100.0, 2.0));
        // Windows/Linux 光标与工作区同为物理像素。
        assert!(retina.contains_point(-2000.0, 100.0, 1.0));
        assert!(!retina.contains_point(10.0, 100.0, 1.0));
        // 中心距离与命中使用同一坐标空间，供非工作区的最近屏幕兜底。
        assert_eq!(retina.center_distance(-640.0, 250.0, 2.0), 0.0);
        assert_eq!(retina.center_distance(-1280.0, 500.0, 1.0), 0.0);
    }

    #[test]
    fn memory_is_saved_and_restored_from_a_separate_json_file() {
        let path =
            std::env::temp_dir().join(format!("sol-window-state-{}.json", std::process::id()));
        let saved = RememberedWindow {
            x: -800,
            y: 120,
            monitor: Some("screen".into()),
            origin_x: -1920,
            origin_y: 0,
            scale: 1.25,
        };
        save(&path, &saved).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.x, -800);
        assert_eq!(loaded.monitor, saved.monitor);
        assert_eq!(loaded.scale, 1.25);
        let _ = std::fs::remove_file(path);
    }
}
