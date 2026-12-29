use super::*;

pub const ROUTING_PRESETS_BEGIN: &str = "# --- AUTO-ROUTING-PRESETS-BEGIN ---";
pub const ROUTING_PRESETS_END: &str = "# --- AUTO-ROUTING-PRESETS-END ---";
pub const ZXC_PROVIDERS_BEGIN: &str = "# --- AUTO-ZXC-RULE-PROVIDERS-BEGIN ---";
pub const ZXC_PROVIDERS_END: &str = "# --- AUTO-ZXC-RULE-PROVIDERS-END ---";

/// Локально вшитый шаблон маршрутизации Mihomo «Только заблокированное» (refilter + zkeenip, на базе zxc-rv).
pub const MIHOMO_ZXC_BLOCKED_TEMPLATE: &str = include_str!("mihomo_zxc_blocked.yaml");

pub const GAME_DOWNLOAD_DOMAINS: &[&str] = &[
    "steamcontent.com",
    "steampipe.akamaized.net",
    "gst.prod.dl.playstation.net",
    "gs2.ww.prod.dl.playstation.net",
    "assets1.xboxlive.com",
    "xvcf1.xboxlive.com",
    "dlassets.xboxlive.com",
    "fastly-download.epicgames.com",
    "epicgames-download1.akamaized.net",
    "download.epicgames.com",
];

/// Безопасное удаление блока между парными маркерами `begin` и `end` (BUG-099).
/// Если в файле присутствует `begin`, но отсутствует парный `end` (битый/обрезанный вручную YAML),
/// функция НЕ удаляет хвост файла — удаляется только сиротская строка `begin` (и сохраняется остаток YAML).
pub(crate) fn strip_marker_block_safe(yaml: &str, begin: &str, end: &str) -> String {
    if !yaml.contains(begin) {
        return yaml.to_string();
    }
    let eol = if yaml.contains("\r\n") { "\r\n" } else { "\n" };
    let had_trailing = yaml.ends_with('\n');
    let lines: Vec<&str> = yaml.lines().collect();

    // Проверяем, есть ли парный `end` после каждого `begin`.
    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    let mut i = 0usize;
    while i < lines.len() {
        let t = lines[i].trim();
        if t == begin {
            // Ищем закрывающий `end` после текущей позиции
            if let Some(rel_end) = lines[i + 1..].iter().position(|l| l.trim() == end) {
                i = i + 1 + rel_end + 1;
                continue;
            } else {
                // Сиротский `begin` без парного `end` — удаляем только саму строку маркера, хвост не трогаем
                i += 1;
                continue;
            }
        }
        if t == end {
            i += 1;
            continue;
        }
        out.push(lines[i]);
        i += 1;
    }

    let mut joined = out.join(eol);
    if had_trailing && !joined.ends_with(eol) && !joined.is_empty() {
        joined.push_str(eol);
    }
    joined
}

fn strip_marker_block(yaml: &str, begin: &str, end: &str) -> String {
    strip_marker_block_safe(yaml, begin, end)
}

/// Удалить авто-блоки пресетов маршрутизации и zxc-rv rule-providers.
pub fn remove_routing_presets_rules(yaml: &str) -> String {
    let s = strip_marker_block(yaml, ROUTING_PRESETS_BEGIN, ROUTING_PRESETS_END);
    strip_marker_block(&s, ZXC_PROVIDERS_BEGIN, ZXC_PROVIDERS_END)
}

