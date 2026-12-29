use super::GhRelease;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum PreSegment {
    Num(u64),
    Text(String),
}

pub fn version_tuple(v: &str) -> (Vec<u64>, bool, Vec<PreSegment>) {
    let clean = v.trim_start_matches('v');
    let mut split = clean.splitn(2, '-');
    let main_part = split.next().unwrap_or(clean);
    let pre_part = split.next();
    let mut parts: Vec<u64> = main_part
        .split('.')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    while parts.len() > 1 && parts.last() == Some(&0) {
        parts.pop();
    }
    let mut pre_segs = Vec::new();
    if let Some(pre) = pre_part {
        let mut buf = String::new();
        let mut is_digits: Option<bool> = None;
        for ch in pre.chars() {
            if !ch.is_ascii_alphanumeric() {
                if !buf.is_empty() {
                    if is_digits == Some(true) {
                        if let Ok(n) = buf.parse::<u64>() {
                            pre_segs.push(PreSegment::Num(n));
                        }
                    } else {
                        pre_segs.push(PreSegment::Text(buf.to_ascii_lowercase()));
                    }
                    buf.clear();
                    is_digits = None;
                }
                continue;
            }
            let d = ch.is_ascii_digit();
            if let Some(prev_d) = is_digits {
                if prev_d != d && !buf.is_empty() {
                    if prev_d {
                        if let Ok(n) = buf.parse::<u64>() {
                            pre_segs.push(PreSegment::Num(n));
                        }
                    } else {
                        pre_segs.push(PreSegment::Text(buf.to_ascii_lowercase()));
                    }
                    buf.clear();
                }
            }
            is_digits = Some(d);
            buf.push(ch);
        }
        if !buf.is_empty() {
            if is_digits == Some(true) {
                if let Ok(n) = buf.parse::<u64>() {
                    pre_segs.push(PreSegment::Num(n));
                }
            } else {
                pre_segs.push(PreSegment::Text(buf.to_ascii_lowercase()));
            }
        }
    }
    (parts, pre_part.is_none(), pre_segs)
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    version_tuple(latest) > version_tuple(current)
}

/// Первые строки release notes (список изменений) для UI.
pub(super) fn notes_lines(body: &str, max: usize) -> Vec<String> {
    body.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with("<!--"))
        // Срезаем только маркер списка; markdown-выделение (**жирный**) не трогаем.
        .map(|l| {
            l.strip_prefix("- ")
                .or_else(|| l.strip_prefix("* "))
                .unwrap_or(l)
                .trim()
                .to_string()
        })
        .filter(|l| !l.is_empty())
        .take(max)
        .collect()
}

pub fn extract_notes_from_markdown(text: &str, tag: &str) -> String {
    let clean_tag = tag.trim_start_matches('v');
    let v_tag = format!("v{clean_tag}");
    let mut lines = Vec::new();
    let mut in_section = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("### ") || t.starts_with("## ") {
            if in_section {
                break;
            }
            let heading_ver = t
                .trim_start_matches('#')
                .split_whitespace()
                .next()
                .unwrap_or("");
            if heading_ver == v_tag || heading_ver == tag {
                in_section = true;
            }
            continue;
        }
        if in_section && (t.starts_with("- ") || t.starts_with("* ")) {
            lines.push(t[2..].trim().to_string());
        }
    }
    // Если точный тег не найден, берём самую верхнюю секцию ### v... или ## v...
    if lines.is_empty() {
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with("### ") || t.starts_with("## ") {
                if in_section {
                    break;
                }
                if t.contains("v1.") || t.contains("v2.") {
                    in_section = true;
                }
                continue;
            }
            if in_section && (t.starts_with("- ") || t.starts_with("* ")) {
                lines.push(t[2..].trim().to_string());
            }
        }
    }
    lines.join("\n")
}

/// Извлекает теги релизов из GitHub Atom feed (`/releases.atom`), включая pre-release.
pub fn parse_releases_atom_tags(xml: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let marker = "/releases/tag/";
    let mut rest = xml;
    while let Some(pos) = rest.find(marker) {
        let after = &rest[pos + marker.len()..];
        let end = after
            .find(|c: char| c == '"' || c == '\'' || c == '<' || c.is_whitespace())
            .unwrap_or(after.len());
        let tag = after[..end].trim().to_string();
        if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
        rest = &after[end..];
    }
    tags
}

/// Отсеивает draft, а для stable-канала — также prerelease.
pub fn select_best_release(list: Vec<GhRelease>, include_beta: bool) -> Option<GhRelease> {
    list.into_iter()
        .filter(|r| !r.draft && (include_beta || !r.prerelease))
        .max_by(|a, b| version_tuple(&a.tag_name).cmp(&version_tuple(&b.tag_name)))
}
