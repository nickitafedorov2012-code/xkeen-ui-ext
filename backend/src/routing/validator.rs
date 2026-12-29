use regex_lite::Regex;
use std::sync::LazyLock;

pub(crate) fn groups_name_re() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s{2}- name: '(.+?)'\s*$").unwrap());
    &RE
}

pub(crate) fn rules_cidr_re() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*- SRC-IP-CIDR,([0-9a-fA-F\.:]+)(?:/([0-9]{1,3}))?,").unwrap());
    &RE
}

pub const GROUPS_BEGIN: &str = "# --- AUTO-DEVICE-GROUPS-BEGIN ---";
pub const GROUPS_END: &str = "# --- AUTO-DEVICE-GROUPS-END ---";
pub const RULES_BEGIN: &str = "# --- AUTO-DEVICE-RULES-BEGIN ---";
pub const RULES_END: &str = "# --- AUTO-DEVICE-RULES-END ---";

pub const WHITELIST_BEGIN: &str = "# --- AUTO-WHITELIST-BEGIN ---";
pub const WHITELIST_END: &str = "# --- AUTO-WHITELIST-END ---";
pub const QUIC_REJECT_BEGIN: &str = "# --- AUTO-QUIC-REJECT-BEGIN ---";
pub const QUIC_REJECT_END: &str = "# --- AUTO-QUIC-REJECT-END ---";
pub const QUIC_REJECT_RULE: &str = "  - AND,((NETWORK,UDP),(DST-PORT,443)),REJECT";
pub const WHITELIST_DNS_BEGIN: &str = "# --- AUTO-WHITELIST-DNS-BEGIN ---";
pub const WHITELIST_DNS_END: &str = "# --- AUTO-WHITELIST-DNS-END ---";
pub const WHITELIST_GROUP_BEGIN: &str = "# --- AUTO-WHITELIST-GROUP-BEGIN ---";
pub const WHITELIST_GROUP_END: &str = "# --- AUTO-WHITELIST-GROUP-END ---";
pub const WHITELIST_GROUP_NAME: &str = "🛡️ Whitelist";

pub const CANARY_GROUP_BEGIN: &str = "# --- AUTO-CANARY-GROUP-BEGIN ---";
pub const CANARY_GROUP_END: &str = "# --- AUTO-CANARY-GROUP-END ---";
pub const CANARY_LISTENERS_BEGIN: &str = "# --- AUTO-CANARY-LISTENERS-BEGIN ---";
pub const CANARY_LISTENERS_END: &str = "# --- AUTO-CANARY-LISTENERS-END ---";
pub const CANARY_PROBE_GROUP_NAME: &str = "🛡️ Canary Probe";
pub const CANARY_PROBE_PORT: u16 = 7894;
pub const CANARY_PROBE_LISTEN: &str = "127.0.0.1";
pub const CANARY_PROBE_INBOUND_NAME: &str = "canary-probe-in";



pub fn validate_marker_pair(yaml: &str, begin: &str, end: &str) -> Result<(), String> {
    let mut opened = false;
    let mut seen = false;
    for (index, line) in yaml.lines().enumerate() {
        let t = line.trim();
        if t == begin {
            if opened || seen {
                return Err(format!("Повторный или вложенный маркер {}, строка {}", begin, index + 1));
            }
            opened = true;
            seen = true;
        } else if t == end {
            if !opened {
                return Err(format!("Маркер {} без соответствующего BEGIN, строка {}", end, index + 1));
            }
            opened = false;
        }
    }
    if opened {
        return Err(format!("Отсутствует завершающий маркер {}", end));
    }
    Ok(())
}
pub const PROVIDER_DEFAULT_INTERVAL_SECS: u32 = 86400;
pub const PROVIDER_HEALTH_CHECK_URL: &str = "https://www.gstatic.com/generate_204";
pub const PROVIDER_HEALTH_CHECK_INTERVAL_SECS: u32 = 300;
pub const PROVIDER_HEALTH_CHECK_EXPECTED_STATUS: u16 = 204;

#[derive(Clone, Debug)]
pub struct Assignment {
    pub ip: String,
    pub name: String,
    /// None или "default" — снять назначение устройства.
    pub server: Option<String>,
}

/// 'Big PC 192_168_2_118' → '192.168.2.118'; 'DEV_aa_bb_cc_dd_ee_ff' → MAC-вид.
/// None — имя группы не кодирует устройство.
pub fn ip_key_from_group(gname: &str) -> Option<String> {
    let mut token = gname.trim().split(' ').next_back().unwrap_or("");
    if let Some(stripped) = token.strip_prefix("DEV_") {
        token = stripped;
    }
    let parts: Vec<&str> = token.split('_').collect();
    if parts.len() == 5 && parts[..4].iter().all(|p| p.parse::<u8>().is_ok()) && parts[4].parse::<u8>().is_ok() {
        let ip_cand = parts[..4].join(".");
        let prefix = parts[4];
        return Some(format!("{ip_cand}/{prefix}"));
    }
    let cand = token.replace('_', ".");
    let parts: Vec<&str> = cand.split('.').collect();
    if parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok()) {
        return Some(cand);
    }
    if token.contains('_') {
        // BUG-139: IPv6 CIDR (например `2001_db8__1_64` -> `2001:db8::1/64`)
        if let Some((addr_part, pref_part)) = token.rsplit_once('_') {
            if let Ok(pref) = pref_part.parse::<u8>() {
                if pref <= 128 {
                    let v6_cand = addr_part.replace('_', ":");
                    if v6_cand.parse::<std::net::Ipv6Addr>().is_ok() {
                        return Some(format!("{v6_cand}/{pref}"));
                    }
                }
            }
        }
        Some(token.replace('_', ":"))
    } else {
        None
    }
}

/// Имя группы устройства: '{чистое имя} {ip_с_подчёркиваниями}' или 'DEV_{ip}'.
pub fn group_name_for(ip: &str, name: &str) -> String {
    let safe_ip = ip.replace(['.', ':', '/'], "_");
    let clean: String = name
        .chars()
        .filter(|c| !matches!(c, '\r' | '\n' | ',' | '\'' | '"' | '#'))
        .collect();
    let clean = clean.trim();
    if clean.is_empty() {
        format!("DEV_{safe_ip}")
    } else {
        format!("{clean} {safe_ip}")
    }
}

/// YAML-текст select-группы устройства. Провайдеры (use:) передаются снаружи —
/// на чужом железе имена провайдеров свои (или их нет вовсе).
pub fn group_yaml(group_name: &str, providers: &[String]) -> String {
    let base = format!(
        "  - name: '{group_name}'\n    type: select\n    proxies:\n      - Fastest\n      - Fallback\n      - DIRECT\n      - REJECT"
    );
    let mut use_block = String::new();
    for p in providers {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        if use_block.is_empty() {
            use_block.push_str("\n    use:");
        }
        use_block.push_str(&format!("\n      - {p}"));
    }
    format!("{base}{use_block}")
}

pub const FREE_SUB_PROBE_PROVIDER_ID: &str = "__free_sub_probe";

/// Служебные провайдеры (начинающиеся с `__`), которые не должны попадать в рабочие группы, UI и фоновые пинги.
pub fn is_service_provider(name: &str) -> bool {
    let t = name.trim();
    t.eq_ignore_ascii_case(FREE_SUB_PROBE_PROVIDER_ID) || t.starts_with("__")
}

/// Имена proxy-providers верхнего уровня из config.yaml (для универсальности:
/// на другом железе имена провайдеров свои).
pub fn parse_provider_names(yaml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_providers = false;
    for line in yaml.lines() {
        let trimmed = line.trim();
        if line.trim_end() == "proxy-providers:" {
            in_providers = true;
            continue;
        }
        if in_providers {
            let is_top = !line.starts_with(' ') && !trimmed.is_empty() && !trimmed.starts_with('#');
            if is_top {
                break;
            }
            // имя провайдера: строка "  name:" (ровно 2 пробела, ключ мапы)
            if line.starts_with("  ") && !line.starts_with("   ") && trimmed.ends_with(':') && !trimmed.starts_with('-') {
                out.push(trimmed.trim_end_matches(':').to_string());
            }
        }
    }
    out
}

/// Пользовательские proxy-providers верхнего уровня (без служебных `__*` вроде `__free_sub_probe`).
pub fn parse_user_provider_names(yaml: &str) -> Vec<String> {
    parse_provider_names(yaml)
        .into_iter()
        .filter(|p| !is_service_provider(p))
        .collect()
}

/// Карта id провайдера -> url из блока proxy-providers в YAML
pub fn parse_provider_urls(yaml: &str) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let mut in_providers = false;
    let mut cur_provider: Option<String> = None;

    for line in yaml.lines() {
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !trimmed.is_empty() && !trimmed.starts_with('#');

        if line.trim_end() == "proxy-providers:" {
            in_providers = true;
            cur_provider = None;
            continue;
        }
        if in_providers && is_top {
            break;
        }
        if in_providers {
            if line.starts_with("  ") && !line.starts_with("   ") && trimmed.ends_with(':') && !trimmed.starts_with('-') {
                cur_provider = Some(trimmed.trim_end_matches(':').to_string());
                continue;
            }
            if line.starts_with("    url:") || (trimmed.starts_with("url:") && !line.starts_with("      ")) {
                if let Some(ref p) = cur_provider {
                    if !out.contains_key(p) {
                        let val = trimmed.trim_start_matches("url:").trim().trim_matches('"').trim_matches('\'').to_string();
                        if !val.is_empty() {
                            out.insert(p.clone(), val);
                        }
                    }
                }
            }
        }
    }
    out
}