/// Квотирование строки для YAML flow-mapping (`{ proxy: "..." }`), если есть спецсимволы (BUG-139).
fn yaml_flow_scalar(s: &str) -> String {
    if s.chars().any(|c| matches!(c, ',' | '{' | '}' | '[' | ']' | ':' | '#' | '"' | '\'' | ' ' | '\t')) {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

/// Извлекает пары `(name, full_line)` из секции `rule-providers:` шаблона `MIHOMO_ZXC_BLOCKED_TEMPLATE`.
fn parse_zxc_template_providers(proxy_target: &str) -> Vec<(String, String)> {
    let mut in_section = false;
    let mut res = Vec::new();
    let quoted_target = yaml_flow_scalar(proxy_target);
    for line in MIHOMO_ZXC_BLOCKED_TEMPLATE.lines() {
        let t = line.trim();
        if !line.starts_with(' ') && !t.is_empty() && !t.starts_with('#') {
            in_section = t == "rule-providers:";
            continue;
        }
        if !in_section || t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some((key, _)) = t.split_once(':') {
            let name = key.trim().to_string();
            let rendered = line.replace("__PROXY__", &quoted_target);
            res.push((name, rendered));
        }
    }
    res
}

/// Извлекает список правил из секции `rules:` шаблона `MIHOMO_ZXC_BLOCKED_TEMPLATE`.
fn parse_zxc_template_rules(proxy_target: &str) -> Vec<String> {
    let mut in_section = false;
    let mut res = Vec::new();
    for line in MIHOMO_ZXC_BLOCKED_TEMPLATE.lines() {
        let t = line.trim();
        if !line.starts_with(' ') && !t.is_empty() && !t.starts_with('#') {
            in_section = t == "rules:";
            continue;
        }
        if !in_section || t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t.starts_with("- ") {
            res.push(format!("  {}", t.replace("__PROXY__", proxy_target)));
        }
    }
    res
}

/// Собирает существующие имена провайдеров в секции `rule-providers:` (вне нашего авто-блока).
/// BUG-139: определяем отступ первого элемента динамически, не хардкодим `indent == 2`.
fn collect_existing_rule_provider_names(lines: &[&str]) -> std::collections::HashSet<String> {
    let mut names = std::collections::HashSet::new();
    let mut in_rp = false;
    let mut item_indent: Option<usize> = None;
    for line in lines {
        let t = line.trim();
        if !line.starts_with(' ') && !t.is_empty() && !t.starts_with('#') {
            in_rp = t == "rule-providers:";
            item_indent = None;
            continue;
        }
        if !in_rp || t.is_empty() || t.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            continue;
        }
        let expected = *item_indent.get_or_insert(indent);
        if indent == expected {
            if let Some((k, _)) = t.split_once(':') {
                names.insert(k.trim().to_string());
            }
        }
    }
    names
}

fn strip_empty_rule_providers_header(yaml: &str) -> String {
    let eol = if yaml.contains("\r\n") { "\r\n" } else { "\n" };
    let had_trailing = yaml.ends_with('\n');
    let lines: Vec<&str> = yaml.lines().collect();
    let Some(rp_pos) = lines.iter().position(|l| !l.starts_with(' ') && l.trim() == "rule-providers:") else {
        return yaml.to_string();
    };
    let mut end = rp_pos + 1;
    let mut has_child = false;
    while end < lines.len() {
        let l = lines[end];
        let t = l.trim();
        if t.is_empty() || t.starts_with('#') {
            end += 1;
        } else if l.starts_with(' ') || l.starts_with('\t') {
            has_child = true;
            break;
        } else {
            break;
        }
    }
    if has_child {
        return yaml.to_string();
    }
    let mut out = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        if i != rp_pos {
            out.push(*line);
        }
    }
    let mut joined = out.join(eol);
    if had_trailing && !joined.ends_with(eol) && !joined.is_empty() {
        joined.push_str(eol);
    }
    joined
}

fn sync_zxc_rule_providers(yaml: &str, enable: bool, proxy_target: &str) -> String {
    let without_auto = strip_marker_block(yaml, ZXC_PROVIDERS_BEGIN, ZXC_PROVIDERS_END);
    if !enable {
        return strip_empty_rule_providers_header(&without_auto);
    }

    let eol = if yaml.contains("\r\n") { "\r\n" } else { "\n" };
    let had_trailing = yaml.ends_with('\n');
    let lines: Vec<&str> = without_auto.lines().collect();
    let existing = collect_existing_rule_provider_names(&lines);

    let mut block: Vec<String> = Vec::new();
    block.push(format!("  {ZXC_PROVIDERS_BEGIN}"));
    for (name, line) in parse_zxc_template_providers(proxy_target) {
        if !existing.contains(&name) {
            block.push(line);
        }
    }
    block.push(format!("  {ZXC_PROVIDERS_END}"));

    // Если все провайдеры уже прописаны вручную, ничего не дублируем
    if block.len() <= 2 {
        return strip_empty_rule_providers_header(&without_auto);
    }

    let rp_pos = lines.iter().position(|l| !l.starts_with(' ') && l.trim() == "rule-providers:");
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + block.len() + 2);

    if let Some(start) = rp_pos {
        let mut end = start + 1;
        while end < lines.len() {
            let l = lines[end];
            let t = l.trim();
            if t.is_empty() || t.starts_with('#') || l.starts_with(' ') || l.starts_with('\t') {
                end += 1;
            } else {
                break;
            }
        }
        for (i, line) in lines.iter().enumerate() {
            if i == end {
                out.extend(block.iter().cloned());
            }
            out.push((*line).to_string());
        }
        if end >= lines.len() {
            out.extend(block);
        }
    } else {
        let rules_pos = lines
            .iter()
            .position(|l| !l.starts_with(' ') && l.trim() == "rules:")
            .unwrap_or(lines.len());
        for (i, line) in lines.iter().enumerate() {
            if i == rules_pos {
                out.push("rule-providers:".to_string());
                out.extend(block.iter().cloned());
            }
            out.push((*line).to_string());
        }
        if rules_pos >= lines.len() {
            out.push("rule-providers:".to_string());
            out.extend(block);
        }
    }

    let mut joined = out.join(eol);
    if had_trailing && !joined.ends_with(eol) && !joined.is_empty() {
        joined.push_str(eol);
    }
    joined
}

