use super::{bridge, sessions::Session};
use crate::error::{HostError, HostResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Monitor};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayInfo {
    pub id: String,
    pub name: String,
    pub primary: bool,
    pub bounds: Rect,
    pub work_area: Rect,
    pub scale_factor: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug)]
struct RawMonitor {
    id: String,
    name: String,
    primary: bool,
    physical_bounds: Rect,
    physical_work_area: Rect,
    scale_factor: f64,
}

#[derive(Clone, Debug)]
struct DisplayLayout {
    info: DisplayInfo,
    physical_bounds: Rect,
}

fn raw_from_monitor(
    monitor: &Monitor,
    index: usize,
    primary_key: Option<(i32, i32, u32, u32)>,
) -> RawMonitor {
    let scale = monitor.scale_factor().max(1.0);
    let pos = monitor.position();
    let size = monitor.size();
    let work = monitor.work_area();
    let name = monitor
        .name()
        .cloned()
        .unwrap_or_else(|| format!("Display {}", index + 1));
    let primary = primary_key.is_some_and(|key| key == (pos.x, pos.y, size.width, size.height))
        || (primary_key.is_none() && index == 0);
    RawMonitor {
        id: format!("display-{index}"),
        name,
        primary,
        physical_bounds: Rect {
            x: pos.x as f64,
            y: pos.y as f64,
            width: size.width as f64,
            height: size.height as f64,
        },
        physical_work_area: Rect {
            x: work.position.x as f64,
            y: work.position.y as f64,
            width: work.size.width as f64,
            height: work.size.height as f64,
        },
        scale_factor: scale,
    }
}