/// Карта id провайдера -> x-hwid из блока proxy-providers в YAML
pub fn parse_provider_hwids(yaml: &str) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let mut in_providers = false;
    let mut cur_provider: Option<String> = None;

    for line in yaml.lines() {
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !trimmed.is_empty() && !trimmed.starts_with('#');

        if line.trim_end() == "proxy-providers:" {
            in_providers = true;
            cur_provider = None;
            continue;
        }
        if in_providers && is_top {
            break;
        }
        if in_providers {
            if line.starts_with("  ") && !line.starts_with("   ") && trimmed.ends_with(':') && !trimmed.starts_with('-') {
                cur_provider = Some(trimmed.trim_end_matches(':').to_string());
                continue;
            }
            if trimmed.starts_with("x-hwid:") {
                if let Some(ref p) = cur_provider {
                    let val = trimmed
                        .trim_start_matches("x-hwid:")
                        .trim()
                        .trim_matches(|c| c == '[' || c == ']' || c == '"' || c == '\'' || c == ' ')
                        .to_string();
                    if !val.is_empty() {
                        out.insert(p.clone(), val);
                    }
                }
            }
        }
    }
    out
}

/// Валидация URL health-check для провайдера (подпункт 77.2):
/// Должен быть http:// или https://, не пустой, без управляющих символов (\x00..\x1f, \x7f).
pub fn validate_provider_health_check_url(url: &str) -> Result<(), String> {
    let s = url.trim();
    if s.is_empty() {
        return Err("URL проверки доступности не может быть пустым".into());
    }
    if !s.starts_with("http://") && !s.starts_with("https://") {
        return Err("URL проверки доступности должен начинаться с http:// или https://".into());
    }
    if s.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
        return Err("URL проверки доступности содержит недопустимые управляющие символы".into());
    }
    Ok(())
}

/// Добавить новую HTTP-подписку в блок proxy-providers в config.yaml с поддержкой HWID и User-Agent
pub fn add_provider_to_yaml_full(
    yaml: &str,
    id: &str,
    url: &str,
    health_check_url: Option<&str>,
    health_check_interval: Option<u32>,
    hwid: Option<&str>,
    user_agent: Option<&str>,
) -> Result<String, String> {
    let id = id.trim();
    let url = url.trim();
    if id.is_empty() || url.is_empty() {
        return Err("ID подписки и URL не могут быть пустыми".into());
    }
    if !crate::config::is_valid_provider_id(id) {
        return Err(format!("Некорректный ID подписки '{id}'"));
    }

    // ID подписки и URL не могут содержать переводы строк, кавычки или запятые.
    let forbidden_chars = ['\r', '\n', '"', '\'', ','];
    if [id, url].iter().any(|s| s.chars().any(|c| forbidden_chars.contains(&c)))
        || hwid.map(|h| h.chars().any(|c| forbidden_chars.contains(&c))).unwrap_or(false)
        || user_agent.map(|u| u.chars().any(|c| forbidden_chars.contains(&c))).unwrap_or(false)
    {
        return Err("Параметры подписки содержат недопустимые символы (переводы строк, кавычки или запятые)".into());
    }

    // Защита от инъекций через обратный слэш (баг 77): слэш не запрещён, но экранируется через yaml_quote.
    let existing = parse_provider_names(yaml);
    if existing.iter().any(|p| p.eq_ignore_ascii_case(id)) {
        return Err(format!("Подписка с ID '{id}' уже существует"));
    }

    let hc_url = health_check_url.unwrap_or(PROVIDER_HEALTH_CHECK_URL);
    validate_provider_health_check_url(hc_url)?;
    let hc_interval = health_check_interval.unwrap_or(PROVIDER_HEALTH_CHECK_INTERVAL_SECS);

    let ua = user_agent.unwrap_or("ClashMeta/1.19.24; mihomo/1.19.24");
    let quoted_ua = crate::subscription_parser::yaml_quote(ua);
    let mut header_lines = format!("    header:\n      User-Agent: [{quoted_ua}]");
    if let Some(h) = hwid.map(str::trim).filter(|h| !h.is_empty()) {
        let quoted_hwid = crate::subscription_parser::yaml_quote(h);
        header_lines.push_str(&format!("\n      x-hwid: [{quoted_hwid}]"));
    }

    let is_crlf = yaml.contains("\r\n");
    let eol = if is_crlf { "\r\n" } else { "\n" };

    let quoted_url = crate::subscription_parser::yaml_quote(url);
    let quoted_hc_url = crate::subscription_parser::yaml_quote(hc_url);

    let new_block = format!(
        "  {id}:\n    type: http\n    url: {quoted_url}\n    interval: {PROVIDER_DEFAULT_INTERVAL_SECS}\n    health-check:\n      enable: true\n      lazy: true\n      url: {quoted_hc_url}\n      interval: {hc_interval}\n      expected-status: {PROVIDER_HEALTH_CHECK_EXPECTED_STATUS}\n{header_lines}\n    override:\n      udp: true\n      tfo: true"
    );
    let new_block_formatted = if is_crlf {
        new_block.replace('\n', "\r\n")
    } else {
        new_block
    };

    let mut out = Vec::new();
    let mut in_providers = false;
    let mut inserted = false;

    for line in yaml.lines() {
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !trimmed.is_empty() && !trimmed.starts_with('#');

        if line.trim_end() == "proxy-providers:" {
            in_providers = true;
            out.push(line.to_string());
            out.push(new_block_formatted.clone());
            inserted = true;
            continue;
        }
        if in_providers && is_top {
            in_providers = false;
        }
        out.push(line.to_string());
    }

    if !inserted {
        out.push(format!("{eol}proxy-providers:"));
        out.push(new_block_formatted);
    }

    Ok(out.join(eol))
}

/// Добавить новую HTTP-подписку в блок proxy-providers в config.yaml
#[cfg(test)]
pub fn add_provider_to_yaml(
    yaml: &str,
    id: &str,
    url: &str,
    health_check_url: Option<&str>,
    health_check_interval: Option<u32>,
) -> Result<String, String> {
    add_provider_to_yaml_full(yaml, id, url, health_check_url, health_check_interval, None, None)
}

/// Добавить локальную file-подписку (для V2Ray / Base64 конвертированных списков) в config.yaml
pub fn add_file_provider_to_yaml(
    yaml: &str,
    id: &str,
    file_path: &str,
    health_check_url: Option<&str>,
    health_check_interval: Option<u32>,
) -> Result<String, String> {
    let id = id.trim();
    let file_path = file_path.trim();
    if id.is_empty() || file_path.is_empty() {
        return Err("ID подписки и путь к файлу не могут быть пустыми".into());
    }
    if !crate::config::is_valid_provider_id(id) {
        return Err(format!("Некорректный ID подписки '{id}'"));
    }

    let existing = parse_provider_names(yaml);
    if existing.iter().any(|p| p.eq_ignore_ascii_case(id)) {
        return Err(format!("Подписка с ID '{id}' уже существует"));
    }

    let hc_url = health_check_url.unwrap_or(PROVIDER_HEALTH_CHECK_URL).trim();
    validate_provider_health_check_url(hc_url)?;
    let hc_interval = health_check_interval.unwrap_or(PROVIDER_HEALTH_CHECK_INTERVAL_SECS);

    let forbidden_chars = ['\r', '\n', '"', '\'', ','];
    if [id, file_path, hc_url]
        .iter()
        .any(|s| s.chars().any(|c| forbidden_chars.contains(&c)))
    {
        return Err("Недопустимые символы в параметрах file-подписки".into());
    }

    let quoted_path = crate::subscription_parser::yaml_quote(file_path);
    let quoted_hc_url = crate::subscription_parser::yaml_quote(hc_url);

    let is_crlf = yaml.contains("\r\n");
    let eol = if is_crlf { "\r\n" } else { "\n" };

    let tfo = !id.eq_ignore_ascii_case(crate::vkturn::PROVIDER_ID);
    let new_block = format!(
        "  {id}:\n    type: file\n    path: {quoted_path}\n    health-check:\n      enable: true\n      lazy: true\n      url: {quoted_hc_url}\n      interval: {hc_interval}\n      expected-status: {PROVIDER_HEALTH_CHECK_EXPECTED_STATUS}\n    override:\n      udp: true\n      tfo: {tfo}"
    );
    let new_block_formatted = if is_crlf {
        new_block.replace('\n', "\r\n")
    } else {
        new_block
    };

    let mut out = Vec::new();
    let mut in_providers = false;
    let mut inserted = false;

    for line in yaml.lines() {
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !trimmed.is_empty() && !trimmed.starts_with('#');

        if line.trim_end() == "proxy-providers:" {
            in_providers = true;
            out.push(line.to_string());
            out.push(new_block_formatted.clone());
            inserted = true;
            continue;
        }
        if in_providers && is_top {
            in_providers = false;
        }
        out.push(line.to_string());
    }

    if !inserted {
        out.push(format!("{eol}proxy-providers:"));
        out.push(new_block_formatted);
    }

    Ok(out.join(eol))
}

fn is_block_use_key(trimmed: &str) -> bool {
    trimmed == "use:" || trimmed.starts_with("use: #") || trimmed.starts_with("use:#")
}

