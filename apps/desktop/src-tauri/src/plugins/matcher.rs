use std::net::IpAddr;

use serde::Deserialize;

use super::ResolvedCommand;
use super::manifest::{KeywordType, MatchRule};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchInput {
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub input_kinds: Vec<String>,
    #[serde(default)]
    pub has_input: bool,
    pub text: Option<String>,
    pub image: Option<ImageFacts>,
    #[serde(default)]
    pub files: Vec<FileFacts>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageFacts {
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileFacts {
    pub kind: String,
    pub name: String,
}

/// 关键词与内容规则只筛选候选；不执行 handler，也不改写原始 query。
pub fn score(command: &ResolvedCommand, input: &MatchInput) -> Option<u32> {
    let query = input.query.trim().to_lowercase();
    let keyword_score = keyword_score(command, &query);
    let rule_score = rules_score(command, input, &query);
    if keyword_score.is_none() && rule_score.is_none() {
        return None;
    }
    if query.is_empty() && !input.has_input {
        return None;
    }
    let mut total = keyword_score.unwrap_or(0).max(rule_score.unwrap_or(0));
    if keyword_score.is_some() && rule_score.is_some() {
        total += 100;
    }
    Some(total)
}

fn keyword_score(command: &ResolvedCommand, query: &str) -> Option<u32> {
    if query.is_empty() {
        return None;
    }
    let mut best: Option<u32> = None;
    for keyword in &command.keywords {
        let name = keyword.name.trim().to_lowercase();
        if name.is_empty() {
            continue;
        }
        let score = match keyword.keyword_type {
            KeywordType::Exact if name == query => 1000,
            KeywordType::Prefix if name.starts_with(query) => 900,
            KeywordType::Fuzzy if name.contains(query) || query.contains(&name) => 650,
            KeywordType::Regexp => match super::manifest::compile_regex(&keyword.name) {
                Ok(regex) if regex.is_match(query) => 850,
                _ => 0,
            },
            _ => 0,
        };
        if score > 0 {
            best = Some(best.unwrap_or(0).max(score));
        }
    }
    let name = command.info.name.to_lowercase();
    if name.starts_with(query) {
        best = Some(best.unwrap_or(0).max(720));
    } else if name.contains(query) {
        best = Some(best.unwrap_or(0).max(560));
    }
    best
}

fn rules_score(command: &ResolvedCommand, input: &MatchInput, query: &str) -> Option<u32> {
    if command.matches.is_empty() {
        return None;
    }
    let text = input.text.as_deref().unwrap_or(query);
    for rule in &command.matches {
        match rule {
            MatchRule::Text {
                min_length,
                max_length,
                regexp,
                format,
            } => {
                if !input.has_input && query.is_empty() {
                    return None;
                }
                if !input.input_kinds.iter().any(|kind| kind == "text") && query.is_empty() {
                    return None;
                }
                let length = text.chars().count();
                if min_length.is_some_and(|min| length < min)
                    || max_length.is_some_and(|max| length > max)
                {
                    return None;
                }
                if let Some(regexp) = regexp {
                    let regex = super::manifest::compile_regex(regexp).ok()?;
                    if !regex.is_match(text) {
                        return None;
                    }
                }
                if format.as_deref() == Some("ip") && text.trim().parse::<IpAddr>().is_err() {
                    return None;
                }
            }
            MatchRule::Image {
                mime_types,
                min_width,
                min_height,
                max_width,
                max_height,
            } => {
                let Some(image) = &input.image else {
                    return None;
                };
                if let Some(types) = mime_types
                    && !types.iter().any(|mime| mime == &image.mime_type)
                {
                    return None;
                }
                if min_width.is_some_and(|min| image.width < min)
                    || min_height.is_some_and(|min| image.height < min)
                    || max_width.is_some_and(|max| image.width > max)
                    || max_height.is_some_and(|max| image.height > max)
                {
                    return None;
                }
            }
            MatchRule::File {
                extensions,
                max_count,
            } => {
                let files: Vec<&FileFacts> = input
                    .files
                    .iter()
                    .filter(|file| file.kind == "file")
                    .collect();
                if files.is_empty() || max_count.is_some_and(|max| files.len() > max) {
                    return None;
                }
                if let Some(extensions) = extensions
                    && !files.iter().all(|file| {
                        let extension = std::path::Path::new(&file.name)
                            .extension()
                            .and_then(|extension| extension.to_str())
                            .unwrap_or("");
                        extensions
                            .iter()
                            .any(|allowed| allowed.eq_ignore_ascii_case(extension))
                    })
                {
                    return None;
                }
            }
            MatchRule::Folder { max_count } => {
                let folders = input
                    .files
                    .iter()
                    .filter(|file| file.kind == "folder")
                    .count();
                if folders == 0 || max_count.is_some_and(|max| folders > max) {
                    return None;
                }
            }
        }
    }
    Some(500)
}
