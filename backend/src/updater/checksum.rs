use super::MihomoReleaseAsset;

/// Вычисляет SHA-256 хеш байтового массива в шестнадцатеричном формате (hex)
pub fn compute_sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Проверяет совпадение вычисленного SHA-256 хеша с ожидаемым (case-insensitive)
pub fn verify_sha256(actual_hex: &str, expected_hex: &str) -> bool {
    let actual = actual_hex.trim().to_lowercase();
    let expected = expected_hex.trim().to_lowercase();
    !actual.is_empty() && actual == expected
}

/// Строгая верификация контрольной суммы релиза (баг 68)
pub fn verify_release_checksum(
    calculated_sha256: &str,
    expected_sha256: Option<&str>,
) -> Result<(), String> {
    let Some(exp) = expected_sha256.filter(|s| !s.trim().is_empty()) else {
        return Err("Контрольная сумма SHA-256 не опубликована в релизе — установка отменена в целях безопасности".to_string());
    };
    if !verify_sha256(calculated_sha256, exp) {
        return Err(format!("Ошибка верификации SHA-256: ожидалось {exp}, получено {calculated_sha256}"));
    }
    Ok(())
}

/// Строгая верификация SHA-256 архива ядра Mihomo (баг 68): при отсутствии хеша установка отменяется.
pub fn verify_core_checksum(expected: Option<&str>, actual: &str) -> Result<(), String> {
    verify_release_checksum(actual, expected)
}

/// Проверяет, что строка является валидным 64-символьным SHA-256 hex.
fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Извлекает SHA-256 из поля `asset.digest` GitHub Releases API (формат `sha256:<64hex>`, регистронезависимо).
pub fn extract_sha256_from_digest(digest: Option<&str>) -> Option<String> {
    let raw = digest?.trim();
    if raw.len() < 7 {
        return None;
    }
    let (prefix, rest) = raw.split_at(7);
    if !prefix.eq_ignore_ascii_case("sha256:") {
        return None;
    }
    let hex_part = rest.trim();
    if is_valid_sha256_hex(hex_part) {
        Some(hex_part.to_ascii_lowercase())
    } else {
        None
    }
}

/// Определяет, является ли ассет GitHub Release файлом контрольных сумм SHA-256.
pub fn is_checksum_asset_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    for bad_ext in [".gz", ".tgz", ".zip", ".xz", ".bz2", ".sig", ".asc", ".deb", ".rpm", ".ipk"] {
        if lower.ends_with(bad_ext) {
            return false;
        }
    }
    lower.ends_with(".sha256")
        || lower.ends_with(".sha256sum")
        || lower.ends_with(".sha256sums")
        || lower.contains("sha256sum")
        || lower.contains("sha256sums")
        || lower.contains("checksums")
        || lower.contains("checksum")
}

/// Выбирает до 4 checksum-ассетов из релиза, приоритизируя точный `<target_filename>.sha256*`.
pub fn select_checksum_assets<'a>(
    assets: &'a [MihomoReleaseAsset],
    target_filename: &str,
) -> Vec<&'a MihomoReleaseAsset> {
    const MAX_CHECKSUM_ASSETS: usize = 4;
    let target_lower = target_filename.trim().to_ascii_lowercase();
    let mut exact: Vec<&MihomoReleaseAsset> = Vec::new();
    let mut generic: Vec<&MihomoReleaseAsset> = Vec::new();

    for asset in assets {
        if !is_checksum_asset_name(&asset.name) {
            continue;
        }
        let name_lower = asset.name.trim().to_ascii_lowercase();
        if !target_lower.is_empty() && name_lower.starts_with(&target_lower) {
            exact.push(asset);
        } else {
            generic.push(asset);
        }
    }

    exact.into_iter().chain(generic).take(MAX_CHECKSUM_ASSETS).collect()
}

fn strip_checksum_token_wrappers(token: &str) -> &str {
    token.trim_matches(|c: char| {
        matches!(
            c,
            '`' | '*' | '"' | '\'' | '(' | ')' | '[' | ']' | '|' | ',' | ';' | ':' | '<' | '>'
        )
    })
}

fn token_as_sha256_hex(token: &str) -> Option<String> {
    let cleaned = strip_checksum_token_wrappers(token);
    if is_valid_sha256_hex(cleaned) {
        return Some(cleaned.to_ascii_lowercase());
    }
    extract_sha256_from_digest(Some(cleaned))
}

fn token_matches_target_filename(token: &str, target_base: &str) -> bool {
    let cleaned = strip_checksum_token_wrappers(token)
        .trim_start_matches('*')
        .trim_start_matches("./");
    if cleaned.is_empty() {
        return false;
    }
    let base = cleaned.rsplit('/').next().unwrap_or(cleaned);
    base == target_base || base.eq_ignore_ascii_case(target_base)
}