fn parse_group_name_line(trimmed: &str) -> &str {
    let raw = trimmed.trim_start_matches("- name:").trim();
    if let Some(after_open) = raw.strip_prefix('\'') {
        if let Some(end) = after_open.find('\'') {
            return &after_open[..end];
        }
    } else if let Some(after_open) = raw.strip_prefix('"') {
        if let Some(end) = after_open.find('"') {
            return &after_open[..end];
        }
    } else if let Some((before_comment, _)) = raw.split_once('#') {
        return before_comment.trim();
    }
    raw.trim_matches('\'').trim_matches('"').trim()
}

/// Гарантирует присутствие провайдера `id` в секции `use:` основных прокси-групп (`PROXY`, `Proxy`, `Fastest`, `Fallback`, `🛡️ Whitelist`, `🛡️ Canary Probe`, `🎮 Gaming`, а также основной группы маршрутизации).
pub fn add_provider_to_proxy_groups(yaml: &str, id: &str) -> String {
    add_provider_to_proxy_groups_internal(yaml, id, true)
}

fn add_provider_to_proxy_groups_internal(yaml: &str, id: &str, include_auto_groups: bool) -> String {
    let id = id.trim();
    if id.is_empty() {
        return yaml.to_string();
    }
    let is_crlf = yaml.contains("\r\n");
    let eol = if is_crlf { "\r\n" } else { "\n" };
    let main_target = crate::routing::find_proxy_target_group(yaml);
    let match_target = yaml
        .lines()
        .find_map(|line| {
            let t = line.trim();
            t.strip_prefix("- MATCH,").map(|rest| {
                rest.split(',')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches('\'')
                    .trim_matches('"')
                    .to_string()
            })
        })
        .unwrap_or_default();
    let mut target_groups: Vec<String> = vec![
        "PROXY".to_string(),
        "Proxy".to_string(),
        crate::routing::WHITELIST_GROUP_NAME.to_string(),
        "🛡️ Canary Probe".to_string(),
        "🎮 Gaming".to_string(),
    ];
    if include_auto_groups {
        target_groups.push("Fastest".to_string());
        target_groups.push("Fallback".to_string());
    }
    for extra in [main_target, match_target] {
        if !extra.is_empty()
            && !matches!(extra.as_str(), "DIRECT" | "REJECT" | "GLOBAL")
            && (include_auto_groups || (extra != "Fastest" && extra != "Fallback"))
            && !target_groups.iter().any(|g| g == &extra)
        {
            target_groups.push(extra);
        }
    }

    let lines: Vec<&str> = yaml.lines().collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 8);
    let mut in_proxy_groups = false;
    let mut cur_group_is_target = false;
    let mut cur_group_has_use = false;
    let mut cur_group_has_id = false;
    let mut cur_group_has_include_all = false;
    let mut cur_group_has_exclude_filter = false;
    let mut cur_group_undisabled = false;
    let mut cur_group_start_idx: Option<usize> = None;
    let mut in_use_block = false;
    let mut use_block_insert_idx: Option<usize> = None;
    let mut cur_group_last_content_idx: Option<usize> = None;

    let flush_missing_use = |out: &mut Vec<String>,
                             is_target: bool,
                             has_use: bool,
                             has_id: bool,
                             has_include_all: bool,
                             has_exclude_filter: bool,
                             undisabled: bool,
                             group_start_idx: Option<usize>,
                             use_insert_idx: Option<usize>,
                             last_content_idx: Option<usize>| {
        if undisabled {
            if let Some(start) = group_start_idx {
                let mut idx = start;
                while idx < out.len() {
                    if out[idx].trim().ends_with("# xk-empty-use-fallback") {
                        out.remove(idx);
                        continue;
                    }
                    idx += 1;
                }
            }
        }
        if !is_target || has_id {
            return;
        }
        // Групповой exclude-filter в Mihomo работает только при include-all: true без явного use:.
        if !has_use && has_include_all && has_exclude_filter {
            return;
        }
        if has_use {
            if let Some(idx) = use_insert_idx {
                out.insert(idx.min(out.len()), format!("      - {id}"));
            }
        } else if let Some(idx) = last_content_idx {
            let safe_idx = idx.min(out.len());
            out.insert(safe_idx, "    use:".to_string());
            out.insert(safe_idx + 1, format!("      - {id}"));
        } else {
            out.push("    use:".to_string());
            out.push(format!("      - {id}"));
        }
    };

    for line in &lines {
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !trimmed.is_empty() && !trimmed.starts_with('#');

        if line.trim_end() == "proxy-groups:" {
            in_proxy_groups = true;
            cur_group_is_target = false;
            cur_group_has_use = false;
            cur_group_has_id = false;
            cur_group_has_include_all = false;
            cur_group_has_exclude_filter = false;
            cur_group_undisabled = false;
            cur_group_start_idx = None;
            in_use_block = false;
            use_block_insert_idx = None;
            cur_group_last_content_idx = None;
            out.push((*line).to_string());
            continue;
        }

        if in_proxy_groups && is_top {
            flush_missing_use(
                &mut out,
                cur_group_is_target,
                cur_group_has_use,
                cur_group_has_id,
                cur_group_has_include_all,
                cur_group_has_exclude_filter,
                cur_group_undisabled,
                cur_group_start_idx,
                use_block_insert_idx,
                cur_group_last_content_idx,
            );
            in_proxy_groups = false;
            cur_group_is_target = false;
            cur_group_undisabled = false;
            cur_group_start_idx = None;
            in_use_block = false;
            cur_group_last_content_idx = None;
        }

        if in_proxy_groups {
            if line.starts_with("  - name:") {
                flush_missing_use(
                    &mut out,
                    cur_group_is_target,
                    cur_group_has_use,
                    cur_group_has_id,
                    cur_group_has_include_all,
                    cur_group_has_exclude_filter,
                    cur_group_undisabled,
                    cur_group_start_idx,
                    use_block_insert_idx,
                    cur_group_last_content_idx,
                );
                let gname = parse_group_name_line(trimmed);
                cur_group_is_target = target_groups.iter().any(|g| g == gname);
                cur_group_has_use = false;
                cur_group_has_id = false;
                cur_group_has_include_all = false;
                cur_group_has_exclude_filter = false;
                cur_group_undisabled = false;
                in_use_block = false;
                use_block_insert_idx = None;
                cur_group_start_idx = Some(out.len());
                out.push((*line).to_string());
                cur_group_last_content_idx = Some(out.len());
                continue;
            }

            if cur_group_is_target {
                if trimmed == "# use-disabled:" {
                    let indent = &line[..line.len() - line.trim_start().len()];
                    cur_group_has_use = true;
                    cur_group_undisabled = true;
                    in_use_block = true;
                    out.push(format!("{indent}use:"));
                    use_block_insert_idx = Some(out.len());
                    cur_group_last_content_idx = Some(out.len());
                    continue;
                }
                if trimmed.starts_with("# use-disabled:") && trimmed.contains('[') && trimmed.ends_with(']') {
                    let indent = &line[..line.len() - line.trim_start().len()];
                    if let (Some(open_idx), Some(close_idx)) = (trimmed.find('['), trimmed.rfind(']')) {
                        let inner = trimmed[open_idx + 1..close_idx].trim();
                        let disabled_items: Vec<&str> = inner
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .collect();
                        let remaining: Vec<&str> = disabled_items
                            .iter()
                            .copied()
                            .filter(|it| !it.trim_matches(|c| c == '"' || c == '\'').eq_ignore_ascii_case(id))
                            .collect();
                        cur_group_has_use = true;
                        cur_group_has_id = true;
                        cur_group_undisabled = true;
                        in_use_block = false;
                        if remaining.is_empty() {
                            out.push(format!("{indent}use: [{id}]"));
                        } else {
                            out.push(format!("{indent}use: [{id}] # xk-disabled-inline: [{}]", remaining.join(", ")));
                        }
                        cur_group_last_content_idx = Some(out.len());
                        continue;
                    }
                }
                if trimmed.starts_with('#') || trimmed.is_empty() {
                    if in_use_block && trimmed.starts_with('#') {
                        let comment_body = trimmed.trim_start_matches('#').trim();
                        if let Some(after_dash) = comment_body.strip_prefix("- ") {
                            let item = after_dash
                                .split('#')
                                .next()
                                .unwrap_or("")
                                .trim()
                                .trim_matches(|c| c == '"' || c == '\'');
                            if item.eq_ignore_ascii_case(id) {
                                let indent = &line[..line.len() - line.trim_start().len()];
                                cur_group_has_id = true;
                                out.push(format!("{indent}- {id}"));
                                use_block_insert_idx = Some(out.len());
                                cur_group_last_content_idx = Some(out.len());
                                continue;
                            }
                            out.push((*line).to_string());
                            use_block_insert_idx = Some(out.len());
                            cur_group_last_content_idx = Some(out.len());
                            continue;
                        }
                    }
                    out.push((*line).to_string());
                    continue;
                }
                if trimmed == "include-all: true" || trimmed == "include-all-providers: true" {
                    cur_group_has_include_all = true;
                } else if trimmed.starts_with("exclude-filter:") {
                    cur_group_has_exclude_filter = true;
                }
                if is_block_use_key(trimmed) {
                    cur_group_has_use = true;
                    in_use_block = true;
                    out.push((*line).to_string());
                    use_block_insert_idx = Some(out.len());
                    cur_group_last_content_idx = Some(out.len());
                    continue;
                }
                if (trimmed.starts_with("use: [") || trimmed.starts_with("use:["))
                    && trimmed.contains(']')
                {
                    cur_group_has_use = true;
                    in_use_block = false;
                    let indent = &line[..line.len() - line.trim_start().len()];
                    if let Some(close_idx) = line.find(']') {
                        if let Some(open_idx) = line.find('[') {
                            let inner = &line[open_idx + 1..close_idx];
                            let items: Vec<&str> = inner
                                .split(',')
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .collect();
                            if items.iter().any(|it| it.trim_matches(|c| c == '"' || c == '\'').eq_ignore_ascii_case(id)) {
                                cur_group_has_id = true;
                                out.push((*line).to_string());
                            } else {
                                cur_group_has_id = true;
                                let mut next_items: Vec<String> =
                                    items.iter().map(|s| (*s).to_string()).collect();
                                next_items.push(id.to_string());
                                let tail = &line[close_idx + 1..];
                                out.push(format!("{indent}use: [{}]{tail}", next_items.join(", ")));
                            }
                            cur_group_last_content_idx = Some(out.len());
                            continue;
                        }
                    }
                }
                if in_use_block {
                    if trimmed.starts_with("- ") {
                        let item = trimmed
                            .trim_start_matches("- ")
                            .split('#')
                            .next()
                            .unwrap_or("")
                            .trim()
                            .trim_matches(|c| c == '"' || c == '\'');
                        if item.eq_ignore_ascii_case(id) {
                            cur_group_has_id = true;
                        }
                        out.push((*line).to_string());
                        use_block_insert_idx = Some(out.len());
                        cur_group_last_content_idx = Some(out.len());
                        continue;
                    } else if !trimmed.is_empty() && !trimmed.starts_with('#') {
                        in_use_block = false;
                    }
                }
            } else if trimmed.starts_with('#') || trimmed.is_empty() {
                out.push((*line).to_string());
                continue;
            }
        }

        out.push((*line).to_string());
        if in_proxy_groups && cur_group_is_target && !trimmed.is_empty() && !trimmed.starts_with('#') {
            cur_group_last_content_idx = Some(out.len());
        }
    }

    if in_proxy_groups {
        flush_missing_use(
            &mut out,
            cur_group_is_target,
            cur_group_has_use,
            cur_group_has_id,
            cur_group_has_include_all,
            cur_group_has_exclude_filter,
            cur_group_undisabled,
            cur_group_start_idx,
            use_block_insert_idx,
            cur_group_last_content_idx,
        );
    }

    let mut res = out.join(eol);
    if yaml.ends_with('\n') && !res.ends_with('\n') && !res.is_empty() {
        res.push_str(eol);
    }
    res
}