/// Применяет пресеты маршрутизации (`blocked_only` по шаблону zxc-rv или `all_except_ru`),
/// локальные домены, NTP, торренты (независимо от Zapret) и игровые загрузки.
/// Блок вставляется перед финальным `MATCH,...`, сохраняя приоритет пользовательских правил выше.
pub fn apply_routing_presets_rules(yaml: &str, cfg: &crate::config::AppConfig) -> String {
    let presets = &cfg.routing_presets;
    let is_blocked_only = presets.proxy_mode.trim().is_empty()
        || presets.proxy_mode.trim().eq_ignore_ascii_case("blocked_only");

    let raw_target = find_proxy_target_group(yaml);
    let proxy_target = if raw_target.trim().is_empty() {
        "PROXY".to_string()
    } else {
        raw_target
    };

    let with_providers = sync_zxc_rule_providers(yaml, is_blocked_only, &proxy_target);
    let cleaned = strip_marker_block(&with_providers, ROUTING_PRESETS_BEGIN, ROUTING_PRESETS_END);

    let eol = if yaml.contains("\r\n") { "\r\n" } else { "\n" };
    let had_trailing = yaml.ends_with('\n');
    let lines: Vec<&str> = cleaned.lines().collect();

    let Some(rules_pos) = lines.iter().position(|l| !l.starts_with(' ') && l.trim_end() == "rules:") else {
        return cleaned;
    };
    let mut rules_end = lines.len();
    for (idx, line) in lines.iter().enumerate().skip(rules_pos + 1) {
        let t = line.trim();
        if !line.starts_with(' ') && !t.is_empty() && !t.starts_with('#') {
            rules_end = idx;
            break;
        }
    }

    // Ищем последний MATCH,... в секции rules: (вне AUTO-блоков)
    let mut in_auto = false;
    let mut last_match_idx: Option<usize> = None;
    for (idx, line) in lines.iter().enumerate().take(rules_end).skip(rules_pos + 1) {
        let t = line.trim();
        if t.starts_with("# --- AUTO-") && t.ends_with("-BEGIN ---") {
            in_auto = true;
            continue;
        }
        if t.starts_with("# --- AUTO-") && t.ends_with("-END ---") {
            in_auto = false;
            continue;
        }
        if in_auto || t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some(body) = t.strip_prefix("- ") {
            if body.trim().to_ascii_uppercase().starts_with("MATCH,") {
                last_match_idx = Some(idx);
            }
        }
    }

    // Собираем блок AUTO-ROUTING-PRESETS
    let mut block: Vec<String> = Vec::new();
    block.push(format!("  {ROUTING_PRESETS_BEGIN}"));

    // 1. Локальные домены и NTP
    block.push("  - DOMAIN-SUFFIX,local,DIRECT".to_string());
    block.push("  - DOMAIN-SUFFIX,lan,DIRECT".to_string());
    block.push("  - DOMAIN-SUFFIX,home.arpa,DIRECT".to_string());
    block.push("  - DST-PORT,123,DIRECT".to_string());

    // 2. Трекеры (сайты) и Торренты (P2P) — два независимых переключателя (работают всегда, независимо от zapret.enabled)
    let trackers_target = if presets.torrent_trackers_mode.trim().eq_ignore_ascii_case("direct") {
        "DIRECT"
    } else {
        proxy_target.as_str()
    };
    let torrent_target = if presets.torrent_mode.trim().eq_ignore_ascii_case("proxy") {
        proxy_target.as_str()
    } else {
        "DIRECT"
    };
    for d in TORRENT_DOMAINS {
        let domain_target = if *d == "retracker.local" {
            "DIRECT"
        } else {
            trackers_target
        };
        block.push(format!("  - DOMAIN-SUFFIX,{d},{domain_target}"));
    }
    block.push(format!("  - DST-PORT,6881-6889,{torrent_target}"));
    let mut seen_ports = std::collections::BTreeSet::new();
    for &p in &presets.torrent_client_ports {
        // BUG-139: системные порты (DNS/HTTPS/AGH) не должны утекать в DIRECT через торрент-правило
        if p == 0 || matches!(p, 53 | 443 | 5353 | 5354) {
            continue;
        }
        if seen_ports.insert(p) {
            block.push(format!("  - SRC-PORT,{p},{torrent_target}"));
            block.push(format!("  - DST-PORT,{p},{torrent_target}"));
        }
    }

    // 3. Игровые загрузки (CDN Steam/PS/Xbox/Epic -> DIRECT)
    if presets.game_downloads_direct {
        for d in GAME_DOWNLOAD_DOMAINS {
            block.push(format!("  - DOMAIN-SUFFIX,{d},DIRECT"));
        }
    }

    // 4. Приватные сети всегда напрямую
    block.push("  - GEOIP,private,DIRECT,no-resolve".to_string());

    // 5. Основная сетка правил в зависимости от режима
    if is_blocked_only {
        for rule in parse_zxc_template_rules(&proxy_target) {
            block.push(rule);
        }
    } else if presets.ru_tlds_direct {
        block.push("  - DOMAIN-SUFFIX,ru,DIRECT".to_string());
        block.push("  - DOMAIN-SUFFIX,su,DIRECT".to_string());
        block.push("  - DOMAIN-SUFFIX,xn--p1ai,DIRECT".to_string());
        block.push("  - GEOSITE,category-ru,DIRECT".to_string());
        block.push("  - GEOIP,RU,DIRECT".to_string());
    }

    block.push(format!("  {ROUTING_PRESETS_END}"));

    let final_match = if is_blocked_only {
        "  - MATCH,DIRECT".to_string()
    } else {
        format!("  - MATCH,{proxy_target}")
    };

    let mut out: Vec<String> = Vec::with_capacity(lines.len() + block.len() + 2);
    if let Some(m_idx) = last_match_idx {
        for (i, line) in lines.iter().enumerate() {
            if i == m_idx {
                out.extend(block.iter().cloned());
                out.push(final_match.clone());
            } else {
                out.push((*line).to_string());
            }
        }
    } else {
        for (i, line) in lines.iter().enumerate() {
            if i == rules_end {
                out.extend(block.iter().cloned());
                out.push(final_match.clone());
            }
            out.push((*line).to_string());
        }
        if rules_end >= lines.len() {
            out.extend(block);
            out.push(final_match);
        }
    }

    let mut joined = out.join(eol);
    if had_trailing && !joined.ends_with(eol) && !joined.is_empty() {
        joined.push_str(eol);
    }
    joined
}

