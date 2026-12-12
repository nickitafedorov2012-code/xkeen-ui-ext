use std::sync::atomic::{AtomicBool, Ordering};

pub const DIRECT_CHAIN: &str = "XKEEN_DIRECT";
pub static DIRECT_IPTABLES_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Инициализация цепочки прямого трафика в iptables (таблица filter, цепочка FORWARD).
/// Создает выделенную цепочку XKEEN_DIRECT с двумя неблокирующими правилами-счётчиками:
/// 1. ! -i br+ -o br+ -j RETURN (Входящий прямой трафик WAN -> LAN: Direct Down)
/// 2. -i br+ ! -o br+ -j RETURN (Исходящий прямой трафик LAN -> WAN: Direct Up)
pub fn init_direct_iptables() -> bool {
    #[cfg(target_os = "linux")]
    {
        // 1. Создаем цепочку XKEEN_DIRECT в таблице filter, если её ещё нет
        let _ = crate::system::run_iptables_ok(&["-t", "filter", "-N", DIRECT_CHAIN]);

        // 2. Очищаем цепочку перед заполнением
        let _ = crate::system::run_iptables_ok(&["-t", "filter", "-F", DIRECT_CHAIN]);

        // 3. Правило 1: Входящий прямой трафик (! -i br+ -o br+)
        let r1 = crate::system::run_iptables_ok(&[
            "-t", "filter", "-A", DIRECT_CHAIN, "!", "-i", "br+", "-o", "br+", "-m", "comment", "--comment", "xkeen_direct_in", "-j", "RETURN",
        ]);

        // 4. Правило 2: Исходящий прямой трафик (-i br+ ! -o br+)
        let r2 = crate::system::run_iptables_ok(&[
            "-t", "filter", "-A", DIRECT_CHAIN, "-i", "br+", "!", "-o", "br+", "-m", "comment", "--comment", "xkeen_direct_out", "-j", "RETURN",
        ]);

        if r1 && r2 {
            // 5. Проверяем наличие перехода из FORWARD
            if !crate::system::run_iptables_ok(&["-t", "filter", "-C", "FORWARD", "-j", DIRECT_CHAIN]) {
                // Вставляем на первое место в FORWARD
                let _ = crate::system::run_iptables_ok(&["-t", "filter", "-I", "FORWARD", "1", "-j", DIRECT_CHAIN]);
            }

            DIRECT_IPTABLES_ACTIVE.store(true, Ordering::Release);
            crate::log_i!("[TRAFFIC] ✓ Аппаратный учёт прямого трафика Netfilter/iptables активирован (цепочка XKEEN_DIRECT)");
            return true;
        }

        DIRECT_IPTABLES_ACTIVE.store(false, Ordering::Release);
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        DIRECT_IPTABLES_ACTIVE.store(false, Ordering::Release);
        false
    }
}

/// Безопасное снятие цепочки XKEEN_DIRECT из iptables
pub fn cleanup_direct_iptables() {
    #[cfg(target_os = "linux")]
    {
        let _ = crate::system::run_iptables_ok(&["-t", "filter", "-D", "FORWARD", "-j", DIRECT_CHAIN]);
        let _ = crate::system::run_iptables_ok(&["-t", "filter", "-F", DIRECT_CHAIN]);
        let _ = crate::system::run_iptables_ok(&["-t", "filter", "-X", DIRECT_CHAIN]);
        DIRECT_IPTABLES_ACTIVE.store(false, Ordering::Release);
        crate::log_i!("[TRAFFIC] Цепочка XKEEN_DIRECT в iptables снята");
    }
}

/// Парсинг точных байт из вывода `iptables -t filter -L XKEEN_DIRECT -v -n -x`
pub fn parse_iptables_direct_bytes(output: &str) -> Option<(u64, u64)> {
    let mut direct_down = None;
    let mut direct_up = None;

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Chain") || trimmed.starts_with("pkts") || trimmed.is_empty() {
            continue;
        }

        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 7 {
            continue;
        }

        let Ok(bytes) = parts[1].parse::<u64>() else {
            continue;
        };

        let in_iface = parts[5];
        let out_iface = parts[6];

        if line.contains("xkeen_direct_in") || (in_iface.starts_with('!') && !out_iface.starts_with('!')) {
            direct_down = Some(bytes);
        } else if line.contains("xkeen_direct_out") || (!in_iface.starts_with('!') && out_iface.starts_with('!')) {
            direct_up = Some(bytes);
        }
    }

    match (direct_down, direct_up) {
        (Some(d), Some(u)) => Some((d, u)),
        _ => None,
    }
}

/// Чтение актуальных счетчиков байт прямого трафика из ядра Linux
pub fn read_direct_bytes() -> Option<(u64, u64)> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = crate::system::run_iptables(&["-t", "filter", "-L", DIRECT_CHAIN, "-v", "-n", "-x"]) {
            // Детект потери перехода из FORWARD и автовосстановление на лету (баг 71)
            let _ = ensure_forward_jump_active();
            let s = String::from_utf8_lossy(&out.stdout);
            if let Some(parsed) = parse_iptables_direct_bytes(&s) {
                return Some(parsed);
            }
            // M-13: цепочка существует, но пуста (например, после внешнего iptables -F XKEEN_DIRECT) -> восстанавливаем
            if init_direct_iptables() {
                if let Ok(re_out) = crate::system::run_iptables(&["-t", "filter", "-L", DIRECT_CHAIN, "-v", "-n", "-x"]) {
                    let s2 = String::from_utf8_lossy(&re_out.stdout);
                    return parse_iptables_direct_bytes(&s2);
                }
            }
            return None;
        }

        // Если цепочка слетела (например, полный сброс правил Netfilter в KeeneticOS ndm),
        // восстанавливаем правила ТОЛЬКО если цепочки действительно нет в ядре (баг 70).
        // Если цепочка на месте, не делаем -F, чтобы не сбрасывать накопленные счётчики!
        if !is_direct_iptables_active() && init_direct_iptables() {
            if let Ok(retry_out) = crate::system::run_iptables(&["-t", "filter", "-L", DIRECT_CHAIN, "-v", "-n", "-x"]) {
                let s = String::from_utf8_lossy(&retry_out.stdout);
                return parse_iptables_direct_bytes(&s);
            }
        }

        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Проверка фактического присутствия перехода в цепочку XKEEN_DIRECT из FORWARD