fn is_bs_provider_for_auto_groups(prov: &str, cfg: &crate::config::AppConfig) -> bool {
    let p = prov.trim();
    p.eq_ignore_ascii_case("free_wl") || crate::failover::provider_matches_whitelist(p, cfg)
}

/// Привязывает активные подписки из `proxy-providers:` с учётом изоляции БС-провайдеров от `Fastest`/`Fallback`.
pub fn ensure_active_providers_in_proxy_groups_for_cfg(yaml: &str, cfg: &crate::config::AppConfig) -> String {
    let mut current = yaml.to_string();
    for prov in parse_user_provider_names(yaml) {
        if cfg.disabled_providers.iter().any(|dp| dp.eq_ignore_ascii_case(prov.trim())) {
            continue;
        }
        let include_auto = !is_bs_provider_for_auto_groups(&prov, cfg);
        current = add_provider_to_proxy_groups_internal(&current, &prov, include_auto);
    }
    current
}

fn format_auto_group_proxy_entry(p: &str) -> String {
    if p.contains(':') || p.contains('[') || p.contains(']') || p.contains('#') || p.contains('\'') || p.contains('"') {
        format!("      - '{}'", p.replace('\'', "''"))
    } else {
        format!("      - {p}")
    }
}

fn build_auto_proxy_group_lines(
    name: &str,
    group_type: &str,
    tolerance: Option<u32>,
    hc_url: &str,
    interval: u32,
    static_proxies: &[String],
    providers: &[String],
) -> Vec<String> {
    let mut out = Vec::new();
    out.push(format!("  - name: {name}"));
    out.push(format!("    type: {group_type}"));
    out.push(format!("    url: {hc_url}"));
    out.push(format!("    interval: {interval}"));
    if let Some(tol) = tolerance {
        out.push(format!("    tolerance: {tol}"));
    }
    out.push("    lazy: true".to_string());
    if static_proxies.is_empty() && providers.is_empty() {
        out.push("    proxies: # xk-empty-use-fallback".to_string());
        out.push("      - DIRECT # xk-empty-use-fallback".to_string());
    } else {
        if !static_proxies.is_empty() {
            out.push("    proxies:".to_string());
            for sp in static_proxies {
                out.push(format_auto_group_proxy_entry(sp));
            }
        }
        if !providers.is_empty() {
            out.push("    use:".to_string());
            for p in providers {
                out.push(format!("      - {p}"));
            }
        }
    }
    out
}

fn ensure_entries_in_select_group(group_slice: &mut Vec<String>, entries: &[&str]) {
    if entries.is_empty() {
        return;
    }
    let mut existing: Vec<String> = Vec::new();
    let mut inline_idx: Option<usize> = None;
    let mut block_idx: Option<usize> = None;
    let mut block_end: Option<usize> = None;
    let mut use_idx: Option<usize> = None;
    let mut proxies_indent = 4usize;

    let mut in_proxies = false;
    for (idx, line) in group_slice.iter().enumerate() {
        let t = line.trim();
        let ind = line.len() - line.trim_start().len();
        if idx == 0 {
            continue;
        }
        if in_proxies {
            if !t.is_empty() && ind <= proxies_indent {
                in_proxies = false;
                block_end = Some(idx);
            } else if t.starts_with('-') {
                let val = t.trim_start_matches('-').trim().trim_matches('\'').trim_matches('"').to_string();
                existing.push(val);
                continue;
            }
        }
        if (t.starts_with("proxies: [") || t.starts_with("proxies:[")) && t.ends_with(']') {
            inline_idx = Some(idx);
            let inner = t.trim_start_matches("proxies:").trim();
            let inner = &inner[1..inner.len() - 1];
            for item in inner.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                existing.push(item.trim_matches('\'').trim_matches('"').to_string());
            }
        } else if t == "proxies:" || t.starts_with("proxies: #") {
            block_idx = Some(idx);
            proxies_indent = ind;
            in_proxies = true;
        } else if (t == "use:" || t.starts_with("use:") || t.starts_with("# use-disabled:")) && use_idx.is_none() {
            use_idx = Some(idx);
        }
    }
    if in_proxies && block_end.is_none() {
        block_end = Some(group_slice.len());
    }

    let missing: Vec<&str> = entries
        .iter()
        .copied()
        .filter(|e| !existing.iter().any(|x| x == *e))
        .collect();
    if missing.is_empty() {
        return;
    }

    if let Some(idx) = inline_idx {
        let line = &group_slice[idx];
        let indent_sp = &line[..line.len() - line.trim_start().len()];
        let mut items: Vec<String> = Vec::new();
        let inner = line.trim().trim_start_matches("proxies:").trim();
        let inner = &inner[1..inner.len() - 1];
        for item in inner.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            items.push(item.to_string());
        }
        for m in missing {
            items.push(m.to_string());
        }
        group_slice[idx] = format!("{indent_sp}proxies: [{}]", items.join(", "));
    } else if block_idx.is_some() {
        let insert_at = block_end.unwrap_or(group_slice.len()).min(group_slice.len());
        let item_indent = " ".repeat(proxies_indent + 2);
        for (offset, m) in missing.into_iter().enumerate() {
            group_slice.insert(insert_at + offset, format!("{item_indent}- {m}"));
        }
    } else {
        let insert_at = use_idx.unwrap_or(group_slice.len()).min(group_slice.len());
        group_slice.insert(insert_at, "    proxies:".to_string());
        for (offset, m) in missing.into_iter().enumerate() {
            group_slice.insert(insert_at + 1 + offset, format!("      - {m}"));
        }
    }
}