/// Блок 2: Гарантирует `geodata-loader: memconservative` в корневой секции `config.yaml`
/// для снижения потребления RAM гео-базами (`geoip.dat` + `geosite.dat`) на роутерах с 256–512 МБ ОЗУ.
pub fn ensure_geodata_memconservative(yaml: &str) -> String {
    let eol = if yaml.contains("\r\n") { "\r\n" } else { "\n" };
    let had_trailing = yaml.ends_with('\n');
    let mut lines: Vec<String> = yaml.lines().map(String::from).collect();

    if let Some(pos) = lines.iter().position(|l| {
        !l.starts_with(' ') && !l.starts_with('\t') && l.trim_start().starts_with("geodata-loader:")
    }) {
        lines[pos] = "geodata-loader: memconservative".to_string();
    } else {
        let insert_idx = lines
            .iter()
            .position(|l| {
                !l.starts_with(' ') && !l.starts_with('\t') && l.trim_start().starts_with("geodata-mode:")
            })
            .map(|i| i + 1)
            .or_else(|| {
                lines.iter().position(|l| {
                    !l.starts_with(' ')
                        && !l.starts_with('\t')
                        && matches!(
                            l.trim(),
                            "proxies:" | "proxy-groups:" | "proxy-providers:" | "rule-providers:" | "rules:"
                        )
                })
            })
            .unwrap_or(0);
        lines.insert(insert_idx, "geodata-loader: memconservative".to_string());
    }

    let mut joined = lines.join(eol);
    if had_trailing && !joined.ends_with(eol) && !joined.is_empty() {
        joined.push_str(eol);
    }
    joined
}