/// 将多个物理显示器（可能混合 DPI）映射到连续的逻辑 DIP 虚拟桌面坐标系，
/// 并保留每个显示器的真实物理矩形用于精确的 screen <-> DIP 坐标换算。
/// macOS 上 tao 已把每个显示器的全局逻辑原点分别乘以各自缩放因子，因此可直接按各自缩放还原。
fn build_layouts(raw: &[RawMonitor], independent_logical_origins: bool) -> Vec<DisplayLayout> {
    if raw.is_empty() {
        return Vec::new();
    }
    let primary_idx = raw.iter().position(|m| m.primary).unwrap_or(0);
    let primary_scale = raw[primary_idx].scale_factor;
    let uniform_scale = raw
        .iter()
        .all(|m| (m.scale_factor - primary_scale).abs() < f64::EPSILON);

    let mut logical_origins: Vec<Option<Point>> = vec![None; raw.len()];
    if independent_logical_origins || uniform_scale {
        for (i, m) in raw.iter().enumerate() {
            logical_origins[i] = Some(Point {
                x: m.physical_bounds.x / m.scale_factor,
                y: m.physical_bounds.y / m.scale_factor,
            });
        }
    } else {
        let p = &raw[primary_idx];
        logical_origins[primary_idx] = Some(Point {
            x: p.physical_bounds.x / p.scale_factor,
            y: p.physical_bounds.y / p.scale_factor,
        });

        let mut progress = true;
        while progress {
            progress = false;
            for i in 0..raw.len() {
                if logical_origins[i].is_some() {
                    continue;
                }
                let candidate = &raw[i];
                let cand_dip_w = candidate.physical_bounds.width / candidate.scale_factor;
                let cand_dip_h = candidate.physical_bounds.height / candidate.scale_factor;

                for (j, anchor) in raw.iter().enumerate() {
                    let Some(anchor_dip) = logical_origins[j] else {
                        continue;
                    };
                    let anchor_dip_w = anchor.physical_bounds.width / anchor.scale_factor;
                    let anchor_dip_h = anchor.physical_bounds.height / anchor.scale_factor;
                    let ap = anchor.physical_bounds;
                    let cp = candidate.physical_bounds;
                    const EDGE_EPS: f64 = 2.0;

                    if (cp.x - (ap.x + ap.width)).abs() <= EDGE_EPS {
                        // candidate 在 anchor 右侧
                        logical_origins[i] = Some(Point {
                            x: anchor_dip.x + anchor_dip_w,
                            y: anchor_dip.y + (cp.y - ap.y) / anchor.scale_factor,
                        });
                        progress = true;
                        break;
                    } else if ((cp.x + cp.width) - ap.x).abs() <= EDGE_EPS {
                        // candidate 在 anchor 左侧
                        logical_origins[i] = Some(Point {
                            x: anchor_dip.x - cand_dip_w,
                            y: anchor_dip.y + (cp.y - ap.y) / anchor.scale_factor,
                        });
                        progress = true;
                        break;
                    } else if (cp.y - (ap.y + ap.height)).abs() <= EDGE_EPS {
                        // candidate 在 anchor 下方
                        logical_origins[i] = Some(Point {
                            x: anchor_dip.x + (cp.x - ap.x) / anchor.scale_factor,
                            y: anchor_dip.y + anchor_dip_h,
                        });
                        progress = true;
                        break;
                    } else if ((cp.y + cp.height) - ap.y).abs() <= EDGE_EPS {
                        // candidate 在 anchor 上方
                        logical_origins[i] = Some(Point {
                            x: anchor_dip.x + (cp.x - ap.x) / anchor.scale_factor,
                            y: anchor_dip.y - cand_dip_h,
                        });
                        progress = true;
                        break;
                    }
                }
            }
        }

        // 未直接贴边时的回退：相对主显示器原点按主缩放比例换算
        let p_phys = raw[primary_idx].physical_bounds;
        let p_dip = logical_origins[primary_idx].unwrap_or(Point { x: 0.0, y: 0.0 });
        for (i, m) in raw.iter().enumerate() {
            if logical_origins[i].is_none() {
                logical_origins[i] = Some(Point {
                    x: p_dip.x + (m.physical_bounds.x - p_phys.x) / primary_scale,
                    y: p_dip.y + (m.physical_bounds.y - p_phys.y) / primary_scale,
                });
            }
        }
    }

    raw.iter()
        .enumerate()
        .map(|(i, m)| {
            let origin = logical_origins[i].unwrap_or(Point { x: 0.0, y: 0.0 });
            let scale = m.scale_factor;
            let bounds = Rect {
                x: origin.x,
                y: origin.y,
                width: m.physical_bounds.width / scale,
                height: m.physical_bounds.height / scale,
            };
            let work_area = Rect {
                x: origin.x + (m.physical_work_area.x - m.physical_bounds.x) / scale,
                y: origin.y + (m.physical_work_area.y - m.physical_bounds.y) / scale,
                width: m.physical_work_area.width / scale,
                height: m.physical_work_area.height / scale,
            };
            DisplayLayout {
                info: DisplayInfo {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    primary: m.primary,
                    bounds,
                    work_area,
                    scale_factor: scale,
                },
                physical_bounds: m.physical_bounds,
            }
        })
        .collect()
}

fn all_layouts(app: &AppHandle) -> HostResult<Vec<DisplayLayout>> {
    let primary_key = app.primary_monitor().ok().flatten().map(|m| {
        let pos = m.position();
        let size = m.size();
        (pos.x, pos.y, size.width, size.height)
    });
    let monitors = app
        .available_monitors()
        .map_err(|_| HostError::new("IO_ERROR", "无法枚举显示器"))?;
    if monitors.is_empty() {
        return Err(HostError::new("TARGET_UNAVAILABLE", "未检测到可用显示器"));
    }
    let raw: Vec<RawMonitor> = monitors
        .iter()
        .enumerate()
        .map(|(i, m)| raw_from_monitor(m, i, primary_key))
        .collect();
    Ok(build_layouts(&raw, cfg!(target_os = "macos")))
}

fn all_displays(app: &AppHandle) -> HostResult<Vec<DisplayInfo>> {
    Ok(all_layouts(app)?
        .into_iter()
        .map(|layout| layout.info)
        .collect())
}