/// Гарантирует наличие встроенных авто-групп `Fastest` (`url-test`) и `Fallback` (`fallback`)
/// в `proxy-groups:` (с `lazy: true` и изоляцией от БС-провайдеров), а также наличие ссылок
/// на них в `proxies:` основной select-группы (`PROXY`/`Proxy`). Идемпотентна.
pub fn ensure_auto_proxy_groups(yaml: &str, cfg: &crate::config::AppConfig) -> String {
    let lines: Vec<&str> = yaml.lines().collect();
    let Some(pg_line_idx) = lines.iter().position(|l| {
        let t = l.trim();
        !l.starts_with(' ') && (t == "proxy-groups:" || t == "proxy-groups: []")
    }) else {
        return yaml.to_string();
    };

    let is_crlf = yaml.contains("\r\n");
    let eol = if is_crlf { "\r\n" } else { "\n" };

    let existing_groups = crate::routing::parse_existing_group_names(yaml);
    let has_fastest = existing_groups.iter().any(|g| g == "Fastest");
    let has_fallback = existing_groups.iter().any(|g| g == "Fallback");

    let primary_group = ["PROXY", "Proxy"]
        .iter()
        .find(|g| existing_groups.iter().any(|eg| eg == **g))
        .map(|g| (*g).to_string())
        .or_else(|| {
            let cand = crate::routing::find_proxy_target_group(yaml);
            if !cand.is_empty()
                && !matches!(
                    cand.as_str(),
                    "DIRECT" | "REJECT" | "GLOBAL" | "Fastest" | "Fallback" | "🎮 Gaming" | "🛡️ Canary Probe"
                )
                && cand != crate::routing::WHITELIST_GROUP_NAME
                && existing_groups.iter().any(|eg| eg == &cand)
            {
                Some(cand)
            } else {
                None
            }
        });

    let static_proxies: Vec<String> = crate::routing::parse_static_proxy_names(yaml)
        .into_iter()
        .filter(|n| {
            !matches!(n.as_str(), "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS" | "COMPATIBLE")
                && !crate::failover::is_whitelist_server_full(n, n, None, cfg)
        })
        .collect();
    let providers: Vec<String> = parse_user_provider_names(yaml)
        .into_iter()
        .filter(|p| {
            !cfg.disabled_providers.iter().any(|dp| dp.eq_ignore_ascii_case(p.trim()))
                && !is_bs_provider_for_auto_groups(p, cfg)
        })
        .collect();

    let hc_url = cfg.health_check_url();
    let interval = if cfg.mihomo.health_check_interval >= 60 {
        cfg.mihomo.health_check_interval
    } else {
        300
    };

    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 24);
    let mut i = 0usize;
    let mut inserted_missing = false;

    while i < lines.len() {
        if i == pg_line_idx && lines[i].trim() == "proxy-groups: []" {
            out.push("proxy-groups:".to_string());
            i += 1;
            continue;
        }
        if i > pg_line_idx && !inserted_missing {
            let t = lines[i].trim();
            let is_top = !lines[i].starts_with(' ') && !t.is_empty() && !t.starts_with('#');
            if is_top {
                if !has_fastest {
                    out.extend(build_auto_proxy_group_lines(
                        "Fastest",
                        "url-test",
                        Some(50),
                        hc_url,
                        interval,
                        &static_proxies,
                        &providers,
                    ));
                }
                if !has_fallback {
                    out.extend(build_auto_proxy_group_lines(
                        "Fallback",
                        "fallback",
                        None,
                        hc_url,
                        interval,
                        &static_proxies,
                        &providers,
                    ));
                }
                inserted_missing = true;
            }
        }

        if i > pg_line_idx && !inserted_missing && lines[i].trim().starts_with("- name:") {
            let group_start = i;
            let mut group_end = i + 1;
            while group_end < lines.len() {
                let gl = lines[group_end];
                let gt = gl.trim();
                let g_top = !gl.starts_with(' ') && !gt.is_empty() && !gt.starts_with('#');
                if g_top || gt.starts_with("- name:") {
                    break;
                }
                group_end += 1;
            }
            let gname = parse_group_name_line(lines[group_start].trim()).to_string();
            let mut group_slice: Vec<String> = lines[group_start..group_end].iter().map(|s| (*s).to_string()).collect();

            if primary_group.as_deref() == Some(gname.as_str()) {
                ensure_entries_in_select_group(&mut group_slice, &["Fastest", "Fallback"]);
            } else if gname == "Fastest" || gname == "Fallback" {
                let has_proxies = group_slice.iter().any(|l| {
                    let t = l.trim();
                    t == "proxies:" || t.starts_with("proxies:")
                });
                let has_use = group_slice.iter().any(|l| {
                    let t = l.trim();
                    t == "use:" || t.starts_with("use:")
                });
                let has_inc = group_slice.iter().any(|l| {
                    let t = l.trim();
                    t == "include-all: true" || t == "include-all-providers: true"
                });
                if !has_proxies && !has_use && !has_inc {
                    group_slice.push("    proxies: # xk-empty-use-fallback".to_string());
                    group_slice.push("      - DIRECT # xk-empty-use-fallback".to_string());
                }
            }

            out.extend(group_slice);
            i = group_end;
            continue;
        }

        out.push(lines[i].to_string());
        i += 1;
    }

    if !inserted_missing {
        if !has_fastest {
            out.extend(build_auto_proxy_group_lines(
                "Fastest",
                "url-test",
                Some(50),
                hc_url,
                interval,
                &static_proxies,
                &providers,
            ));
        }
        if !has_fallback {
            out.extend(build_auto_proxy_group_lines(
                "Fallback",
                "fallback",
                None,
                hc_url,
                interval,
                &static_proxies,
                &providers,
            ));
        }
    }

    let mut res = out.join(eol);
    if yaml.ends_with('\n') && !res.ends_with('\n') && !res.is_empty() {
        res.push_str(eol);
    }
    res
}

/// Добавить служебный file-провайдер (без фонового health-check) в блок proxy-providers в config.yaml.
pub fn add_service_file_provider_to_yaml(yaml: &str, id: &str, file_path: &str) -> Result<String, String> {
    let id = id.trim();
    let file_path = file_path.trim();
    if id.is_empty() || file_path.is_empty() {
        return Err("ID провайдера и путь к файлу не могут быть пустыми".into());
    }
    if !crate::config::is_valid_provider_id(id) {
        return Err(format!("Некорректный ID провайдера '{id}'"));
    }
    if file_path.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
        return Err("Путь к файлу провайдера содержит недопустимые управляющие символы".into());
    }
    if parse_provider_names(yaml).iter().any(|p| p.eq_ignore_ascii_case(id)) {
        return Ok(yaml.to_string());
    }
    let quoted_path = crate::subscription_parser::yaml_quote(file_path);
    let is_crlf = yaml.contains("\r\n");
    let eol = if is_crlf { "\r\n" } else { "\n" };
    let new_block = format!(
        "  {id}:\n    type: file\n    path: {quoted_path}\n    health-check:\n      enable: false\n    override:\n      udp: true\n      tfo: false"
    );
    let new_block_formatted = if is_crlf { new_block.replace('\n', "\r\n") } else { new_block };
    let mut out = Vec::new();
    let mut inserted = false;
    for line in yaml.lines() {
        if line.trim_end() == "proxy-providers:" {
            out.push(line.to_string());
            out.push(new_block_formatted.clone());
            inserted = true;
            continue;
        }
        out.push(line.to_string());
    }
    if !inserted {
        out.push(format!("{eol}proxy-providers:"));
        out.push(new_block_formatted);
    }
    Ok(out.join(eol))
}

/// Преобразовать существующий HTTP-провайдер в локальный file-провайдер (type: file).
/// Используется для предотвращения запросов ядра Mihomo с User-Agent: ClashMeta к провайдерам,
/// которые отдают урезанные/технические имена серверов ObsV-.
#[cfg(test)]
pub fn convert_http_provider_to_file_in_yaml(yaml: &str, id: &str, file_path: &str) -> Result<String, String> {
    let id_trimmed = id.trim();
    if id_trimmed.is_empty() {
        return Err("ID провайдера не может быть пустым".into());
    }
    let eol = if yaml.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = Vec::new();
    let mut in_providers = false;
    let mut in_target = false;
    let mut target_found = false;
    let mut path_written = false;

    for line in yaml.lines() {
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !trimmed.is_empty() && !trimmed.starts_with('#');

        if line.trim_end() == "proxy-providers:" {
            in_providers = true;
            in_target = false;
            out.push(line.to_string());
            continue;
        }
        if in_providers && is_top {
            in_providers = false;
            in_target = false;
            out.push(line.to_string());
            continue;
        }
        if in_providers {
            if line.starts_with("  ") && !line.starts_with("   ") && trimmed.ends_with(':') && !trimmed.starts_with('-') {
                let prov_name = trimmed.trim_end_matches(':');
                if prov_name.eq_ignore_ascii_case(id_trimmed) {
                    in_target = true;
                    target_found = true;
                    path_written = false;
                    out.push(line.to_string());
                    continue;
                } else {
                    in_target = false;
                }
            }

            if in_target {
                if line.starts_with("    type:") {
                    out.push("    type: file".to_string());
                    if !path_written {
                        out.push(format!("    path: \"{file_path}\""));
                        path_written = true;
                    }
                    continue;
                }
                if line.starts_with("    path:") {
                    if !path_written {
                        out.push(format!("    path: \"{file_path}\""));
                        path_written = true;
                    }
                    continue;
                }
                // Пропускаем url, interval и exclude-filter на верхнем уровне провайдера (4 пробела)
                if line.starts_with("    url:")
                    || line.starts_with("    interval:")
                    || line.starts_with("    exclude-filter:")
                {
                    continue;
                }
                out.push(line.to_string());
                continue;
            }
        }
        out.push(line.to_string());
    }

    if !target_found {
        return Err(format!("Провайдер '{id_trimmed}' не найден в config.yaml"));
    }
    Ok(out.join(eol))
}