/// Блок 2: Гарантирует разумный `udp-nat-timeout: 60` в `config.yaml` (если не задан явно),
/// чтобы DHT/P2P пиры не копили тысячи `udp ESTABLISHED` сокетов и FD внутри Mihomo.
pub fn ensure_udp_nat_timeout(yaml: &str) -> String {
    let has_timeout = yaml.lines().any(|l| {
        !l.starts_with(' ') && !l.starts_with('\t') && l.trim_start().starts_with("udp-nat-timeout:")
    });
    if has_timeout {
        return yaml.to_string();
    }
    let eol = if yaml.contains("\r\n") { "\r\n" } else { "\n" };
    let had_trailing = yaml.ends_with('\n');
    let mut lines: Vec<String> = yaml.lines().map(String::from).collect();
    let insert_idx = lines
        .iter()
        .position(|l| {
            !l.starts_with(' ')
                && !l.starts_with('\t')
                && (l.trim_start().starts_with("tproxy-port:")
                    || l.trim_start().starts_with("geodata-loader:")
                    || l.trim_start().starts_with("tcp-concurrent:"))
        })
        .map(|i| i + 1)
        .or_else(|| {
            lines.iter().position(|l| {
                !l.starts_with(' ')
                    && !l.starts_with('\t')
                    && matches!(
                        l.trim(),
                        "proxies:" | "proxy-groups:" | "proxy-providers:" | "rule-providers:" | "rules:"
                    )
            })
        })
        .unwrap_or(0);
    lines.insert(insert_idx, "udp-nat-timeout: 60".to_string());

    let mut joined = lines.join(eol);
    if had_trailing && !joined.ends_with(eol) && !joined.is_empty() {
        joined.push_str(eol);
    }
    joined
}

/// Блок 2: Убирает избыточное параллельное дублирование активных health-check у proxy-providers
/// (гарантирует `lazy: true` и интервал >= 300с в секции `proxy-providers:`).
pub fn optimize_provider_health_checks(yaml: &str) -> String {
    let eol = if yaml.contains("\r\n") { "\r\n" } else { "\n" };
    let had_trailing = yaml.ends_with('\n');
    let mut lines: Vec<String> = yaml.lines().map(String::from).collect();

    let mut in_providers = false;
    let mut in_hc = false;
    let mut hc_indent = 0usize;
    let mut hc_has_lazy = false;
    let mut hc_start_idx: Option<usize> = None;

    let mut lazy_insertions: Vec<(usize, String)> = Vec::new();

    for (i, line) in lines.iter_mut().enumerate() {
        let t = line.trim();
        let indent = line.len() - line.trim_start().len();

        if indent == 0 && !t.is_empty() && !t.starts_with('#') {
            if in_hc && !hc_has_lazy {
                if let Some(s) = hc_start_idx {
                    lazy_insertions.push((s + 1, format!("{}lazy: true", " ".repeat(hc_indent + 2))));
                }
            }
            in_hc = false;
            in_providers = t == "proxy-providers:";
            continue;
        }
        if !in_providers || t.is_empty() || t.starts_with('#') {
            continue;
        }

        if in_hc && indent <= hc_indent {
            if !hc_has_lazy {
                if let Some(s) = hc_start_idx {
                    lazy_insertions.push((s + 1, format!("{}lazy: true", " ".repeat(hc_indent + 2))));
                }
            }
            in_hc = false;
        }

        if t == "health-check:" {
            in_hc = true;
            hc_indent = indent;
            hc_has_lazy = false;
            hc_start_idx = Some(i);
            continue;
        }

        if in_hc {
            if t.starts_with("lazy:") {
                hc_has_lazy = true;
                if t == "lazy: false" {
                    *line = format!("{}lazy: true", " ".repeat(indent));
                }
            } else if let Some(rest) = t.strip_prefix("interval:") {
                if let Ok(sec) = rest.trim().parse::<u32>() {
                    if sec > 0 && sec < 300 {
                        *line = format!("{}interval: 300", " ".repeat(indent));
                    }
                }
            }
        }
    }
    if in_hc && !hc_has_lazy {
        if let Some(s) = hc_start_idx {
            lazy_insertions.push((s + 1, format!("{}lazy: true", " ".repeat(hc_indent + 2))));
        }
    }

    for (idx, ins) in lazy_insertions.into_iter().rev() {
        lines.insert(idx, ins);
    }

    let mut joined = lines.join(eol);
    if had_trailing && !joined.ends_with(eol) && !joined.is_empty() {
        joined.push_str(eol);
    }
    joined
}