pub fn is_direct_iptables_active() -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::system::run_iptables_ok(&["-t", "filter", "-C", "FORWARD", "-j", DIRECT_CHAIN])
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Проверка наличия перехода в XKEEN_DIRECT по текстовому выводу правил FORWARD (баг 71)
pub fn is_forward_jump_present(forward_output: &str) -> bool {
    for line in forward_output.lines() {
        let t = line.trim();
        if t.contains(&format!("-j {DIRECT_CHAIN}"))
            || t.contains(&format!("-g {DIRECT_CHAIN}"))
            || t.starts_with(DIRECT_CHAIN)
            || t.split_whitespace().any(|word| word == DIRECT_CHAIN)
        {
            return true;
        }
    }
    false
}

/// Восстановление перехода из FORWARD в XKEEN_DIRECT БЕЗ сброса счетчиков цепочки (-F)
pub fn ensure_forward_jump_active() -> bool {
    #[cfg(target_os = "linux")]
    {
        if is_direct_iptables_active() {
            DIRECT_IPTABLES_ACTIVE.store(true, Ordering::Release);
            return true;
        }

        // Переход из FORWARD утерян (например, после перезапуска ndm netfilter).
        // Восстанавливаем переход БЕЗ вызова init_direct_iptables() с -F
        let ok = crate::system::run_iptables_ok(&["-t", "filter", "-I", "FORWARD", "1", "-j", DIRECT_CHAIN]);
        DIRECT_IPTABLES_ACTIVE.store(ok, Ordering::Release);
        if ok {
            crate::log_i!("[TRAFFIC] ✓ Переход FORWARD -> XKEEN_DIRECT успешно восстановлен на лету");
        } else {
            crate::log_w!("[TRAFFIC] ⚠ Не удалось восстановить переход FORWARD -> XKEEN_DIRECT");
        }
        ok
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regression_bug_71_detect_missing_forward_jump() {
        let forward_rules_with_jump = "\
-P FORWARD ACCEPT
-A FORWARD -j XKEEN_DIRECT
-A FORWARD -i br0 -o eth0 -j ACCEPT
";
        assert!(
            is_forward_jump_present(forward_rules_with_jump),
            "Детектор должен находить переход в XKEEN_DIRECT в правилах FORWARD"
        );

        let forward_rules_without_jump = "\
-P FORWARD ACCEPT
-A FORWARD -i br0 -o eth0 -j ACCEPT
-A FORWARD -m state --state RELATED,ESTABLISHED -j ACCEPT
";
        assert!(
            !is_forward_jump_present(forward_rules_without_jump),
            "Детектор должен фиксировать потерю перехода в FORWARD"
        );
    }

    #[test]
    fn test_parse_iptables_direct_bytes_success() {
        let sample = "\
Chain XKEEN_DIRECT (1 references)
    pkts      bytes target     prot opt in     out     source               destination         
    1240    1485900 RETURN     all  --  !br+   br+     0.0.0.0/0            0.0.0.0/0            /* xkeen_direct_in */
     850     320450 RETURN     all  --  br+    !br+    0.0.0.0/0            0.0.0.0/0            /* xkeen_direct_out */
";
        let res = parse_iptables_direct_bytes(sample);
        assert_eq!(res, Some((1485900, 320450)));
    }

    #[test]
    fn test_parse_iptables_direct_bytes_empty_chain() {
        let sample = "\
Chain XKEEN_DIRECT (1 references)
    pkts      bytes target     prot opt in     out     source               destination         
";
        let res = parse_iptables_direct_bytes(sample);
        assert_eq!(res, None);
    }

    #[test]
    fn test_parse_iptables_direct_bytes_without_comments() {
        let sample = "\
Chain XKEEN_DIRECT (1 references)
    pkts      bytes target     prot opt in     out     source               destination         
       3      12000 RETURN     all  --  !br+   br+     0.0.0.0/0            0.0.0.0/0           
       5      24000 RETURN     all  --  br+    !br+    0.0.0.0/0            0.0.0.0/0           
";
        let res = parse_iptables_direct_bytes(sample);
        assert_eq!(res, Some((12000, 24000)));
    }

    #[test]
    fn test_aud14_zero_hardcoded_w_2_iptables_in_backend() {
        fn scan(dir: &std::path::Path, needle: &str, hits: &mut Vec<String>) {
            let Ok(entries) = std::fs::read_dir(dir) else { return };
            for ent in entries.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    scan(&p, needle, hits);
                } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                    if let Ok(text) = std::fs::read_to_string(&p) {
                        for (idx, line) in text.lines().enumerate() {
                            if line.contains(needle) && !line.contains("test_aud14_") {
                                hits.push(format!("{}:{}: {}", p.display(), idx + 1, line.trim()));
                            }
                        }
                    }
                }
            }
        }
        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let needle = concat!("\"-w\", ", "\"2\"");
        let mut hits = Vec::new();
        scan(&src_dir, needle, &mut hits);
        assert!(hits.is_empty(), "Found hardcoded iptables -w 2 calls:\n{}", hits.join("\n"));
    }
}