/// Удалить подписку из блока proxy-providers и всех proxy-groups (секция use:) в config.yaml
pub fn delete_provider_from_yaml(yaml: &str, id: &str) -> Result<String, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("ID подписки не может быть пустым".into());
    }

    let mut out = Vec::new();
    let mut in_providers = false;
    let mut skipping_target = false;
    let mut in_use_block = false;
    let mut use_indent = 0usize;
    let mut use_header_idx: Option<usize> = None;
    let mut use_kept_items = 0usize;

    let finalize_empty_use = |out: &mut Vec<String>, header_idx: &mut Option<usize>, kept: &mut usize| {
        // BUG-139: не оставляем пустой `use:` (иначе Mihomo падает при валидации группы);
        // убираем пустой заголовок `use:`.
        if let Some(idx) = header_idx.take() {
            if *kept == 0 && idx < out.len() {
                out.remove(idx);
            }
        }
        *kept = 0;
    };

    for line in yaml.lines() {
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !trimmed.is_empty() && !trimmed.starts_with('#');

        // Отслеживаем вход в proxy-providers
        if line.trim_end() == "proxy-providers:" {
            if in_use_block {
                finalize_empty_use(&mut out, &mut use_header_idx, &mut use_kept_items);
                in_use_block = false;
            }
            in_providers = true;
            skipping_target = false;
            out.push(line.to_string());
            continue;
        }
        if in_providers && is_top {
            in_providers = false;
            skipping_target = false;
        }

        if in_providers {
            if line.starts_with("  ") && !line.starts_with("   ") && trimmed.ends_with(':') && !trimmed.starts_with('-') {
                let pname = trimmed.trim_end_matches(':');
                if pname.eq_ignore_ascii_case(id) {
                    skipping_target = true;
                    continue;
                } else {
                    skipping_target = false;
                }
            }
            if skipping_target {
                continue;
            }
            out.push(line.to_string());
            continue;
        }

        // Отслеживаем блок use: внутри proxy-groups
        if trimmed == "use:" || trimmed.starts_with("use: ") {
            if in_use_block {
                finalize_empty_use(&mut out, &mut use_header_idx, &mut use_kept_items);
                in_use_block = false;
            }
            let indent = line.len() - line.trim_start().len();
            if trimmed == "use:" {
                in_use_block = true;
                use_indent = indent;
                use_header_idx = Some(out.len());
                use_kept_items = 0;
                out.push(line.to_string());
                continue;
            } else {
                // Однострочный inline use: [prov1, prov2, ...]
                let raw_val = trimmed.trim_start_matches("use:").trim();
                if raw_val.starts_with('[') && raw_val.ends_with(']') {
                    let inner = &raw_val[1..raw_val.len() - 1];
                    let remaining: Vec<&str> = inner
                        .split(',')
                        .map(str::trim)
                        .filter(|item| {
                            let clean = item.trim_matches('\'').trim_matches('"').trim();
                            !clean.is_empty() && !clean.eq_ignore_ascii_case(id)
                        })
                        .collect();
                    // BUG-139: не оставляем `use: []`, если удалён последний провайдер
                    if !remaining.is_empty() {
                        let prefix = &line[..indent];
                        out.push(format!("{prefix}use: [{}]", remaining.join(", ")));
                    }
                    continue;
                }
            }
        }

        if in_use_block {
            let indent = line.len() - line.trim_start().len();
            if indent > use_indent && trimmed.starts_with('-') {
                let item = trimmed.trim_start_matches('-').trim();
                let clean = item.trim_matches('\'').trim_matches('"').trim();
                if clean.eq_ignore_ascii_case(id) {
                    // Пропускаем удаляемый провайдер из use:
                    continue;
                }
                use_kept_items += 1;
            } else if !trimmed.is_empty() {
                finalize_empty_use(&mut out, &mut use_header_idx, &mut use_kept_items);
                in_use_block = false;
            }
        }

        out.push(line.to_string());
    }
    if in_use_block {
        finalize_empty_use(&mut out, &mut use_header_idx, &mut use_kept_items);
    }

    let is_crlf = yaml.contains("\r\n");
    let eol = if is_crlf { "\r\n" } else { "\n" };
    Ok(out.join(eol))
}

/// Синхронизация списка отключенных подписок в секциях use: proxy-groups.
/// Для отключенных подписок строки закомментируются (`# - sub_id`),
/// для включенных — раскомментируются обратно (`- sub_id`), не нарушая порядок и отступы.
pub fn sync_disabled_providers_in_yaml(yaml: &str, disabled_providers: &[String]) -> Result<String, String> {
    let mut out = Vec::new();
    let mut in_use_block = false;
    let mut use_indent = 0;

    for line in yaml.lines() {
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !trimmed.is_empty() && !trimmed.starts_with('#');

        if is_top {
            in_use_block = false;
        }

        // Пропускаем авто-добавленный fallback для пустого use (перегенерируется ниже при необходимости)
        if trimmed.ends_with("# xk-empty-use-fallback") || trimmed.ends_with("# xk-auto-use") {
            continue;
        }

        // Раскомментирование ранее сохранённого inline use-disabled: [sub1, sub2] или use: [sub2] # xk-disabled-inline: [sub1]
        if trimmed.starts_with("# use-disabled:") || trimmed.contains("# xk-disabled-inline:") {
            let indent_spaces = &line[..line.len() - line.trim_start().len()];
            let mut all_items: Vec<String> = Vec::new();
            if trimmed.starts_with("# use-disabled:") {
                let raw_val = trimmed.trim_start_matches("# use-disabled:").trim();
                if let Some(inner) = raw_val.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    for s in inner.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        all_items.push(s.to_string());
                    }
                }
            } else if let Some((left, right)) = trimmed.split_once("# xk-disabled-inline:") {
                let left_trim = left.trim();
                if let Some(after_use) = left_trim.strip_prefix("use:") {
                    let raw_val = after_use.trim();
                    if let Some(inner) = raw_val.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                        for s in inner.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                            if !all_items.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                                all_items.push(s.to_string());
                            }
                        }
                    }
                }
                let right_trim = right.trim();
                if let Some(inner) = right_trim.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    for s in inner.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        if !all_items.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                            all_items.push(s.to_string());
                        }
                    }
                }
            }
            if !all_items.is_empty() {
                let mut remaining: Vec<String> = Vec::new();
                let mut dropped: Vec<String> = Vec::new();
                for item in &all_items {
                    let clean = item.trim_matches('\'').trim_matches('"').trim();
                    if disabled_providers.iter().any(|dp| dp.eq_ignore_ascii_case(clean)) {
                        dropped.push(item.clone());
                    } else {
                        remaining.push(item.clone());
                    }
                }
                if remaining.is_empty() {
                    out.push(format!("{indent_spaces}# use-disabled: [{}]", all_items.join(", ")));
                } else if dropped.is_empty() {
                    out.push(format!("{indent_spaces}use: [{}]", remaining.join(", ")));
                } else {
                    out.push(format!(
                        "{indent_spaces}use: [{}] # xk-disabled-inline: [{}]",
                        remaining.join(", "),
                        dropped.join(", ")
                    ));
                }
                continue;
            }
        }

        // Inline use: [sub1, sub2]
        if (trimmed.starts_with("use: [") || trimmed.starts_with("use:[")) && trimmed.ends_with(']') {
            let raw_val = trimmed.trim_start_matches("use:").trim();
            let inner = &raw_val[1..raw_val.len() - 1];
            let items: Vec<&str> = inner.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
            let mut remaining: Vec<&str> = Vec::new();
            let mut dropped: Vec<&str> = Vec::new();
            for item in &items {
                let clean = item.trim_matches('\'').trim_matches('"').trim();
                if disabled_providers.iter().any(|dp| dp.eq_ignore_ascii_case(clean)) {
                    dropped.push(item);
                } else {
                    remaining.push(item);
                }
            }
            let indent_spaces = &line[..line.len() - line.trim_start().len()];
            if remaining.is_empty() && !items.is_empty() {
                out.push(format!("{indent_spaces}# use-disabled: [{}]", items.join(", ")));
            } else if dropped.is_empty() {
                out.push(format!("{indent_spaces}use: [{}]", remaining.join(", ")));
            } else {
                out.push(format!(
                    "{indent_spaces}use: [{}] # xk-disabled-inline: [{}]",
                    remaining.join(", "),
                    dropped.join(", ")
                ));
            }
            continue;
        }

        if is_block_use_key(trimmed) || trimmed == "# use-disabled:" {
            in_use_block = true;
            use_indent = line.len() - line.trim_start().len();
            let indent_spaces = &line[..use_indent];
            out.push(format!("{indent_spaces}use:"));
            continue;
        }

        if in_use_block {
            let indent = line.len() - line.trim_start().len();
            if indent > use_indent {
                if trimmed.starts_with('-') {
                    let prov_id = trimmed.trim_start_matches('-').trim().trim_matches('\'').trim_matches('"');
                    let is_disabled = disabled_providers.iter().any(|dp| dp.eq_ignore_ascii_case(prov_id));
                    if is_disabled {
                        let prefix = &line[..indent];
                        out.push(format!("{prefix}# - {prov_id}"));
                        continue;
                    }
                } else if trimmed.starts_with('#') {
                    let comment_content = trimmed.trim_start_matches('#').trim();
                    if comment_content.starts_with('-') {
                        let prov_id = comment_content.trim_start_matches('-').trim().trim_matches('\'').trim_matches('"');
                        let is_disabled = disabled_providers.iter().any(|dp| dp.eq_ignore_ascii_case(prov_id));
                        if !is_disabled {
                            let prefix = &line[..indent];
                            out.push(format!("{prefix}- {prov_id}"));
                            continue;
                        }
                    }
                }
            } else if !trimmed.is_empty() {
                in_use_block = false;
            }
        }

        out.push(line.to_string());
    }

    // Пост-проход по proxy-groups:
    // 1) При наличии отключённых подписок отключаем `include-all: true` / `include-all-providers: true`,
    //    иначе Mihomo подтягивает все proxy-providers мимо закомментированного `use:`.
    // 2) Если у группы блочный `use:` остался без активных элементов, комментируем его как `# use-disabled:`
    //    и при отсутствии `proxies:` добавляем `proxies:\n      - DIRECT # xk-empty-use-fallback`.
    let has_any_disabled = disabled_providers.iter().any(|d| !d.trim().is_empty());
    let active_yaml_providers: Vec<String> = if has_any_disabled {
        parse_user_provider_names(yaml)
            .into_iter()
            .filter(|p| !disabled_providers.iter().any(|dp| dp.eq_ignore_ascii_case(p)))
            .collect()
    } else {
        Vec::new()
    };

    let mut final_lines: Vec<String> = Vec::with_capacity(out.len());
    let mut in_proxy_groups = false;
    let mut i = 0;
    while i < out.len() {
        let line = &out[i];
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !trimmed.is_empty() && !trimmed.starts_with('#');
        if is_top {
            in_proxy_groups = trimmed == "proxy-groups:";
            final_lines.push(line.clone());
            i += 1;
            continue;
        }

        if in_proxy_groups && trimmed.starts_with("- name:") {
            // Собираем границы текущей группы до следующего `- name:` или top-level секции
            let group_start = i;
            let mut group_end = i + 1;
            while group_end < out.len() {
                let gl = &out[group_end];
                let gt = gl.trim();
                let g_top = !gl.starts_with(' ') && !gt.is_empty();
                if g_top || gt.starts_with("- name:") {
                    break;
                }
                group_end += 1;
            }

            let mut group_slice = out[group_start..group_end].to_vec();
            let mut has_proxies_key = false;
            let mut has_active_use = false;
            let mut has_disabled_use = false;
            let mut has_include_all = false;
            let mut use_idx: Option<usize> = None;
            let mut use_ind = 0usize;

            for gl in group_slice.iter_mut() {
                let gt = gl.trim().to_string();
                let ind = gl.len() - gl.trim_start().len();
                let spaces = " ".repeat(ind);
                if has_any_disabled {
                    if gt == "include-all: true" || gt == "include-all-providers: true" {
                        *gl = format!("{spaces}# {gt} # xk-disabled-include-all");
                        has_include_all = true;
                    } else if gt == "# include-all: true # xk-disabled-include-all"
                        || gt == "# include-all-providers: true # xk-disabled-include-all"
                    {
                        has_include_all = true;
                    }
                } else if gt == "# include-all: true # xk-disabled-include-all" {
                    *gl = format!("{spaces}include-all: true");
                } else if gt == "# include-all-providers: true # xk-disabled-include-all" {
                    *gl = format!("{spaces}include-all-providers: true");
                }
            }

            for (idx, gl) in group_slice.iter().enumerate() {
                let gt = gl.trim();
                if gt == "proxies:" || gt.starts_with("proxies:") {
                    has_proxies_key = true;
                } else if gt.starts_with("use: [") || gt.starts_with("use:[") {
                    if !gt.ends_with("[]") {
                        has_active_use = true;
                    }
                } else if is_block_use_key(gt) {
                    use_idx = Some(idx);
                    use_ind = gl.len() - gl.trim_start().len();
                } else if gt.starts_with("# use-disabled:") {
                    has_disabled_use = true;
                }
            }

            if let Some(uidx) = use_idx {
                let mut active_items = 0usize;
                for gl in &group_slice[uidx + 1..] {
                    let gt = gl.trim();
                    if gt.is_empty() {
                        continue;
                    }
                    let ind = gl.len() - gl.trim_start().len();
                    if ind <= use_ind {
                        break;
                    }
                    if gt.starts_with('-') {
                        active_items += 1;
                    }
                }
                if active_items > 0 {
                    has_active_use = true;
                } else {
                    let spaces = " ".repeat(use_ind);
                    group_slice[uidx] = format!("{spaces}# use-disabled:");
                    has_disabled_use = true;
                }
            }

            let prop_indent = group_slice
                .get(1)
                .map(|l| l.len() - l.trim_start().len())
                .filter(|&n| n > 0)
                .unwrap_or(4);
            let sp = " ".repeat(prop_indent);

            if has_any_disabled && has_include_all && use_idx.is_none() && !has_active_use && !has_disabled_use {
                if !active_yaml_providers.is_empty() {
                    group_slice.push(format!("{sp}use: # xk-auto-use"));
                    for ap in &active_yaml_providers {
                        group_slice.push(format!("{sp}  - {ap} # xk-auto-use"));
                    }
                    has_active_use = true;
                } else if !has_proxies_key {
                    group_slice.push(format!("{sp}proxies: # xk-empty-use-fallback"));
                    group_slice.push(format!("{sp}  - DIRECT # xk-empty-use-fallback"));
                    has_proxies_key = true;
                }
            }

            if !has_active_use && has_disabled_use && !has_proxies_key {
                group_slice.push(format!("{sp}proxies: # xk-empty-use-fallback"));
                group_slice.push(format!("{sp}  - DIRECT # xk-empty-use-fallback"));
            }

            final_lines.extend(group_slice);
            i = group_end;
            continue;
        }

        final_lines.push(line.clone());
        i += 1;
    }

    let is_crlf = yaml.contains("\r\n");
    let eol = if is_crlf { "\r\n" } else { "\n" };
    Ok(final_lines.join(eol))
}

