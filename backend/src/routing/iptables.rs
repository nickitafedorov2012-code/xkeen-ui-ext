use super::*;

/// Извлечение порта смешанного прокси (mixed-port) из config.yaml Mihomo (баг 115)
pub fn parse_mixed_port(yaml: &str) -> Option<u16> {
    for line in yaml.lines() {
        let t = line.trim();
        if let Some(val_str) = t.strip_prefix("mixed-port:") {
            let s = val_str.trim().trim_matches('\'').trim_matches('"');
            if let Ok(p) = s.parse::<u16>() {
                if p > 0 {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// Получение mixed-port из файла config.yaml Mihomo (дефолт 7890 при отсутствии)
pub fn mihomo_mixed_port_from_path(yaml_path: &str) -> u16 {
    if let Ok(yaml) = std::fs::read_to_string(yaml_path) {
        if let Some(port) = parse_mixed_port(&yaml) {
            return port;
        }
    }
    7890
}

pub fn parse_redir_port(yaml: &str) -> Option<u16> {
    for line in yaml.lines() {
        let t = line.trim();
        if t.starts_with("redir-port:") {
            if let Some(val_str) = t.strip_prefix("redir-port:") {
                let s = val_str.trim().trim_matches('\'').trim_matches('"');
                if let Ok(p) = s.parse::<u16>() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// Извлечение порта TPROXY перехвата (tproxy-port) из config.yaml Mihomo
pub fn parse_tproxy_port(yaml: &str) -> Option<u16> {
    for line in yaml.lines() {
        let t = line.trim();
        if t.starts_with("tproxy-port:") {
            if let Some(val_str) = t.strip_prefix("tproxy-port:") {
                let s = val_str.trim().trim_matches('\'').trim_matches('"');
                if let Ok(p) = s.parse::<u16>() {
                    return Some(p);
                }
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortSource {
    FromConfig,
    Default,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RedirPorts {
    pub redir: u16,
    pub tproxy: u16,
    pub source: PortSource,
}

static REDIR_PORT_FALLBACK_WARNED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Единый источник портов redir/tproxy из config.yaml с однократным предупреждением при фоллбэке.
pub fn redir_ports(yaml: &str) -> RedirPorts {
    let r = parse_redir_port(yaml);
    let t = parse_tproxy_port(yaml);
    let source = if r.is_some() && t.is_some() {
        PortSource::FromConfig
    } else {
        PortSource::Default
    };
    let redir = r.unwrap_or(5000);
    let tproxy = t.unwrap_or(5001);
    if source == PortSource::Default
        && !REDIR_PORT_FALLBACK_WARNED.swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        crate::log_w!(
            "[ROUTING] В config.yaml не найдены порты redir-port/tproxy-port — используются значения по умолчанию ({redir}/{tproxy})"
        );
    }
    RedirPorts { redir, tproxy, source }
}
pub fn resolve_adguard_dns_endpoint_with_health(
    cfg: &crate::config::AppConfig,
    adguard_down: bool,
) -> (bool, u16, String) {
    let agh_enabled = (cfg.adguard.enabled || cfg.adblock_enabled) && !adguard_down;
    let agh_port = if cfg.adguard.dns_port > 0 { cfg.adguard.dns_port } else { 5354 };
    let local_dns = if agh_enabled {
        format!("127.0.0.1:{agh_port}")
    } else {
        "127.0.0.1:53".to_string()
    };
    (agh_enabled, agh_port, local_dns)
}

fn whitelist_local_dns_endpoint(cfg: &crate::config::AppConfig) -> (bool, u16, String) {
    resolve_adguard_dns_endpoint_with_health(cfg, crate::watchdog::is_adguard_down())
}

/// Применение всей сохраненной в AppConfig маршрутизации к сырому YAML Mihomo с сохранением фильтров провайдеров.
pub fn apply_routing_with_filters(
    yaml: &str,
    cfg: &crate::config::AppConfig,
    filters: &mut std::collections::BTreeMap<String, String>,
) -> Result<(String, usize), String> {
    let default_ips = crate::routing::policy_isolation::get_cached_default_policy_ips();
    apply_routing_with_filters_and_default_ips(yaml, cfg, filters, &default_ips)
}

/// Применение маршрутизации к YAML Mihomo с явным списком IP устройств политики по умолчанию (`default`).
pub fn apply_routing_with_filters_and_default_ips(
    yaml: &str,
    cfg: &crate::config::AppConfig,
    filters: &mut std::collections::BTreeMap<String, String>,
    default_policy_ips: &[String],
) -> Result<(String, usize), String> {
    if yaml.trim().is_empty() || !yaml.lines().any(|l| l.trim_end() == "rules:") {
        return Err("В config.yaml отсутствует секция rules:".to_string());
    }
    let mut current = sync_disabled_providers_in_yaml(yaml, &cfg.disabled_providers).unwrap_or_else(|_| yaml.to_string());
    current = ensure_active_providers_in_proxy_groups_for_cfg(&current, cfg);
    current = ensure_auto_proxy_groups(&current, cfg);
    let global_whitelist_active = cfg.whitelist.enabled
        && cfg.whitelist.enabled_by != crate::config::WhitelistEnabledBy::Devices;

    if global_whitelist_active {
        // Косяк 7: в общем режиме БС отключаем и очищаем все общие правила маршрутизации
        // и встроенные категории, оставляя только БС, vkturn-исключения, QUIC REJECT и MATCH,🛡️ Whitelist.
        current = remove_domain_blocks(&current);
        current = remove_blocks(&current);
        current = remove_gaming_rules(&current);
        current = remove_gaming_fake_ip_filter(&current);
        current = remove_zapret_hybrid_rules(&current);
        current = remove_adblock_rules(&current);
        current = remove_flow_rules(&current);
        current = remove_whitelist_rules(&current);
        current = remove_routing_presets_rules(&current);
        current = remove_quic_reject_rules(&current);
        current = crate::vkturn::remove_rules(&current);
        current = isolate_rules_for_global_whitelist(&current);

        let providers = if !cfg.mihomo.device_providers.is_empty() {
            cfg.mihomo.device_providers.clone()
        } else {
            parse_user_provider_names(&current)
        };
        let providers: Vec<String> = providers
            .into_iter()
            .filter(|p| !cfg.disabled_providers.iter().any(|dp| dp.eq_ignore_ascii_case(p)))
            .collect();

        if let Ok(with_ig) = apply_ignore_to_groups(&current, &cfg.ignore_servers) {
            current = with_ig;
        }
        if !cfg.disabled_providers.is_empty() {
            if let Ok(synced) = sync_disabled_providers_in_yaml(&current, &cfg.disabled_providers) {
                current = synced;
            }
        }
        current = apply_ignore_to_providers(&current, &cfg.ignore_servers, filters);

        let active_wl_tunnel = match cfg.whitelist.target_server.as_deref() {
            Some(s) if !s.trim().is_empty() && s.trim() != "follow_failover" => Some(s.trim()),
            _ => None,
        };
        let (agh_enabled, agh_port, local_dns) = whitelist_local_dns_endpoint(cfg);
        current = apply_whitelist_rules_with_default_ips(&current, cfg, active_wl_tunnel, default_policy_ips);
        current = apply_whitelist_dns(&current, cfg, &local_dns);
        current = apply_canary_rules_with_providers(&current, &providers);

        if cfg.adblock_enabled {
            current = apply_adblock_rules(&current, true)?;
        }
        // AUDIT-009: в global БС не восстанавливаем обычные device_routing,
        // но сохраняем per-device группы для закреплённых БС-устройств (whitelist.devices с server)
        let mut wl_pinned_assignments = Vec::new();
        for d in &cfg.whitelist.devices {
            if d.enabled {
                if let Some(ref srv) = d.server {
                    if !srv.trim().is_empty() && !d.ip.trim().is_empty() {
                        wl_pinned_assignments.push(Assignment {
                            ip: d.ip.clone(),
                            name: d.name.clone().unwrap_or_default(),
                            server: Some(srv.clone()),
                        });
                    }
                }
            }
        }
        if !wl_pinned_assignments.is_empty() {
            let pinned = pinned_whitelist_ips(cfg);
            current = apply_assignments(&current, &wl_pinned_assignments, &providers, &pinned)?;
        }

        if let Err(e) = apply_adguard_dns_upstream(&current, agh_port, agh_enabled).map(|s| current = s) {
            if agh_enabled && current.lines().any(|l| l.trim_end() == "dns:") {
                return Err(e);
            }
        }
        if cfg.vkturn.enabled {
            current = crate::vkturn::apply_rules(&current, &cfg.vkturn)?;
        } else if let Ok(with_vkturn) = crate::vkturn::apply_rules(&current, &cfg.vkturn) {
            current = with_vkturn;
        }
        current = ensure_tcp_concurrent(&current);
        current = ensure_sniffer_enabled(&current);
        current = ensure_geodata_memconservative(&current);
        current = ensure_udp_nat_timeout(&current);
        current = optimize_provider_health_checks(&current);
        if crate::system::is_flash_protected_storage() || cfg.fleet.managed_usb_profile {
            current = ensure_flash_safe_mihomo_profile(&current);
        }
        current = if cfg.routing_presets.block_quic {
            apply_quic_reject_rules(&current)
        } else {
            remove_quic_reject_rules(&current)
        };
        let (sanitized, replaced) = sanitize_rule_targets(&current);
        for r in &replaced {
            crate::log_w!("[ROUTING] Цель правила '{r}' не является группой или прокси — заменена (INV-4)");
        }
        return Ok((sanitized, 0));
    }

    current = restore_base_rules_from_whitelist_backup(&current);

    let strict_whitelist_active = cfg.whitelist.enabled
        && cfg.whitelist.strategy == crate::config::WhitelistStrategy::StrictXKeen;
    if strict_whitelist_active {
        // StrictXKeen rebuilds these blocks after all generated routing rules. Strip
        // the previous copy first so a panel/core restart produces the same priority.
        current = remove_domain_blocks(&current);
    }

    let providers = if !cfg.mihomo.device_providers.is_empty() {
        cfg.mihomo.device_providers.clone()
    } else {
        parse_user_provider_names(&current)
    };
    let providers: Vec<String> = providers
        .into_iter()
        .filter(|p| !cfg.disabled_providers.iter().any(|dp| dp.eq_ignore_ascii_case(p)))
        .collect();

    // 1. Per-device назначения (базовый маршрут уровня устройства: SRC-IP-CIDR).
    // В обычном режиме они создаются первыми; при StrictXKeen блок пересоздаётся
    // после auto-правил, но до Whitelist catch-all.
    let mut assignments = Vec::new();
    for (ip, dr) in &cfg.device_routing {
        if let Some(srv) = dr.servers.first() {
            assignments.push(Assignment {
                ip: ip.clone(),
                name: String::new(),
                server: Some(srv.clone()),
            });
        }
    }
    // Включаем устройства с активными расписаниями (чтобы группа существовала для переключения)
    for s in &cfg.schedules {
        if s.enabled && !assignments.iter().any(|a| a.ip == s.ip) {
            let default_target = s.target_server.as_deref().unwrap_or("DIRECT");
            assignments.push(Assignment {
                ip: s.ip.clone(),
                name: String::new(),
                server: Some(default_target.to_string()),
            });
        }
    }
    // Включаем игровые устройства с выделенным сервером
    for d in &cfg.gaming.devices {
        let is_active = d.enabled;
        if is_active {
            if let Some(ref srv) = d.server {
                if !srv.trim().is_empty() && !assignments.iter().any(|a| a.ip == d.ip) {
                    assignments.push(Assignment {
                        ip: d.ip.clone(),
                        name: d.name.clone(),
                        server: Some(srv.clone()),
                    });
                }
            }
        }
    }
    // BUG-043: включаем устройства из cfg.whitelist.devices с закреплённым сервером (BS-PIN)
    // независимо от того, глобальный БС или WhitelistEnabledBy::Devices / StrictXKeen.
    if cfg.whitelist.enabled {
        for d in &cfg.whitelist.devices {
            if d.enabled && !d.ip.trim().is_empty() {
                if let Some(ref srv) = d.server {
                    if !srv.trim().is_empty() && !assignments.iter().any(|a| a.ip == d.ip) {
                        assignments.push(Assignment {
                            ip: d.ip.clone(),
                            name: d.name.clone().unwrap_or_default(),
                            server: Some(srv.clone()),
                        });
                    }
                }
            }
        }
    }

    let count = assignments.len();
    let pinned = pinned_whitelist_ips(cfg);
    if !strict_whitelist_active {
        if let Ok(with_devices) = apply_assignments(&current, &assignments, &providers, &pinned) {
            current = with_devices;
        }
    }

    // 2. Игнор-лист
    if let Ok(with_ig) = apply_ignore_to_groups(&current, &cfg.ignore_servers) {
        current = with_ig;
    }
    if !cfg.disabled_providers.is_empty() {
        if let Ok(synced) = sync_disabled_providers_in_yaml(&current, &cfg.disabled_providers) {
            current = synced;
        }
    }
    current = apply_ignore_to_providers(&current, &cfg.ignore_servers, filters);

    // 3. Игровой режим (приоритетный маршрут устройства и селектор-группа 🎮 Gaming)
    // Баг 15: если Zapret hybrid_discord активен, Discord направляется в DIRECT и исключается из игровых правил
    let exclude_discord = cfg.zapret.enabled && cfg.zapret.hybrid_discord;
    current = apply_gaming_rules_with_zapret(&current, &cfg.gaming, &providers, exclude_discord)?;

    let active_force = &cfg.force_domains;

    // 4. Умные гибридные правила Zapret (YouTube / Discord / GitHub / Torrents / Adult -> DIRECT, AI -> PROXY)
    // Пользовательские force_domains имеют абсолютный приоритет над DIRECT-правилами Zapret
    current = apply_zapret_hybrid_rules_with_force(&current, &cfg.zapret, active_force)?;

    // В StrictXKeen пользовательские назначения устройств ставим после auto-блоков
    // игровых режимов/Zapret и до catch-all, чтобы они не теряли свой заданный маршрут.
    if strict_whitelist_active && !assignments.is_empty() {
        current = apply_assignments(&current, &assignments, &providers, &pinned)?;
    }

    // 5. Доменные правила (DIRECT / FORCE / PER-DEVICE DOMAINS).
    // В обычном режиме сохраняется прежний порядок. В StrictXKeen эти блоки
    // накладываются после системных правил ниже, чтобы два списка настроек были первыми.
    let direct = &cfg.direct_domains;
    let device_domains = &cfg.device_domain_rules;
    if !strict_whitelist_active {
        current = apply_domain_rules(&current, direct, active_force, device_domains)?;
    }

    // 5.1. Режим белых списков: в StrictXKeen LAN catch-all следует после
    // явных назначений устройств и до остальных автоматически сгенерированных правил.
    let active_wl_tunnel = match cfg.whitelist.target_server.as_deref() {
        Some(s) if !s.trim().is_empty() && s.trim() != "follow_failover" => Some(s.trim()),
        _ => None,
    };
    let (agh_enabled, agh_port, local_dns) = whitelist_local_dns_endpoint(cfg);
    current = apply_whitelist_rules_with_default_ips(&current, cfg, active_wl_tunnel, default_policy_ips);
    current = apply_whitelist_dns(&current, cfg, &local_dns);

    // 5.2. Canary Probe: селектор-группа '🛡️ Canary Probe' и локальный слушатель 127.0.0.1:7894.
    // Нужна и failover (Canary-тест), и изолированному speedtest (баг 84), поэтому есть всегда.
    current = apply_canary_rules_with_providers(&current, &providers);

    // 5.3. Блокировка рекламы на роутере (AdBlock) — применяется ко всем устройствам
    if cfg.adblock_enabled {
        current = apply_adblock_rules(&current, true)?;
    } else if let Ok(with_adblock) = apply_adblock_rules(&current, false) {
        current = with_adblock;
    }

    // 5.4. Интеграция AdGuard Home DNS под прокси (Mihomo nameserver -> 127.0.0.1:5353/5354)
    if let Err(e) = apply_adguard_dns_upstream(&current, agh_port, agh_enabled).map(|s| current = s) {
        if agh_enabled && current.lines().any(|l| l.trim_end() == "dns:") {
            return Err(e);
        }
    }
    // 5.5. Защита от DPI/NXDOMAIN-подмены на plain UDP/53 (1.1.1.1 / 8.8.8.8 -> DoH через PROXY)
    current = ensure_dns_anti_poison(&current);

    // 6. Выделенный маршрут Google Flow & AI (высший приоритет — на самом верху секции rules)
    let flow_target = cfg.flow_server.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or("PROXY");
    let flow_group = find_flow_group_name(&current);
    if cfg.flow_server.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        current = apply_flow_rules(&current, flow_target.trim(), flow_group.as_deref())?;
    } else if let Ok(with_flow) = apply_flow_rules(&current, flow_target.trim(), flow_group.as_deref()) {
        current = with_flow;
    }

    // 7. Правила прямого обхода VK-туннеля (TURN ВК / Телемост и VPS peer) в самый верх rules:
    if cfg.vkturn.enabled {
        current = crate::vkturn::apply_rules(&current, &cfg.vkturn)?;
    } else if let Ok(with_vkturn) = crate::vkturn::apply_rules(&current, &cfg.vkturn) {
        current = with_vkturn;
    }

    // В режиме StrictXKeen пользовательские списки direct_domains/force_domains/device_domains
    // накладываются выше блока БС, но не должны вести в VPS-группу PROXY (INV-1, баг 3):
    // любые не-DIRECT/REJECT цели заменяются на группу 🛡️ Whitelist.
    if strict_whitelist_active {
        current = apply_domain_rules_with_priority_for_target(
            &current,
            direct,
            active_force,
            device_domains,
            true,
            Some(WHITELIST_GROUP_NAME),
        )?;
    }

    // 8. Пресеты маршрутизации (режим blocked_only по локальному шаблону zxc-rv или all_except_ru,
    // торренты/P2P независимо от Zapret, локальные домены, NTP, игровые загрузки) — перед MATCH.
    current = apply_routing_presets_rules(&current, cfg);

    // DNS-HE-01: параллельный TCP-дозвон Happy Eyeballs (RFC 8305) для исключения задержек YouTube
    current = ensure_tcp_concurrent(&current);
    // SNIFF-01: автоматический TLS/HTTP sniffer с override-destination: true
    current = ensure_sniffer_enabled(&current);
    // Блок 2: системная оптимизация RAM/FD/health-check Mihomo
    current = ensure_geodata_memconservative(&current);
    current = ensure_udp_nat_timeout(&current);
    current = optimize_provider_health_checks(&current);
    if crate::system::is_flash_protected_storage() || cfg.fleet.managed_usb_profile {
        current = ensure_flash_safe_mihomo_profile(&current);
    }

    // QUIC-ORD-01: управляемое отклонение QUIC строго ДО белых списков и ДО всех SRC-IP-CIDR
    current = if cfg.routing_presets.block_quic {
        apply_quic_reject_rules(&current)
    } else {
        remove_quic_reject_rules(&current)
    };

    // INV-4 (баги 12, 39, 51): страховка — цель правила обязана быть группой, статическим прокси или
    // встроенной целью. Иначе Mihomo отвергает весь конфиг. Неизвестная цель заменяется группой блока.
    let (sanitized, replaced) = sanitize_rule_targets(&current);
    for r in &replaced {
        crate::log_w!("[ROUTING] Цель правила '{r}' не является группой или прокси — заменена (INV-4)");
    }
    current = sanitized;

    Ok((current, count))
}

/// Вычисляет точный байтовый диапазон `(start, end)` поля TARGET внутри строки правила Mihomo
/// (BUG-044: структурно, чтобы не задевать `,no-resolve` при `target` = `"no"`/`"re"`/`""`).
fn rule_target_span(line: &str) -> Option<(usize, usize)> {
    let trimmed_start = line.len() - line.trim_start().len();
    let rest = &line[trimmed_start..];
    let after_dash = rest.strip_prefix("- ")?;
    let body_offset = trimmed_start + 2 + (after_dash.len() - after_dash.trim_start().len());
    let body = line[body_offset..].trim_end();
    if body.starts_with('#') || body.is_empty() {
        return None;
    }
    let upper = body.to_ascii_uppercase();
    if upper.starts_with("SUB-RULE,") {
        return None;
    }

    let (raw_start, raw_end) = if upper.starts_with("AND,") || upper.starts_with("OR,") || upper.starts_with("NOT,") {
        let close = body.rfind("),")?;
        let after = &body[close + 2..];
        let seg_len = after.find(',').unwrap_or(after.len());
        (body_offset + close + 2, body_offset + close + 2 + seg_len)
    } else if upper.starts_with("MATCH,") {
        let first_comma = body.find(',')?;
        let after = &body[first_comma + 1..];
        let seg_len = after.find(',').unwrap_or(after.len());
        (body_offset + first_comma + 1, body_offset + first_comma + 1 + seg_len)
    } else {
        let c1 = body.find(',')?;
        let after_c1 = &body[c1 + 1..];
        let c2_rel = after_c1.find(',')?;
        let c2 = c1 + 1 + c2_rel;
        let after_c2 = &body[c2 + 1..];
        let seg_len = after_c2.find(',').unwrap_or(after_c2.len());
        (body_offset + c2 + 1, body_offset + c2 + 1 + seg_len)
    };

    let seg = &line[raw_start..raw_end];
    let lead = seg.len() - seg.trim_start().len();
    let trimmed = seg.trim();
    let start = raw_start + lead;
    let end = start + trimmed.len();
    Some((start, end))
}

/// Цель правила Mihomo из строки `- TYPE,PAYLOAD,TARGET[,опции]` (MATCH — второй элемент,
/// логические AND/OR/NOT — после закрывающей скобки).
#[cfg(test)]
pub fn rule_target_of(line: &str) -> Option<String> {
    let (s, e) = rule_target_span(line)?;
    Some(line[s..e].to_string())
}

/// Замена недопустимых целей правил (баги 12, 39, 51). В блоке БС — на 🛡️ Whitelist (не допускаем
/// третий канал), в блоке гейминга — на 🎮 Gaming, иначе — на основную прокси-группу.
pub fn sanitize_rule_targets(yaml: &str) -> (String, Vec<String>) {
    let groups = parse_existing_group_names(yaml);
    let statics = parse_static_proxy_names(yaml);
    let builtin = ["DIRECT", "REJECT", "REJECT-DROP", "PASS", "COMPATIBLE", "GLOBAL"];
    let is_valid = |t: &str| {
        let tq = t.trim_matches('\'').trim_matches('"');
        builtin.contains(&tq) || groups.iter().any(|g| g == tq) || statics.iter().any(|g| g == tq)
    };
    let main_fallback = find_proxy_target_group(yaml);
    let has_group = |g: &str| groups.iter().any(|x| x == g);
    let mut replaced = Vec::new();
    let mut out = Vec::new();
    let mut in_rules = false;
    let mut block: Option<&str> = None;
    let mut in_auto = false;
    for line in yaml.lines() {
        if !line.starts_with(' ') && !line.trim().is_empty() && !line.trim_start().starts_with('#') {
            in_rules = line.trim_end() == "rules:";
        }
        let t = line.trim();
        if t.starts_with("# --- AUTO-") && t.ends_with("-BEGIN ---") {
            in_auto = true;
        } else if t.starts_with("# --- AUTO-") && t.ends_with("-END ---") {
            in_auto = false;
        }
        if t == WHITELIST_BEGIN {
            block = Some("wl");
        } else if t == GAMING_BEGIN {
            block = Some("gaming");
        } else if t == WHITELIST_END || t.starts_with("# --- AUTO-GAMING-RULES-END") {
            block = None;
        }
        // Правила пользователя вне AUTO-блоков не трогаем (например DOMAIN-REGEX с запятыми в шаблоне)
        if in_rules && in_auto {
            if let Some((t_start, t_end)) = rule_target_span(line) {
                let target = line[t_start..t_end].to_string();
                if !is_valid(&target) {
                    let fallback = match block {
                        Some("wl") if has_group(WHITELIST_GROUP_NAME) => WHITELIST_GROUP_NAME.to_string(),
                        Some("gaming") if has_group(GAMING_GROUP_NAME) => GAMING_GROUP_NAME.to_string(),
                        _ => main_fallback.clone(),
                    };
                    if is_valid(&fallback) {
                        let new_line = format!("{}{}{}", &line[..t_start], fallback, &line[t_end..]);
                        replaced.push(target);
                        out.push(new_line);
                        continue;
                    }
                }
            }
        }
        out.push(line.to_string());
    }
    let mut joined = out.join("\n");
    if yaml.ends_with('\n') {
        joined.push('\n');
    }
    (joined, replaced)
}

pub fn apply_routing(yaml: &str, cfg: &crate::config::AppConfig) -> Result<(String, usize), String> {
    let mut filters = cfg.provider_filters.clone();
    apply_routing_with_filters(yaml, cfg, &mut filters)
}

fn is_global_whitelist_active(cfg: &crate::config::AppConfig) -> bool {
    cfg.whitelist.enabled && cfg.whitelist.enabled_by != crate::config::WhitelistEnabledBy::Devices
}

fn rules_section_bounds(lines: &[&str]) -> Option<(usize, usize)> {
    let rules_pos = lines.iter().position(|l| l.trim_end() == "rules:" && !l.starts_with(' '))?;
    let mut rules_end = lines.len();
    for (idx, line) in lines.iter().enumerate().skip(rules_pos + 1) {
        let t = line.trim();
        if !line.starts_with(' ') && !t.is_empty() && !t.starts_with('#') {
            rules_end = idx;
            break;
        }
    }
    Some((rules_pos, rules_end))
}

#[derive(Debug, Default)]
struct BareRulesInspection {
    has_rules_section: bool,
    has_other_user_rules: bool,
    has_private_geoip: bool,
    has_category_ru: bool,
    has_geoip_ru: bool,
    match_direct_idx: Option<usize>,
    last_match_idx: Option<usize>,
    last_match_is_direct: bool,
    rules_end: usize,
}

fn inspect_user_rules_in_section(yaml: &str) -> BareRulesInspection {
    let lines: Vec<&str> = yaml.lines().collect();
    let Some((rules_pos, rules_end)) = rules_section_bounds(&lines) else {
        return BareRulesInspection::default();
    };

    let mut info = BareRulesInspection {
        has_rules_section: true,
        rules_end,
        ..Default::default()
    };

    let mut in_auto = false;
    let mut in_wl_backup = false;

    for (idx, line) in lines.iter().enumerate().take(rules_end).skip(rules_pos + 1) {
        let t = line.trim();
        if t == WL_BASE_RULES_BEGIN.trim() {
            in_wl_backup = true;
            continue;
        }
        if t == WL_BASE_RULES_END.trim() {
            in_wl_backup = false;
            continue;
        }
        if t.starts_with("# --- AUTO-") && t.ends_with("-BEGIN ---") {
            in_auto = true;
            continue;
        }
        if t.starts_with("# --- AUTO-") && t.ends_with("-END ---") {
            in_auto = false;
            continue;
        }
        if in_auto || in_wl_backup || t.is_empty() || t.starts_with('#') {
            continue;
        }
        if !t.starts_with("- ") {
            continue;
        }

        let rule_body = t.strip_prefix("- ").unwrap_or("").trim();
        let upper = rule_body.to_ascii_uppercase();

        if upper.starts_with("GEOIP,PRIVATE,") || upper.starts_with("GEOIP,LAN,") {
            info.has_private_geoip = true;
            continue;
        }
        if upper.contains("CATEGORY-RU") {
            info.has_category_ru = true;
        }
        if upper.starts_with("GEOIP,RU,") {
            info.has_geoip_ru = true;
        }
        if upper.starts_with("MATCH,") {
            info.last_match_idx = Some(idx);
            let target = rule_body[6..].split(',').next().unwrap_or("").trim();
            if target.eq_ignore_ascii_case("DIRECT") {
                info.last_match_is_direct = true;
                info.match_direct_idx = Some(idx);
            } else {
                info.last_match_is_direct = false;
                info.has_other_user_rules = true;
            }
            continue;
        }

        info.has_other_user_rules = true;
    }

    info
}

fn find_valid_proxy_target(yaml: &str) -> Option<String> {
    let target = find_proxy_target_group(yaml);
    let groups = parse_existing_group_names(yaml);
    if groups.iter().any(|g| g == &target) {
        Some(target)
    } else {
        None
    }
}

/// Проверяет, заканчивается ли секция `rules:` на `MATCH,DIRECT` при выключенных Zapret и общем БС
/// (в режиме `blocked_only` финал `MATCH,DIRECT` является штатным, если блок `AUTO-ROUTING-PRESETS` уже применён).
pub fn has_match_direct_catchall_without_zapret(yaml: &str, cfg: &crate::config::AppConfig) -> bool {
    if cfg.zapret.enabled || is_global_whitelist_active(cfg) {
        return false;
    }
    let mode = cfg.routing_presets.proxy_mode.trim();
    if (mode.is_empty() || mode.eq_ignore_ascii_case("blocked_only")) && yaml.contains(ROUTING_PRESETS_BEGIN) {
        return false;
    }
    let info = inspect_user_rules_in_section(yaml);
    info.has_rules_section && info.last_match_is_direct
}

/// Автоинициализация базовых правил маршрутизации без Zapret для чистого шаблона `config.yaml`
/// (когда в `rules:` вне AUTO-блоков нет пользовательских правил, кроме `MATCH,DIRECT` / `GEOIP,private`).
/// Пользовательские правила не перезатираются.
pub fn ensure_default_routing_rules(yaml: &str, cfg: &crate::config::AppConfig) -> String {
    if cfg.zapret.enabled || is_global_whitelist_active(cfg) {
        return yaml.to_string();
    }
    let Some(proxy_target) = find_valid_proxy_target(yaml) else {
        return yaml.to_string();
    };
    let info = inspect_user_rules_in_section(yaml);
    if !info.has_rules_section || info.has_other_user_rules {
        return yaml.to_string();
    }

    let is_crlf = yaml.contains("\r\n");
    let eol = if is_crlf { "\r\n" } else { "\n" };
    let lines: Vec<&str> = yaml.lines().collect();

    let mut replacement: Vec<String> = Vec::with_capacity(4);
    if !info.has_private_geoip {
        replacement.push("  - GEOIP,private,DIRECT,no-resolve".to_string());
    }
    replacement.push("  - GEOSITE,category-ru,DIRECT".to_string());
    replacement.push("  - GEOIP,RU,DIRECT".to_string());
    replacement.push(format!("  - MATCH,{proxy_target}"));

    let mut out: Vec<String> = Vec::with_capacity(lines.len() + replacement.len());
    if let Some(md_idx) = info.match_direct_idx {
        for (i, line) in lines.iter().enumerate() {
            if i == md_idx {
                out.extend(replacement.iter().cloned());
            } else {
                out.push((*line).to_string());
            }
        }
    } else {
        for (i, line) in lines.iter().enumerate() {
            if i == info.rules_end {
                out.extend(replacement.iter().cloned());
            }
            out.push((*line).to_string());
        }
        if info.rules_end >= lines.len() {
            out.extend(replacement);
        }
    }

    let mut joined = out.join(eol);
    if yaml.ends_with('\n') && !joined.ends_with('\n') && !joined.is_empty() {
        joined.push_str(eol);
    }
    joined
}

/// Явное переключение финального catch-all `MATCH,DIRECT` в базовый режим без Zapret
/// (добавляет недостающие правила `GEOIP,private`, `GEOSITE,category-ru`, `GEOIP,RU` перед `MATCH,<proxy_target>`),
/// сохраняя существующие пользовательские правила выше.
pub fn apply_default_routing_rules_force(yaml: &str) -> Result<String, String> {
    let info = inspect_user_rules_in_section(yaml);
    if !info.has_rules_section {
        return Err("В config.yaml отсутствует секция rules:".to_string());
    }
    let proxy_target = find_valid_proxy_target(yaml)
        .ok_or_else(|| "В config.yaml не найдена целевая прокси-группа (например PROXY)".to_string())?;

    let is_crlf = yaml.contains("\r\n");
    let eol = if is_crlf { "\r\n" } else { "\n" };
    let lines: Vec<&str> = yaml.lines().collect();

    let mut prefix: Vec<String> = Vec::new();
    if !info.has_private_geoip {
        prefix.push("  - GEOIP,private,DIRECT,no-resolve".to_string());
    }
    if !info.has_category_ru {
        prefix.push("  - GEOSITE,category-ru,DIRECT".to_string());
    }
    if !info.has_geoip_ru {
        prefix.push("  - GEOIP,RU,DIRECT".to_string());
    }

    let mut out: Vec<String> = Vec::with_capacity(lines.len() + prefix.len() + 1);
    if let Some(md_idx) = info.match_direct_idx {
        for (i, line) in lines.iter().enumerate() {
            if i == md_idx {
                out.extend(prefix.iter().cloned());
                out.push(format!("  - MATCH,{proxy_target}"));
            } else {
                out.push((*line).to_string());
            }
        }
    } else if let Some(m_idx) = info.last_match_idx {
        for (i, line) in lines.iter().enumerate() {
            if i == m_idx {
                out.extend(prefix.iter().cloned());
            }
            out.push((*line).to_string());
        }
    } else {
        for (i, line) in lines.iter().enumerate() {
            if i == info.rules_end {
                out.extend(prefix.iter().cloned());
                out.push(format!("  - MATCH,{proxy_target}"));
            }
            out.push((*line).to_string());
        }
        if info.rules_end >= lines.len() {
            out.extend(prefix);
            out.push(format!("  - MATCH,{proxy_target}"));
        }
    }

    let mut joined = out.join(eol);
    if yaml.ends_with('\n') && !joined.ends_with('\n') && !joined.is_empty() {
        joined.push_str(eol);
    }
    Ok(joined)
}

/// Блок 2: Строит команды iptables (таблица mangle, цепочка XKEEN_P2P_BYPASS)
/// для раннего обхода BitTorrent/DHT/uTP UDP трафика мимо TPROXY Mihomo.
/// Сохраняет работу DNS (53/5353/5354), QUIC (443), VK-TURN и устройств в Gaming Full-Tunnel.
#[cfg(any(target_os = "linux", test))]
pub fn build_tproxy_p2p_udp_bypass_commands(cfg: &crate::config::AppConfig) -> Vec<String> {
    let mut cmds = vec![
        "iptables -w -t mangle -N XKEEN_P2P_BYPASS 2>/dev/null || true".to_string(),
        "iptables -w -t mangle -F XKEEN_P2P_BYPASS 2>/dev/null || true".to_string(),
        "iptables -w -t mangle -C PREROUTING -j XKEEN_P2P_BYPASS 2>/dev/null || iptables -w -t mangle -I PREROUTING 1 -j XKEEN_P2P_BYPASS".to_string(),
    ];

    let global_wl = is_global_whitelist_active(cfg);
    let torrent_direct = !cfg.routing_presets.torrent_mode.trim().eq_ignore_ascii_case("proxy");
    if global_wl || !torrent_direct {
        return cmds;
    }

    // Устройства в активном Gaming режиме возвращаются в PREROUTING -> TPROXY без обхода
    if cfg.gaming.enabled {
        for dev in &cfg.gaming.devices {
            if dev.enabled && !dev.ip.trim().is_empty() && crate::config::is_valid_ip_or_cidr(dev.ip.trim()) {
                let ip = dev.ip.trim();
                let cidr = if ip.contains('/') { ip.to_string() } else { format!("{ip}/32") };
                cmds.push(format!("iptables -w -t mangle -A XKEEN_P2P_BYPASS -s {cidr} -j RETURN"));
            }
        }
    }

    // Стандартные DHT / BitTorrent / uTP порты (6881-6889) идут напрямую в обход TPROXY
    cmds.push("iptables -w -t mangle -A XKEEN_P2P_BYPASS -i br+ -p udp --dport 6881:6889 -j ACCEPT".to_string());
    cmds.push("iptables -w -t mangle -A XKEEN_P2P_BYPASS -i br+ -p udp --sport 6881:6889 -j ACCEPT".to_string());

    // Пользовательские порты торрент-клиентов (например 1569 для qBittorrent),
    // с защитой системных портов DNS (53, 5353, 5354) и QUIC (443)
    let mut seen = std::collections::BTreeSet::new();
    for &p in &cfg.routing_presets.torrent_client_ports {
        if p > 0 && !matches!(p, 53 | 443 | 5353 | 5354) && seen.insert(p) {
            cmds.push(format!("iptables -w -t mangle -A XKEEN_P2P_BYPASS -i br+ -p udp --sport {p} -j ACCEPT"));
            cmds.push(format!("iptables -w -t mangle -A XKEEN_P2P_BYPASS -i br+ -p udp --dport {p} -j ACCEPT"));
        }
    }

    cmds
}

/// Применяет правила XKEEN_P2P_BYPASS в таблице mangle на Linux-роутере.
/// BUG-080: сериализуется через `acquire_netfilter_lock()` с `tokio::time::timeout` и `kill_on_drop(true)`.
pub async fn sync_tproxy_p2p_udp_bypass(cfg: &crate::config::AppConfig) -> Result<(), String> {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        const IPTABLES_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
        let _nf_guard = crate::system::acquire_netfilter_lock().await;
        let cmds = build_tproxy_p2p_udp_bypass_commands(cfg);
        let script = cmds.join(" && ");
        let mut cmd = tokio::process::Command::new("sh");
        cmd.arg("-c").arg(&script).kill_on_drop(true);
        let out = tokio::time::timeout(IPTABLES_TIMEOUT, cmd.output())
            .await
            .map_err(|_| format!("Таймаут ({:?}) выполнения iptables для XKEEN_P2P_BYPASS", IPTABLES_TIMEOUT))?
            .map_err(|e| format!("Ошибка запуска iptables для XKEEN_P2P_BYPASS: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("iptables XKEEN_P2P_BYPASS завершился с ошибкой: {}", err.trim()));
        }
    }
    #[cfg(any(not(target_os = "linux"), test))]
    {
        let _ = cfg;
    }
    Ok(())
}

/// Очистка устаревших ipset списков при смене режимов маршрутизации (BUG-19).
#[cfg(test)]
pub async fn cleanup_stale_mode_ipsets() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        for set in &["xkeen_stale_temp", "xkeen_gaming_stale"] {
            let _ = tokio::process::Command::new("ipset")
                .args(["flush", set])
                .output()
                .await;
            let _ = tokio::process::Command::new("ipset")
                .args(["destroy", set])
                .output()
                .await;
        }
    }
    Ok(())
}

#[cfg(test)]
mod wave1_iptables_tests {
    use super::*;

    #[test]
    fn regression_bug_043_bs_pin_included_in_devices_whitelist_mode() {
        let base_yaml = concat!(
            "mode: rule\n",
            "proxies:\n",
            "  - name: NodeA\n",
            "    type: vless\n",
            "    server: 1.2.3.4\n",
            "proxy-groups:\n",
            "  - name: PROXY\n",
            "    type: select\n",
            "    proxies:\n",
            "      - NodeA\n",
            "rules:\n",
            "  - MATCH,PROXY\n",
        );
        let mut cfg = crate::config::AppConfig::default();
        cfg.whitelist.enabled = true;
        cfg.whitelist.enabled_by = crate::config::WhitelistEnabledBy::Devices;
        cfg.whitelist.strategy = crate::config::WhitelistStrategy::StrictXKeen;
        cfg.whitelist.devices = vec![crate::config::WhitelistDevice {
            mac: "aa:bb:cc:dd:ee:11".into(),
            ip: "192.168.1.42".into(),
            name: Some("PinnedPhone".into()),
            enabled: true,
            server: Some("NodeA".into()),
        }];

        let (out, count) = apply_routing(base_yaml, &cfg).expect("apply_routing ok");
        assert!(count >= 1, "pinned whitelist device must be counted in assignments");
        let expected_group = group_name_for("192.168.1.42", "PinnedPhone");
        assert!(
            out.contains(&expected_group),
            "device group '{expected_group}' must be created for BS-PIN in Devices mode:\n{out}"
        );
    }

    #[test]
    fn regression_bug_044_sanitize_rule_targets_preserves_no_resolve_suffix() {
        let yaml = concat!(
            "proxy-groups:\n",
            "  - name: PROXY\n",
            "    type: select\n",
            "    proxies:\n",
            "      - DIRECT\n",
            "rules:\n",
            "  # --- AUTO-TEST-BEGIN ---\n",
            "  - AND,((SRC-IP-CIDR,192.168.1.10/32),(DOMAIN-SUFFIX,a.com)),no,no-resolve\n",
            "  - IP-CIDR,1.2.3.0/24,re,no-resolve\n",
            "  - IP-CIDR,5.6.7.0/24,,no-resolve\n",
            "  # --- AUTO-TEST-END ---\n",
            "  - MATCH,PROXY\n",
        );
        let (out, replaced) = sanitize_rule_targets(yaml);
        assert_eq!(replaced.len(), 3);
        assert!(
            out.contains("  - AND,((SRC-IP-CIDR,192.168.1.10/32),(DOMAIN-SUFFIX,a.com)),PROXY,no-resolve"),
            "AND rule with target 'no' must keep ,no-resolve intact:\n{out}"
        );
        assert!(
            out.contains("  - IP-CIDR,1.2.3.0/24,PROXY,no-resolve"),
            "IP-CIDR rule with target 're' must keep ,no-resolve intact:\n{out}"
        );
        assert!(
            out.contains("  - IP-CIDR,5.6.7.0/24,PROXY,no-resolve"),
            "IP-CIDR rule with empty target must keep ,no-resolve intact:\n{out}"
        );
    }
}