#[cfg(test)]
mod wave2_routing_p2_tests {
    use super::*;

    #[test]
    fn regression_bug_139_routing_p2_all_seven_scenarios() {
        // 1. torrent_client_ports filters system ports 53/443/5353/5354 & quotes proxy_target in flow-mapping
        let mut cfg = crate::config::AppConfig::default();
        cfg.routing_presets.torrent_client_ports = vec![53, 443, 5353, 5354, 51413];
        let base = "proxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        let out = apply_routing_presets_rules(base, &cfg);
        assert!(!out.contains("DST-PORT,443,DIRECT") && !out.contains("DST-PORT,53,DIRECT"));
        assert!(out.contains("DST-PORT,51413,DIRECT"));
        let zxc = parse_zxc_template_providers("My: Proxy");
        assert!(zxc.iter().any(|(_, line)| line.contains("\"My: Proxy\"")));

        // 3. find_proxy_target_group ignores proxies: and partial matches like Proxy Select
        let y_grp = "proxies:\n  - name: Proxy\n    type: vless\nproxy-groups:\n  - name: Proxy Select\n    type: select\n  - name: MainGroup\n    type: select\n";
        assert_eq!(find_proxy_target_group(y_grp), "Proxy Select");

        // 4. apply_assignments skips commented `# rules:` and skips invalid IP without orphan group
        let y_cmt = "# proxy-groups:\n# rules:\nproxy-groups:\n  - name: PROXY\n    type: select\nrules:\n  - MATCH,PROXY\n";
        let a = vec![
            Assignment { ip: "not-an-ip".into(), name: "Bad".into(), server: Some("S1".into()) },
            Assignment { ip: "192.168.1.50".into(), name: "PC".into(), server: Some("S1".into()) },
        ];
        let res = apply_assignments(y_cmt, &a, &["p1".into()], &[]).unwrap();
        assert!(!res.contains("Bad"), "invalid IP must not leave orphan group");
        assert!(res.starts_with("# proxy-groups:\n# rules:\nproxy-groups:\n"), "must not insert under comments: {res}");

        // 6. delete_provider_from_yaml strips empty use: [] and ip_key_from_group preserves IPv6 CIDR
        let y_prov = "proxy-providers:\n  p1:\n    type: http\nproxy-groups:\n  - name: PROXY\n    type: select\n    use: [p1]\n    proxies:\n      - DIRECT\n";
        let del = delete_provider_from_yaml(y_prov, "p1").unwrap();
        assert!(!del.contains("use: []"), "must not leave empty inline use: {del}");
        assert_eq!(ip_key_from_group("DEV_2001_db8__1_64").as_deref(), Some("2001:db8::1/64"));

        // 7. inject_adguard_into_dns_list & ensure_dns_anti_poison handle inline comments after `]`
        let y_dns = "dns:\n  enable: true\n  nameserver: [1.1.1.1] # wan\nproxy-groups:\n  - name: PROXY\n    type: select\nrules:\n  - MATCH,PROXY\n";
        let with_agh = apply_adguard_dns_upstream(y_dns, 5353, true).unwrap();
        assert!(with_agh.contains("127.0.0.1:5353"), "AGH must inject even with inline comment: {with_agh}");
        let anti = ensure_dns_anti_poison(y_dns);
        assert!(anti.contains("https://1.1.1.1/dns-query"), "anti-poison must rewrite flow list with comment: {anti}");

        // 7b. collect_existing_rule_provider_names supports arbitrary indent (e.g. 4 spaces)
        let lines = vec!["rule-providers:", "    custom-rp:", "      type: http"];
        assert!(collect_existing_rule_provider_names(&lines).contains("custom-rp"));
    }
}