/// Находит позицию query-параметра `hwid=` с проверкой границы `?` или `&` (BUG-041:
/// не матчит `myhwid=` и безопасен для многобайтового UTF-8 перед `hwid=`).
fn find_hwid_query_param(line: &str) -> Option<usize> {
    let mut offset = 0usize;
    while let Some(rel) = line[offset..].find("hwid=") {
        let pos = offset + rel;
        let prefix = &line[..pos];
        if prefix.ends_with('?') || prefix.ends_with('&') {
            return Some(pos);
        }
        offset = pos + 5;
    }
    None
}

/// Простой percent-encoding значения query-параметра URL (RFC 3986 unreserved).
fn url_encode_query_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(*b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{:02X}", b);
        }
    }
    out
}

fn replace_hwid_in_url_line(line: &str, new_hwid_raw: &str) -> String {
    if let Some(pos) = find_hwid_query_param(line) {
        let after = &line[pos + 5..];
        let end_pos = after.find(['&', '"', '\'', ' ', '\r', '\n']).unwrap_or(after.len());
        let encoded = url_encode_query_value(new_hwid_raw);
        format!("{}hwid={}{}", &line[..pos], encoded, &after[end_pos..])
    } else {
        line.to_string()
    }
}

fn remove_hwid_from_url_line(line: &str) -> String {
    if let Some(pos) = find_hwid_query_param(line) {
        let prefix = &line[..pos];
        let was_question = prefix.ends_with('?');
        let start_pos = pos - 1; // безопасно: '?' и '&' — однобайтовые ASCII символы
        let after = &line[pos + 5..];
        let end_pos = after.find(['&', '"', '\'', ' ', '\r', '\n']).unwrap_or(after.len());
        let rest = &after[end_pos..];
        if was_question && rest.starts_with('&') {
            format!("{}?{}", &line[..start_pos], &rest[1..])
        } else {
            format!("{}{}", &line[..start_pos], rest)
        }
    } else {
        line.to_string()
    }
}

/// Применяет обновление/удаление HWID к буферу строк одного блока провайдера (BUG-041:
/// не вставляет дублирующий ключ `header:`, если `header:` идёт после `interval:`).
fn rewrite_provider_block_hwid(
    block: &[String],
    raw_hwid: Option<&str>,
    clean_hwid: Option<&str>,
) -> Vec<String> {
    let mut out = Vec::with_capacity(block.len() + 2);
    let mut in_header = false;
    let mut header_indent = 4usize;
    let mut handled_hwid = false;

    for line in block {
        let trimmed = line.trim();
        if trimmed.starts_with("url:") {
            let url_line = if let Some(hwid_raw) = raw_hwid {
                replace_hwid_in_url_line(line, hwid_raw)
            } else {
                remove_hwid_from_url_line(line)
            };
            out.push(url_line);
            continue;
        }

        if trimmed == "header:" || trimmed.starts_with("header: ") {
            in_header = true;
            header_indent = line.len() - line.trim_start().len();
            out.push(line.clone());
            continue;
        }

        if in_header {
            let indent = line.len() - line.trim_start().len();
            if indent > header_indent {
                if trimmed.starts_with("x-hwid:") {
                    if let Some(hwid) = clean_hwid {
                        let prefix = &line[..indent];
                        out.push(format!("{prefix}x-hwid: [\"{hwid}\"]"));
                        handled_hwid = true;
                    }
                    continue;
                }
            } else if !trimmed.is_empty() {
                in_header = false;
                if !handled_hwid {
                    if let Some(hwid) = clean_hwid {
                        let prefix = " ".repeat(header_indent + 2);
                        out.push(format!("{prefix}x-hwid: [\"{hwid}\"]"));
                        handled_hwid = true;
                    }
                }
            }
        }

        out.push(line.clone());
    }

    if in_header && !handled_hwid {
        if let Some(hwid) = clean_hwid {
            let prefix = " ".repeat(header_indent + 2);
            out.push(format!("{prefix}x-hwid: [\"{hwid}\"]"));
            handled_hwid = true;
        }
    }

    if !handled_hwid {
        if let Some(hwid) = clean_hwid {
            out.push(format!("    header:\n      x-hwid: [\"{hwid}\"]"));
        }
    }

    out
}