/// Извлекает ожидаемый SHA-256 хеш из текста чексуммы:
/// GNU (`<hex>  file`, `<hex> *file`), BSD (`SHA256 (file) = <hex>`), `file: <hex>`,
/// markdown-таблиц (`| file | `<hex>` |`), списков с бэктиками и plain single-hash файлов.
pub fn extract_hash_from_checksum_text(text: &str, target_filename: &str) -> Option<String> {
    extract_hash_from_checksum_text_inner(text, target_filename, true)
}

/// Извлекает SHA-256 хеш из описания релиза (`rel.body`), требуя явного совпадения имени файла
/// (игнорирует одиночные строки с хешем без имени файла, чтобы не подхватить хеш чужого ассета).
pub fn extract_hash_from_release_body(text: &str, target_filename: &str) -> Option<String> {
    extract_hash_from_checksum_text_inner(text, target_filename, false)
}

fn extract_hash_from_checksum_text_inner(
    text: &str,
    target_filename: &str,
    allow_single_hash: bool,
) -> Option<String> {
    let clean_target = target_filename.trim();
    let target_base = clean_target.rsplit('/').next().unwrap_or(clean_target);

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        // Plain single-hash файл (например, `foo.tar.gz.sha256` содержит только 64 hex)
        if allow_single_hash {
            let ws_parts: Vec<&str> = trimmed.split_whitespace().collect();
            if ws_parts.len() == 1 {
                if let Some(hex) = token_as_sha256_hex(ws_parts[0]) {
                    return Some(hex);
                }
            }
        }

        // Разбиваем строку по пробелам и разделителям markdown-таблицы `|`
        let mut tokens: Vec<&str> = Vec::new();
        for seg in trimmed.split(|c: char| c.is_whitespace() || c == '|') {
            let s = seg.trim();
            if s.is_empty() {
                continue;
            }
            tokens.push(s);
            // Поддержка склеенных пар `file:hex` и `file=hex` (но не `sha256:hex`, его разберёт token_as_sha256_hex)
            if let Some((lhs, rhs)) = s.split_once('=') {
                if !lhs.is_empty() && !rhs.is_empty() {
                    tokens.push(lhs);
                    tokens.push(rhs);
                }
            }
            if let Some((lhs, rhs)) = s.split_once(':') {
                if !lhs.eq_ignore_ascii_case("sha256") && !lhs.is_empty() && !rhs.is_empty() {
                    tokens.push(lhs);
                    tokens.push(rhs);
                }
            }
        }

        let found_hash = tokens.iter().find_map(|t| token_as_sha256_hex(t));
        let Some(hash) = found_hash else {
            continue;
        };

        if target_base.is_empty() {
            return Some(hash);
        }

        let file_matched = tokens
            .iter()
            .any(|t| token_matches_target_filename(t, target_base));
        if file_matched {
            return Some(hash);
        }
    }
    None
}

pub fn validate_elf_header(header: &[u8], target_arch: &str) -> Result<(), String> {
    if header.len() < 20 || header[0..4] != [0x7F, b'E', b'L', b'F'] {
        let prefix = String::from_utf8_lossy(&header[..header.len().min(16)]).to_lowercase();
        if prefix.contains("<!doc") || prefix.contains("<html") || prefix.contains("{\"") || prefix.contains("error") {
            return Err("Скачанный артефакт является HTML-страницей или текстом ошибки вместо исполняемого ELF-бинарника".to_string());
        }
        return Err("Файл не является ELF-бинарём".to_string());
    }

    let ei_class = header[4]; // 1 = 32-bit, 2 = 64-bit
    let ei_data = header[5];  // 1 = LSB, 2 = MSB
    let e_machine = if ei_data == 2 {
        u16::from_be_bytes([header[18], header[19]])
    } else {
        u16::from_le_bytes([header[18], header[19]])
    };

    let valid_arch = match target_arch {
        "aarch64" => ei_class == 2 && e_machine == 183,
        "arm" | "armv7" | "armv7-v7a" => ei_class == 1 && e_machine == 40,
        "mipsel" | "mips32le" => ei_class == 1 && ei_data == 1 && e_machine == 8,
        "mips" | "mips32" => ei_class == 1 && ei_data == 2 && e_machine == 8,
        "x86_64" => ei_class == 2 && e_machine == 62,
        "x86" => ei_class == 1 && e_machine == 3,
        _ => true,
    };

    if !valid_arch {
        return Err(format!(
            "Архитектура скачанного ELF-файла (class={ei_class}, data={ei_data}, machine={e_machine:#x}) не соответствует целевой системе ({target_arch})"
        ));
    }
    Ok(())
}