fn layout_for_physical_point(layouts: &[DisplayLayout], point: Point) -> &DisplayLayout {
    layouts
        .iter()
        .find(|l| {
            let r = l.physical_bounds;
            point.x >= r.x && point.x < r.x + r.width && point.y >= r.y && point.y < r.y + r.height
        })
        .or_else(|| {
            layouts.iter().min_by(|a, b| {
                let da = distance_sq(a.physical_bounds, point);
                let db = distance_sq(b.physical_bounds, point);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
        })
        .unwrap_or(&layouts[0])
}

fn layout_for_physical_rect(layouts: &[DisplayLayout], rect: Rect) -> &DisplayLayout {
    let best = layouts.iter().max_by(|a, b| {
        let ia = intersection_area(a.physical_bounds, rect);
        let ib = intersection_area(b.physical_bounds, rect);
        ia.partial_cmp(&ib).unwrap_or(std::cmp::Ordering::Equal)
    });
    if let Some(found) = best
        && intersection_area(found.physical_bounds, rect) > 0.0
    {
        return found;
    }
    let center = Point {
        x: rect.x + rect.width / 2.0,
        y: rect.y + rect.height / 2.0,
    };
    layout_for_physical_point(layouts, center)
}

fn layout_for_dip_point(layouts: &[DisplayLayout], point: Point) -> &DisplayLayout {
    layouts
        .iter()
        .min_by(|a, b| {
            let da = distance_sq(a.info.bounds, point);
            let db = distance_sq(b.info.bounds, point);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(&layouts[0])
}

fn layout_for_dip_rect(layouts: &[DisplayLayout], rect: Rect) -> &DisplayLayout {
    let best = layouts.iter().max_by(|a, b| {
        let ia = intersection_area(a.info.bounds, rect);
        let ib = intersection_area(b.info.bounds, rect);
        ia.partial_cmp(&ib).unwrap_or(std::cmp::Ordering::Equal)
    });
    if let Some(found) = best
        && intersection_area(found.info.bounds, rect) > 0.0
    {
        return found;
    }
    let center = Point {
        x: rect.x + rect.width / 2.0,
        y: rect.y + rect.height / 2.0,
    };
    layout_for_dip_point(layouts, center)
}

fn screen_to_dip_point(layouts: &[DisplayLayout], point: Point) -> Point {
    let layout = layout_for_physical_point(layouts, point);
    let scale = layout.info.scale_factor;
    Point {
        x: layout.info.bounds.x + (point.x - layout.physical_bounds.x) / scale,
        y: layout.info.bounds.y + (point.y - layout.physical_bounds.y) / scale,
    }
}

fn dip_to_screen_point(layouts: &[DisplayLayout], point: Point) -> Point {
    let layout = layout_for_dip_point(layouts, point);
    let scale = layout.info.scale_factor;
    Point {
        x: (layout.physical_bounds.x + (point.x - layout.info.bounds.x) * scale).round(),
        y: (layout.physical_bounds.y + (point.y - layout.info.bounds.y) * scale).round(),
    }
}

fn screen_to_dip_rect(layouts: &[DisplayLayout], rect: Rect) -> Rect {
    let layout = layout_for_physical_rect(layouts, rect);
    let scale = layout.info.scale_factor;
    Rect {
        x: layout.info.bounds.x + (rect.x - layout.physical_bounds.x) / scale,
        y: layout.info.bounds.y + (rect.y - layout.physical_bounds.y) / scale,
        width: rect.width / scale,
        height: rect.height / scale,
    }
}

fn dip_to_screen_rect(layouts: &[DisplayLayout], rect: Rect) -> Rect {
    let layout = layout_for_dip_rect(layouts, rect);
    let scale = layout.info.scale_factor;
    Rect {
        x: (layout.physical_bounds.x + (rect.x - layout.info.bounds.x) * scale).round(),
        y: (layout.physical_bounds.y + (rect.y - layout.info.bounds.y) * scale).round(),
        width: (rect.width * scale).round(),
        height: (rect.height * scale).round(),
    }
}

fn cursor_point(app: &AppHandle) -> HostResult<Point> {
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        let (x, y) = crate::platform::cursor_logical_point()
            .ok_or_else(|| HostError::new("IO_ERROR", "无法读取鼠标指针位置"))?;
        Ok(Point { x, y })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let pos = app
            .cursor_position()
            .map_err(|_| HostError::new("IO_ERROR", "无法读取鼠标指针位置"))?;
        let layouts = all_layouts(app)?;
        Ok(screen_to_dip_point(&layouts, Point { x: pos.x, y: pos.y }))
    }
}

fn nearest_display(displays: &[DisplayInfo], point: Point) -> DisplayInfo {
    displays
        .iter()
        .min_by(|a, b| {
            let da = distance_sq(a.bounds, point);
            let db = distance_sq(b.bounds, point);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .cloned()
        .unwrap_or_else(|| displays[0].clone())
}

fn distance_sq(r: Rect, p: Point) -> f64 {
    let dx = if p.x < r.x {
        r.x - p.x
    } else if p.x > r.x + r.width {
        p.x - (r.x + r.width)
    } else {
        0.0
    };
    let dy = if p.y < r.y {
        r.y - p.y
    } else if p.y > r.y + r.height {
        p.y - (r.y + r.height)
    } else {
        0.0
    };
    dx * dx + dy * dy
}

fn matching_display(displays: &[DisplayInfo], rect: Rect) -> DisplayInfo {
    let best = displays.iter().max_by(|a, b| {
        let ia = intersection_area(a.bounds, rect);
        let ib = intersection_area(b.bounds, rect);
        ia.partial_cmp(&ib).unwrap_or(std::cmp::Ordering::Equal)
    });
    if let Some(found) = best
        && intersection_area(found.bounds, rect) > 0.0
    {
        return found.clone();
    }
    nearest_display(
        displays,
        Point {
            x: rect.x + rect.width / 2.0,
            y: rect.y + rect.height / 2.0,
        },
    )
}

fn intersection_area(a: Rect, b: Rect) -> f64 {
    let x1 = a.x.max(b.x);
    let y1 = a.y.max(b.y);
    let x2 = (a.x + a.width).min(b.x + b.width);
    let y2 = (a.y + a.height).min(b.y + b.height);
    (x2 - x1).max(0.0) * (y2 - y1).max(0.0)
}

pub async fn execute(
    app: &AppHandle,
    _session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let params = &request.params;
    match request.method.as_str() {
        "screen.getDisplays" => Ok(json!(all_displays(app)?)),
        "screen.getPrimaryDisplay" => {
            let displays = all_displays(app)?;
            let primary = displays
                .iter()
                .find(|d| d.primary)
                .cloned()
                .unwrap_or_else(|| displays[0].clone());
            Ok(json!(primary))
        }
        "screen.getCursorPoint" => Ok(json!(cursor_point(app)?)),
        "screen.getDisplayNearestPoint" => {
            let point: Point = serde_json::from_value(params["point"].clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "point 参数无效"))?;
            let displays = all_displays(app)?;
            Ok(json!(nearest_display(&displays, point)))
        }
        "screen.getDisplayMatching" => {
            let rect: Rect = serde_json::from_value(params["rect"].clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "rect 参数无效"))?;
            let displays = all_displays(app)?;
            Ok(json!(matching_display(&displays, rect)))
        }
        "screen.screenToDipPoint" => {
            let point: Point = serde_json::from_value(params["point"].clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "point 参数无效"))?;
            let layouts = all_layouts(app)?;
            Ok(json!(screen_to_dip_point(&layouts, point)))
        }
        "screen.dipToScreenPoint" => {
            let point: Point = serde_json::from_value(params["point"].clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "point 参数无效"))?;
            let layouts = all_layouts(app)?;
            Ok(json!(dip_to_screen_point(&layouts, point)))
        }
        "screen.screenToDipRect" => {
            let rect: Rect = serde_json::from_value(params["rect"].clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "rect 参数无效"))?;
            let layouts = all_layouts(app)?;
            Ok(json!(screen_to_dip_rect(&layouts, rect)))
        }
        "screen.dipToScreenRect" => {
            let rect: Rect = serde_json::from_value(params["rect"].clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "rect 参数无效"))?;
            let layouts = all_layouts(app)?;
            Ok(json!(dip_to_screen_rect(&layouts, rect)))
        }
        _ => Err(HostError::new("NOT_FOUND", "未知屏幕接口")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_dpi_monitors_convert_points_and_rects_without_overlap() {
        let layouts = build_layouts(
            &[
                RawMonitor {
                    id: "display-0".into(),
                    name: "Primary".into(),
                    primary: true,
                    physical_bounds: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1920.0,
                        height: 1080.0,
                    },
                    physical_work_area: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1920.0,
                        height: 1040.0,
                    },
                    scale_factor: 1.0,
                },
                RawMonitor {
                    id: "display-1".into(),
                    name: "HiDPI".into(),
                    primary: false,
                    physical_bounds: Rect {
                        x: 1920.0,
                        y: 0.0,
                        width: 3840.0,
                        height: 2160.0,
                    },
                    physical_work_area: Rect {
                        x: 1920.0,
                        y: 0.0,
                        width: 3840.0,
                        height: 2080.0,
                    },
                    scale_factor: 2.0,
                },
            ],
            false,
        );

        assert_eq!(layouts[1].info.bounds.x, 1920.0);
        assert_eq!(layouts[1].info.bounds.width, 1920.0);
        assert_eq!(layouts[1].info.work_area.height, 1040.0);

        let phys_rect = Rect {
            x: 2120.0,
            y: 200.0,
            width: 800.0,
            height: 600.0,
        };
        let dip_rect = screen_to_dip_rect(&layouts, phys_rect);
        assert_eq!(
            dip_rect,
            Rect {
                x: 2020.0,
                y: 100.0,
                width: 400.0,
                height: 300.0,
            }
        );
        assert_eq!(dip_to_screen_rect(&layouts, dip_rect), phys_rect);

        let phys_pt = Point {
            x: 2920.0,
            y: 400.0,
        };
        let dip_pt = screen_to_dip_point(&layouts, phys_pt);
        assert_eq!(
            dip_pt,
            Point {
                x: 2420.0,
                y: 200.0
            }
        );
        assert_eq!(dip_to_screen_point(&layouts, dip_pt), phys_pt);
    }

    #[test]
    fn macos_independent_scaled_origins_recover_logical_bounds_and_match_physical() {
        // macOS 上 tao 将每个显示器的逻辑原点乘以各自 scale_factor（1x 主屏旁接 2x 副屏）
        let layouts = build_layouts(
            &[
                RawMonitor {
                    id: "display-0".into(),
                    name: "External".into(),
                    primary: true,
                    physical_bounds: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1920.0,
                        height: 1080.0,
                    },
                    physical_work_area: Rect {
                        x: 0.0,
                        y: 25.0,
                        width: 1920.0,
                        height: 1055.0,
                    },
                    scale_factor: 1.0,
                },
                RawMonitor {
                    id: "display-1".into(),
                    name: "Built-in".into(),
                    primary: false,
                    physical_bounds: Rect {
                        x: 3840.0,
                        y: 496.0,
                        width: 2560.0,
                        height: 1664.0,
                    },
                    physical_work_area: Rect {
                        x: 3840.0,
                        y: 570.0,
                        width: 2560.0,
                        height: 1590.0,
                    },
                    scale_factor: 2.0,
                },
            ],
            true,
        );

        assert_eq!(
            layouts[1].info.bounds,
            Rect {
                x: 1920.0,
                y: 248.0,
                width: 1280.0,
                height: 832.0,
            }
        );
        assert_eq!(
            dip_to_screen_rect(&layouts, layouts[1].info.bounds),
            layouts[1].physical_bounds
        );
    }
}
