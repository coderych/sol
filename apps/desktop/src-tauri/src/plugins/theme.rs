use crate::state::AppState;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::OnceLock};
use tauri::{AppHandle, Manager, Runtime, Theme as Appearance, webview::Color};

// 与宿主 CSS 使用同一份令牌；只读取该文件中的根、深色和 Tailwind 令牌声明。
const CSS: &str = include_str!("../../../../../packages/ui/src/styles/index.css");
type Tokens = BTreeMap<String, String>;
static TOKENS: OnceLock<(Tokens, Tokens)> = OnceLock::new();

fn tokens() -> &'static (Tokens, Tokens) {
    TOKENS.get_or_init(|| {
        let mut css = CSS.to_string();
        while let Some(start) = css.find("/*") {
            let Some(rel_end) = css[start..].find("*/") else {
                css.truncate(start);
                break;
            };
            let end = start + rel_end + 2;
            css.replace_range(start..end, "");
        }
        let mut light = Tokens::new();
        let mut dark = Tokens::new();
        for block in css.split('}') {
            let Some((selector, declarations)) = block.rsplit_once('{') else {
                continue;
            };
            let target = match selector.trim() {
                ":root" => &mut light,
                ".dark" => &mut dark,
                selector if selector.ends_with("@theme inline") => &mut light,
                _ => continue,
            };
            for declaration in declarations.split(';') {
                if let Some((name, value)) = declaration.trim().split_once(':')
                    && name.starts_with("--")
                {
                    target.insert(name.trim().into(), value.trim().into());
                }
            }
        }
        let mut merged = light.clone();
        merged.extend(dark);
        (light, merged)
    })
}

pub struct Theme {
    pub snapshot: Value,
    pub tokens: Tokens,
    pub background: Color,
}

impl Theme {
    pub fn payload(&self) -> Value {
        json!({"snapshot":self.snapshot,"tokens":self.tokens})
    }
}

fn parse_hex_color(raw: &str) -> Option<Color> {
    let hex = raw.trim().strip_prefix('#')?;
    match hex.len() {
        3 => {
            let nibble = |i| u8::from_str_radix(&hex[i..i + 1], 16).ok().map(|v| v * 17);
            Some(Color(nibble(0)?, nibble(1)?, nibble(2)?, 255))
        }
        6 | 8 => {
            let byte = |i| u8::from_str_radix(&hex[i..i + 2], 16).ok();
            Some(Color(byte(0)?, byte(2)?, byte(4)?, 255))
        }
        _ => None,
    }
}

fn resolve(mode: &str, system: Appearance, animations: bool) -> Theme {
    let dark = mode == "dark" || (mode == "system" && system == Appearance::Dark);
    let tokens = if dark { &tokens().1 } else { &tokens().0 }.clone();
    let fallback = if dark {
        Color(24, 24, 27, 255)
    } else {
        Color(255, 255, 255, 255)
    };
    let background = tokens
        .get("--background")
        .and_then(|v| parse_hex_color(v))
        .unwrap_or(fallback);
    Theme {
        snapshot: json!({"appearance":if dark {"dark"} else {"light"},"reducedMotion":!animations,"fontScale":1}),
        background,
        tokens,
    }
}

pub fn current<R: Runtime>(app: &AppHandle<R>, system: Option<Appearance>) -> Theme {
    let settings = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .clone();
    let system = if settings.theme == "system" {
        system
            .or_else(|| {
                app.get_window("main")
                    .and_then(|window| window.theme().ok())
            })
            .unwrap_or(Appearance::Light)
    } else {
        Appearance::Light
    };
    resolve(&settings.theme, system, settings.animations_enabled)
}

pub fn refresh<R: Runtime>(app: &AppHandle<R>, system: Option<Appearance>) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let theme = current(app, system);
    let entries: Vec<_> = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|session| !session.idle.disposing)
        .filter_map(|session| {
            session
                .webview
                .clone()
                .map(|label| (label, session.window.clone()))
        })
        .collect();
    let script = format!("globalThis.__SOL_APPLY_THEME__({});", theme.payload());
    for (label, window) in entries {
        if let Some(view) = app.get_webview(&label) {
            let background = Color(0, 0, 0, 0);
            if view.set_background_color(Some(background)).is_err() || view.eval(&script).is_err() {
                log::warn!("插件主题更新失败：{label}");
            }
            if window != "main"
                && let Some(window) = app.get_window(&window)
            {
                let background = if window.label().starts_with("plugin-window-") {
                    tauri::webview::Color(0, 0, 0, 0)
                } else {
                    theme.background
                };
                let _ = window.set_background_color(Some(background));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_tokens_keep_all_colors_fonts_and_geometry() {
        let light = resolve("light", Appearance::Dark, true);
        let dark = resolve("system", Appearance::Dark, false);
        assert_eq!(light.background, Color(251, 252, 252, 255));
        assert_eq!(dark.background, Color(67, 68, 68, 255));
        assert_eq!(
            light.tokens.keys().collect::<Vec<_>>(),
            dark.tokens.keys().collect::<Vec<_>>()
        );
        assert_eq!(dark.tokens["--border"], "rgb(255 255 255 / 12%)");
        assert_eq!(dark.tokens["--color-background"], "var(--background)");
        assert_eq!(dark.tokens["--card-radius"], "10px");
        assert!(dark.tokens["--font-sans"].contains("Microsoft YaHei UI"));
        assert_eq!(dark.snapshot["reducedMotion"], true);
        assert_eq!(
            resolve("dark", Appearance::Light, true).snapshot["appearance"],
            "dark"
        );
        assert_eq!(
            resolve("system", Appearance::Light, true).snapshot["appearance"],
            "light"
        );
    }
}