/// Обновить или удалить HWID подписки в config.yaml (в блоке header и query string URL)
pub fn update_provider_hwid_in_yaml(yaml: &str, provider_id: &str, new_hwid: Option<&str>) -> Result<String, String> {
    let id = provider_id.trim();
    if !crate::config::is_valid_provider_id(id) {
        return Err(format!("Некорректный ID подписки '{id}'"));
    }
    let raw_hwid = new_hwid.map(str::trim).filter(|s| !s.is_empty());
    if let Some(h) = raw_hwid {
        if h.contains('\n') || h.contains('\r') || h.chars().any(|c| c.is_control()) {
            return Err("Недопустимые управляющие символы в HWID".into());
        }
    }

    let is_crlf = yaml.contains("\r\n");
    let eol = if is_crlf { "\r\n" } else { "\n" };

    let escaped_hwid_owned = raw_hwid.map(|h| h.replace('\\', "\\\\").replace('"', "\\\""));
    let clean_hwid = escaped_hwid_owned.as_deref();

    let mut out: Vec<String> = Vec::new();
    let mut in_providers = false;
    let mut in_target_provider = false;
    let mut found_provider = false;
    let mut target_block: Vec<String> = Vec::new();

    for line in yaml.lines() {
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !trimmed.is_empty() && !trimmed.starts_with('#');

        if line.trim_end() == "proxy-providers:" {
            in_providers = true;
            out.push(line.to_string());
            continue;
        }

        if in_providers && is_top {
            if in_target_provider {
                out.extend(rewrite_provider_block_hwid(&target_block, raw_hwid, clean_hwid));
                target_block.clear();
                in_target_provider = false;
            }
            in_providers = false;
            out.push(line.to_string());
            continue;
        }

        if in_providers {
            if line.starts_with("  ") && !line.starts_with("   ") && trimmed.ends_with(':') && !trimmed.starts_with('-') {
                let cur = trimmed.trim_end_matches(':').trim();
                if in_target_provider {
                    out.extend(rewrite_provider_block_hwid(&target_block, raw_hwid, clean_hwid));
                    target_block.clear();
                }
                if cur.eq_ignore_ascii_case(id) {
                    in_target_provider = true;
                    found_provider = true;
                } else {
                    in_target_provider = false;
                }
                out.push(line.to_string());
                continue;
            }

            if in_target_provider {
                target_block.push(line.to_string());
                continue;
            }
        }

        out.push(line.to_string());
    }

    if in_target_provider {
        out.extend(rewrite_provider_block_hwid(&target_block, raw_hwid, clean_hwid));
    }

    if !found_provider {
        return Err(format!("Подписка с ID '{id}' не найдена в config.yaml"));
    }

    Ok(out.join(eol))
}

/// Домены: очистка и нормализация (нижний регистр, без портов/протоколов/путей/userinfo).
/// Синтаксис домена для правил DOMAIN-SUFFIX (баг 120): метки из букв, цифр, `-` и `_`, без пустых меток.
/// Запятая, скобки, кавычки и пробелы недопустимы — они ломают правило и всю секцию rules.
/// Локальные зоны (.lan/.local) разрешены: их добавляют в «Напрямую» для устройств домашней сети.
pub fn is_valid_rule_domain(d: &str) -> bool {
    !d.is_empty()
        && d.len() <= 253
        && !d.contains('/')
        && d.parse::<std::net::IpAddr>().is_err()
        && d.contains('.')
        && d.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

/// Извлекает и нормализует IP/CIDR (`IPv4 -> /32`, `IPv6 -> /128`) из списка доменных правил.
pub fn sanitize_ip_cidrs(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = list
        .iter()
        .map(|s| s.trim())
        .filter(|s| crate::config::is_valid_ip_or_cidr(s))
        .filter_map(super::policy_routing::format_src_ip_cidr)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Цель правила без символов, ломающих разбор правил Mihomo (баг 119).
pub fn is_safe_rule_target(t: &str) -> bool {
    !t.is_empty() && !t.chars().any(|c| matches!(c, ',' | '(' | ')' | '\'' | '"' | '\n' | '\r' | '#'))
}

pub fn sanitize_domains(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = list
        .iter()
        .map(|d| crate::config::normalize_domain(d))
        .filter(|d| is_valid_rule_domain(d))
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
pub use n13_n14_tests::section_end_offset;

#[cfg(test)]
mod n13_n14_tests {
    use super::*;

    pub fn section_end_offset(yaml: &str, section: &str) -> Result<usize, String> {
        let mut offset = 0;
        let mut found = None;
        for line in yaml.split_inclusive('\n') {
            if line.trim_end() == section {
                if found.is_some() { return Err(format!("Повторная секция {}", section)); }
                found = Some(offset + section.len());
            }
            offset += line.len();
        }
        found.ok_or_else(|| format!("В конфиге нет секции {}", section))
    }

    #[test]
    fn regression_n13_parse_provider_names_skips_comments() {
        let yaml = "proxy-providers:\n# comment\n  geodema:\n    type: http\n";
        assert_eq!(parse_provider_names(yaml), vec!["geodema".to_string()]);
    }

    #[test]
    fn regression_n14_add_provider_to_proxy_groups_dedups_quoted_id() {
        let yaml = "proxy-groups:\n  - name: PROXY\n    type: select\n    use: [\"geodema\"]\n";
        let out = add_provider_to_proxy_groups(yaml, "geodema");
        assert_eq!(out.trim_end(), yaml.trim_end(), "N14: провайдер в кавычках не должен дублироваться");
    }

    #[test]
    fn regression_audit_031_update_provider_hwid_rejects_yaml_injection() {
        let yaml = "proxy-providers:\n  geodema:\n    type: http\n    url: https://example.com\n";
        assert!(update_provider_hwid_in_yaml(yaml, "../evil", Some("abc")).is_err());
        assert!(update_provider_hwid_in_yaml(yaml, "geodema", Some("abc\n    evil: true")).is_err());
        let ok = update_provider_hwid_in_yaml(yaml, "geodema", Some("hw\"123")).unwrap();
        assert!(ok.contains("x-hwid: [\"hw\\\"123\"]"), "HWID quotes must be escaped: {ok}");
    }

    #[test]
    fn test_aud27_add_file_provider_rejects_forbidden_chars_and_quotes_yaml() {
        let yaml = "proxy-providers:\n  existing:\n    type: http\n";
        assert!(add_file_provider_to_yaml(yaml, "bad\nid", "./p.yaml", None, None).is_err());
        assert!(add_file_provider_to_yaml(yaml, "ok_id", "./p\"\n.yaml", None, None).is_err());
        assert!(add_file_provider_to_yaml(yaml, "ok_id", "./p.yaml", Some("https://ex.com\"evil"), None).is_err());
        let ok = add_file_provider_to_yaml(yaml, "ok_id", "./providers\\test.yaml", None, None).unwrap();
        assert!(ok.contains("path: \"./providers\\\\test.yaml\""), "path must use yaml_quote: {ok}");
    }

    #[test]
    fn regression_bug_013_add_providers_validate_id_hc_url_and_quote_path() {
        let base = "proxy-providers:\n";
        assert!(add_provider_to_yaml_full(base, "sub: bad", "https://example.com", None, None, None, None).is_err());
        assert!(add_file_provider_to_yaml(base, "sub: bad", "./p.yaml", None, None).is_err());
        assert!(add_file_provider_to_yaml(base, "ok_sub", "./p.yaml", Some("ftp://bad"), None).is_err());
        assert!(add_service_file_provider_to_yaml(base, "sub: bad", "./p.yaml").is_err());
        let svc = add_service_file_provider_to_yaml(base, "svc_ok", "./providers/a\"b.yaml").unwrap();
        assert!(svc.contains("path: \"./providers/a\\\"b.yaml\""), "service provider path must be yaml_quoted:\n{svc}");
        assert!(crate::transaction::validate_yaml_syntax(&svc).is_ok(), "service provider YAML must be valid:\n{svc}");
    }

    #[test]
    fn regression_bug_041_update_provider_hwid_no_duplicate_header_and_utf8_url_safe() {
        let base = "proxy-providers:\n";
        let with_prov = add_provider_to_yaml_full(
            base,
            "sub1",
            "https://example.com/путь?myhwid=keep&hwid=old",
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let updated = update_provider_hwid_in_yaml(&with_prov, "sub1", Some("hw 1&2")).unwrap();
        assert_eq!(updated.matches("    header:").count(), 1, "must not duplicate header: key:\n{updated}");
        assert!(updated.contains("myhwid=keep"), "must not touch myhwid=:\n{updated}");
        assert!(updated.contains("hwid=hw%201%262"), "URL hwid must be percent-encoded:\n{updated}");
        assert!(crate::transaction::validate_yaml_syntax(&updated).is_ok(), "updated YAML must be valid:\n{updated}");

        // Проверка удаления hwid без паники на UTF-8 перед hwid=
        let utf8_yaml = "proxy-providers:\n  sub2:\n    type: http\n    url: \"https://ex.com/кириллицаhwid=nope&hwid=del\"\n";
        let removed = update_provider_hwid_in_yaml(utf8_yaml, "sub2", None).unwrap();
        assert!(removed.contains("кириллицаhwid=nope"));
        assert!(!removed.contains("&hwid=del"));
    }

    #[test]
    fn regression_bug_042_sync_disabled_providers_handles_malformed_use_disabled_no_panic() {
        let yaml1 = "proxy-groups:\n  - name: PROXY\n    # use-disabled: ]\n";
        let _ = sync_disabled_providers_in_yaml(yaml1, &[]).expect("must not panic on ']'");
        let yaml2 = "proxy-groups:\n  - name: PROXY\n    # use-disabled: кириллица]\n";
        let _ = sync_disabled_providers_in_yaml(yaml2, &[]).expect("must not panic on UTF-8 without '['");
    }
}
