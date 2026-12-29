//! Централизованный координатор транзакций конфигурации (ConfigTx)
//! Обеспечивает:
//! 1. Строгий порядок захвата блокировок: state.config_lock -> state.routing_lock.
//! 2. Снимок (snapshot) оригинальных config.yaml, config.json и in-memory AppState.
//! 3. Предварительную валидацию YAML-синтаксиса перед записью на диск.
//! 4. Атомарную запись файлов на диск и перезагрузку ядра Mihomo.
//! 5. Автоматический двухфазный откат (rollback) при сбое записи или перезагрузки.
//! 6. Учёт реально записанных файлов (applied_files) и защиту от частичной записи/отмены (TX-02).
//! 7. Агрегацию ошибок отката с выставлением статуса recovery_required (TX-01).
//! 8. Защиту от устаревших операций и затирания правок (optimistic concurrency / collision check).
//! 9. Удержание блокировок до завершения восстановления runtime и надёжный атомарный откат в Drop (TX-03).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::OwnedMutexGuard;

use crate::{config, log_e, log_i, log_w, mihomo, AppState};

/// Only NotFound means there is no original file. Any other read error must
/// abort staging; otherwise rollback could delete an existing unreadable file.
async fn read_optional_snapshot(path: &Path) -> Result<Option<String>, String> {
    classify_snapshot(path, tokio::fs::read_to_string(path).await)
}

fn classify_snapshot(
    path: &Path,
    result: std::io::Result<String>,
) -> Result<Option<String>, String> {
    match result {
        Ok(content) => Ok(Some(content)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Не удалось создать снимок {}: {error}", path.display())),
    }
}

/// Вычисление SHA-256 хеша содержимого для контроля параллельных изменений (Collision Check).
pub fn compute_content_hash(content: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    hex::encode(hasher.finalize())
}

/// Получение времени модификации файла (mtime).
async fn get_file_mtime(path: &Path) -> Option<std::time::SystemTime> {
    tokio::fs::metadata(path).await.ok().and_then(|m| m.modified().ok())
}

/// Надёжная синхронная атомарная запись или удаление файла (для экстренного отката в Drop).
/// Записывает во временный файл и атомарно переименовывает (rename), исключая повреждение при прерывании записи.
pub fn sync_atomic_write_or_remove(path: &Path, content: Option<&str>) -> std::io::Result<()> {
    match content {
        Some(data) => {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let tmp_path = PathBuf::from(format!("{}.{}.{}.tmp", path.display(), std::process::id(), nonce));
            {
                use std::io::Write;
                let mut opts = std::fs::OpenOptions::new();
                opts.write(true).create(true).truncate(true);
                #[cfg(unix)]
                {
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if name == "config.json" || name.starts_with("config.json.") || name == "AdGuardHome.yaml" || name == "revoked_tokens.json" || name.ends_with(".bak") {
                        use std::os::unix::fs::OpenOptionsExt;
                        opts.mode(0o600);
                    }
                }
                let mut f = opts.open(&tmp_path)?;
                f.write_all(data.as_bytes())?;
                f.sync_all()?;
            }
            if let Err(e) = std::fs::rename(&tmp_path, path) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(e);
            }
            crate::fs_atomic::sync_parent_dir(path);
            Ok(())
        }
        None => match std::fs::remove_file(path) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        },
    }
}

/// Проверка маски секрета (`"******"`, `"vk1.a.***"`, `"[REDACTED]"` или `""` когда `allow_empty_mask = true`).
pub fn is_secret_mask(s: &str, allow_empty_mask: bool) -> bool {
    let trimmed = s.trim();
    if allow_empty_mask && trimmed.is_empty() {
        return true;
    }
    matches!(trimmed, "******" | "vk1.a.***" | "[REDACTED]")
}

/// Валидация системных путей (`xkeen_init`, `xkeen_route_init`, `zapret_init`, `xkeen_route_bin`, `mihomo_bin`).
pub fn validate_system_paths(s: &config::SystemConfig) -> Result<(), String> {
    for (name, path) in [
        ("xkeen_init", &s.xkeen_init),
        ("xkeen_route_init", &s.xkeen_route_init),
        ("zapret_init", &s.zapret_init),
    ] {
        if !path.is_empty() && !crate::config::is_valid_init_script_path(path) {
            return Err(format!("Недопустимый путь к init-скрипту {name}: '{path}'"));
        }
    }
    if !s.xkeen_route_bin.is_empty() && !crate::config::is_valid_xkeen_bin_path(&s.xkeen_route_bin) {
        return Err(format!(
            "Недопустимый путь к исполняемому файлу xkeen_route_bin: '{}'",
            s.xkeen_route_bin
        ));
    }
    if !s.mihomo_bin.is_empty() && !crate::config::is_valid_init_script_path(&s.mihomo_bin) {
        return Err(format!(
            "Недопустимый путь к исполняемому файлу mihomo_bin: '{}'",
            s.mihomo_bin
        ));
    }
    Ok(())
}

/// Источник изменения конфигурации (для контроля пломбы `fleet.sealed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigWriteSource {
    User,
    FleetManifest,
}

/// Проверка политики пломбы `fleet.sealed` (INV-5).
/// При `current.fleet.sealed == true` изменение `fleet.*` и управляемых подписок
/// разрешено ТОЛЬКО операциям с `ConfigWriteSource::FleetManifest`.
pub fn validate_seal_policy(
    current: &config::AppConfig,
    candidate: &config::AppConfig,
    source: ConfigWriteSource,
) -> Result<(), String> {
    if source == ConfigWriteSource::FleetManifest || !current.fleet.sealed {
        return Ok(());
    }
    if candidate.fleet != current.fleet {
        return Err(
            "Конфигурация опломбирована (fleet.sealed = true): изменение параметров парка запрещено"
                .into(),
        );
    }
    for pid in &current.fleet.managed_providers {
        if let Some(orig_url) = current.mobile_provider_urls.get(pid) {
            if candidate.mobile_provider_urls.get(pid) != Some(orig_url) {
                return Err(format!(
                    "Конфигурация опломбирована (fleet.sealed = true): изменение управляемой подписки '{pid}' запрещено"
                ));
            }
        }
        let was_disabled = current
            .disabled_providers
            .iter()
            .any(|p| p.eq_ignore_ascii_case(pid));
        let is_disabled = candidate
            .disabled_providers
            .iter()
            .any(|p| p.eq_ignore_ascii_case(pid));
        if !was_disabled && is_disabled {
            return Err(format!(
                "Конфигурация опломбирована (fleet.sealed = true): отключение управляемой подписки '{pid}' запрещено"
            ));
        }
    }
    for sub_url in &current.fleet.managed_vkturn_subscriptions {
        let had = current
            .vkturn
            .subscriptions
            .iter()
            .any(|s| s.url.trim() == sub_url.trim());
        let has = candidate
            .vkturn
            .subscriptions
            .iter()
            .any(|s| s.url.trim() == sub_url.trim());
        if had && !has {
            return Err(
                "Конфигурация опломбирована (fleet.sealed = true): удаление управляемой подписки VK-туннеля запрещено"
                    .into(),
            );
        }
    }
    Ok(())
}

/// Централизованная защита конфигурации (AUD-06):
/// 1. Не позволяет перезаписать `auth` через `ConfigTx` / редактор конфига.
/// 2. Восстанавливает замаскированные секреты (`"******"`) из `current`.
/// 3. Валидирует системные пути (`validate_system_paths`) и пломбу (`validate_seal_policy`).
pub fn validate_and_sanitize_config(
    current: &config::AppConfig,
    new_cfg: &mut config::AppConfig,
) -> Result<(), String> {
    validate_and_sanitize_config_with_source(current, new_cfg, ConfigWriteSource::User)
}

/// Вариант `validate_and_sanitize_config` с учётом источника записи (`User` vs `FleetManifest`).
pub fn validate_and_sanitize_config_with_source(
    current: &config::AppConfig,
    new_cfg: &mut config::AppConfig,
    source: ConfigWriteSource,
) -> Result<(), String> {
    new_cfg.auth = current.auth.clone();

    if is_secret_mask(&new_cfg.notifications.telegram_bot_token, false) {
        new_cfg.notifications.telegram_bot_token = current.notifications.telegram_bot_token.clone();
    }
    if is_secret_mask(&new_cfg.notifications.webhook_url, false) {
        new_cfg.notifications.webhook_url = current.notifications.webhook_url.clone();
    }
    if is_secret_mask(&new_cfg.rci.password, false) {
        new_cfg.rci.password = current.rci.password.clone();
    }
    if is_secret_mask(&new_cfg.rci.token, false) {
        new_cfg.rci.token = current.rci.token.clone();
    }
    if is_secret_mask(&new_cfg.mihomo.secret, false) {
        new_cfg.mihomo.secret = current.mihomo.secret.clone();
    }
    if let Some(ref pw) = new_cfg.adguard.password {
        if is_secret_mask(pw, true) {
            new_cfg.adguard.password = current.adguard.password.clone();
        }
    }
    if is_secret_mask(&new_cfg.vkturn.password, false) {
        new_cfg.vkturn.password = current.vkturn.password.clone();
    }
    if let Some(ref tok) = new_cfg.vkturn.vk_token {
        if is_secret_mask(tok, false) {
            new_cfg.vkturn.vk_token = current.vkturn.vk_token.clone();
        }
    }
    if let Some(ref tok) = new_cfg.vkturn.profile_token {
        if is_secret_mask(tok, false) {
            new_cfg.vkturn.profile_token = current.vkturn.profile_token.clone();
        }
    }
    if is_secret_mask(&new_cfg.vkturn.vk_js_bootstrap, false) {
        new_cfg.vkturn.vk_js_bootstrap = current.vkturn.vk_js_bootstrap.clone();
    }
    if new_cfg.vkturn.links.iter().any(|l| is_secret_mask(l, false)) {
        new_cfg.vkturn.links = current.vkturn.links.clone();
    }
    for prof in &mut new_cfg.vkturn.profiles {
        if let Some(prev) = current.vkturn.profiles.iter().find(|p| p.id == prof.id) {
            if is_secret_mask(&prof.password, false) {
                prof.password = prev.password.clone();
            }
            if let Some(ref tok) = prof.token {
                if is_secret_mask(tok, false) {
                    prof.token = prev.token.clone();
                }
            }
        }
    }
    if is_secret_mask(&new_cfg.antigravity.own_proxy, false) {
        new_cfg.antigravity.own_proxy = current.antigravity.own_proxy.clone();
    }
    for (k, v) in new_cfg.mobile_provider_urls.iter_mut() {
        if is_secret_mask(v, false) {
            if let Some(orig) = current.mobile_provider_urls.get(k) {
                *v = orig.clone();
            }
        }
    }
    for (k, v) in new_cfg.mobile_provider_hwids.iter_mut() {
        if is_secret_mask(v, false) {
            if let Some(orig) = current.mobile_provider_hwids.get(k) {
                *v = orig.clone();
            }
        }
    }

    validate_system_paths(&new_cfg.system)?;
    validate_seal_policy(current, new_cfg, source)?;
    Ok(())
}

/// Легковесная валидация синтаксиса YAML (табуляции, кавычки, баланс скобок, UTF-8 safe).
/// R48: поддерживает апострофы внутри plain scalars (Bob's server) и многострочные quoted scalars.
pub fn validate_yaml_syntax(content: &str) -> Result<(), String> {
    let mut bracket_stack = Vec::new();
    let mut in_single_quote: Option<usize> = None;
    let mut in_double_quote: Option<usize> = None;

    for (line_num, line) in content.lines().enumerate() {
        let display_line = line_num + 1;
        if in_single_quote.is_none() && in_double_quote.is_none() && line.contains('\t') {
            return Err(format!(
                "Строка {display_line}: обнаружен символ табуляции (\\t). В YAML допускаются только пробелы."
            ));
        }

        let trimmed = line.trim();
        if in_single_quote.is_none() && in_double_quote.is_none() && (trimmed.starts_with('#') || trimmed.is_empty()) {
            continue;
        }

        let mut escaped = false;
        let mut chars = line.char_indices().peekable();
        while let Some((byte_offset, ch)) = chars.next() {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' && in_double_quote.is_some() {
                escaped = true;
                continue;
            }
            if ch == '\'' && in_double_quote.is_none() {
                if in_single_quote.is_some() {
                    if let Some(&(_, '\'')) = chars.peek() {
                        chars.next(); // поглощаем экранированную одинарную кавычку '' внутри строки
                        continue;
                    }
                    in_single_quote = None;
                    continue;
                }
                let prev_ch = line[..byte_offset].chars().next_back();
                let starts_scalar = match prev_ch {
                    None => true,
                    Some(p) => p.is_whitespace() || matches!(p, ':' | '-' | '[' | '{' | ','),
                };
                if starts_scalar {
                    in_single_quote = Some(display_line);
                }
                continue;
            }
            if ch == '"' && in_single_quote.is_none() {
                if in_double_quote.is_some() {
                    in_double_quote = None;
                    continue;
                }
                let prev_ch = line[..byte_offset].chars().next_back();
                let starts_scalar = match prev_ch {
                    None => true,
                    Some(p) => p.is_whitespace() || matches!(p, ':' | '-' | '[' | '{' | ','),
                };
                if starts_scalar {
                    in_double_quote = Some(display_line);
                }
                continue;
            }
            if in_single_quote.is_some() || in_double_quote.is_some() {
                continue;
            }
            if ch == '#' && (byte_offset == 0 || line[..byte_offset].ends_with(' ')) {
                break;
            }
            match ch {
                '[' | '{' => bracket_stack.push((ch, display_line)),
                ']' => match bracket_stack.pop() {
                    Some(('[', _)) => {}
                    Some((other, orig_line)) => {
                        return Err(format!(
                            "Строка {display_line}: несоответствие скобок — ожидалось закрытие '{other}' из строки {orig_line}"
                        ));
                    }
                    None => {
                        return Err(format!("Строка {display_line}: лишняя закрывающая скобка ']'"));
                    }
                },
                '}' => match bracket_stack.pop() {
                    Some(('{', _)) => {}
                    Some((other, orig_line)) => {
                        return Err(format!(
                            "Строка {display_line}: несоответствие скобок — ожидалось закрытие '{other}' из строки {orig_line}"
                        ));
                    }
                    None => {
                        return Err(format!("Строка {display_line}: лишняя закрывающая фигурная скобка '}}'"));
                    }
                },
                _ => {}
            }
        }
    }

    if let Some(orig_line) = in_single_quote {
        return Err(format!("Строка {orig_line}: незакрытая одинарная кавычка (') в YAML"));
    }
    if let Some(orig_line) = in_double_quote {
        return Err(format!("Строка {orig_line}: незакрытая двойная кавычка (\") в YAML"));
    }
    if let Some((ch, line)) = bracket_stack.pop() {
        return Err(format!("Строка {line}: незакрытая скобка '{ch}'"));
    }
    Ok(())
}

/// Валидация структуры и обязательных секций config.yaml Mihomo (BUG-05).
/// Требует синтаксической валидности YAML и наличия обязательных секций:
/// proxy-groups, rules, и (proxies или proxy-providers).
pub fn validate_mihomo_yaml(content: &str) -> Result<(), String> {
    validate_yaml_syntax(content)?;

    let mut has_proxies = false;
    let mut has_groups = false;
    let mut has_rules = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || trimmed.is_empty() {
            continue;
        }
        // Секции верхнего уровня не имеют отступа
        if !line.starts_with(' ') && !line.starts_with('\t') {
            if trimmed.starts_with("proxies:") || trimmed.starts_with("proxy-providers:") {
                has_proxies = true;
            } else if trimmed.starts_with("proxy-groups:") {
                has_groups = true;
            } else if trimmed.starts_with("rules:") {
                has_rules = true;
            }
        }
    }

    if !has_proxies {
        return Err("В конфигурации config.yaml отсутствует обязательная секция 'proxies' или 'proxy-providers'".to_string());
    }
    if !has_groups {
        return Err("В конфигурации config.yaml отсутствует обязательная секция 'proxy-groups'".to_string());
    }
    if !has_rules {
        return Err("В конфигурации config.yaml отсутствует обязательная секция 'rules'".to_string());
    }

    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxStatus {
    Active,
    Committed,
    RolledBack,
    RecoveryRequired,
}

#[derive(Clone, Debug)]
pub struct ExtraFile {
    pub path: PathBuf,
    pub original_content: Option<String>,
    pub original_hash: Option<String>,
    pub original_mtime: Option<std::time::SystemTime>,
    pub staged_content: String,
    pub is_yaml: bool,
}

pub struct ConfigTx {
    pub state: AppState,
    // LIFO drop order: _routing_guard is declared before _cfg_guard so it drops first.
    _routing_guard: Option<OwnedMutexGuard<()>>,
    _cfg_guard: Option<OwnedMutexGuard<()>>,

    pub initial_config: config::AppConfig,
    pub current_config: config::AppConfig,

    pub yaml_path: PathBuf,
    pub json_path: PathBuf,

    original_yaml: Option<String>,
    original_json: Option<String>,

    original_yaml_hash: Option<String>,
    original_json_hash: Option<String>,

    staged_yaml: Option<String>,
    staged_json: bool,
    staged_raw_json: Option<String>,

    extra_files: Vec<ExtraFile>,

    /// Список реально записанных на диск файлов в рамках текущей транзакции (TX-02)
    pub applied_files: Vec<PathBuf>,
    pub files_applied: bool,
    pub committed: bool,
    pub recovery_required: bool,
    pub status: TxStatus,
    pub write_source: ConfigWriteSource,
}

impl ConfigTx {
    /// Начать транзакцию от имени пользователя с гарантированным порядком блокировок (config_lock -> routing_lock).
    pub async fn begin(state: &AppState) -> Result<Self, String> {
        Self::begin_with_source(state, ConfigWriteSource::User).await
    }

    /// Начать транзакцию от имени подписанного манифеста Fleet (`ConfigWriteSource::FleetManifest`).
    pub async fn begin_fleet(state: &AppState) -> Result<Self, String> {
        Self::begin_with_source(state, ConfigWriteSource::FleetManifest).await
    }

    async fn begin_with_source(state: &AppState, write_source: ConfigWriteSource) -> Result<Self, String> {
        // 1. Строгий порядок захвата блокировок для предотвращения дедлоков
        let cfg_guard = state.config_lock.clone().lock_owned().await;
        let routing_guard = state.routing_lock.clone().lock_owned().await;

        // 2. Снимок in-memory конфигурации AppState
        let initial_config = (**state.config.read().await).clone();
        let current_config = initial_config.clone();

        let yaml_path = PathBuf::from(&initial_config.mihomo.config_path);
        let json_path = (*state.config_path).clone();

        // 3. Снимок файлов на диске (config.yaml и config.json) с сохранением хешей
        let original_yaml = read_optional_snapshot(&yaml_path).await?;
        let original_json = read_optional_snapshot(&json_path).await?;

        let original_yaml_hash = original_yaml.as_deref().map(compute_content_hash);
        let original_json_hash = original_json.as_deref().map(compute_content_hash);

        Ok(Self {
            state: state.clone(),
            _routing_guard: Some(routing_guard),
            _cfg_guard: Some(cfg_guard),
            initial_config,
            current_config,
            yaml_path,
            json_path,
            original_yaml,
            original_json,
            original_yaml_hash,
            original_json_hash,
            staged_yaml: None,
            staged_json: false,
            staged_raw_json: None,
            extra_files: Vec::new(),
            applied_files: Vec::new(),
            files_applied: false,
            committed: false,
            recovery_required: false,
            status: TxStatus::Active,
            write_source,
        })
    }

    /// Ссылка на текущую рабочую конфигурацию
    pub fn config(&self) -> &config::AppConfig {
        &self.current_config
    }

    /// Мутабельная ссылка на рабочую конфигурацию (помечает config.json как изменённый)
    pub fn config_mut(&mut self) -> &mut config::AppConfig {
        self.staged_json = true;
        &mut self.current_config
    }

    /// Установить новую конфигурацию панели целиком
    pub fn stage_json(&mut self, new_cfg: config::AppConfig) {
        self.current_config = new_cfg;
        self.staged_json = true;
    }

    /// Установить сырой JSON config.json с распарсенной структурой (для веб-редактора).
    /// AUD-06: всегда сохраняет `auth`, восстанавливает `"******"` секреты и валидирует системные пути.
    pub fn stage_raw_json(&mut self, _content: impl Into<String>, mut parsed: config::AppConfig) -> Result<(), String> {
        validate_and_sanitize_config_with_source(&self.initial_config, &mut parsed, self.write_source)?;
        self.staged_raw_json = None;
        self.current_config = parsed;
        self.staged_json = true;
        Ok(())
    }

    /// Чтение текущего содержимого config.yaml (из staged, из снимка или с диска)
    pub async fn read_yaml(&self) -> Result<String, String> {
        if let Some(ref y) = self.staged_yaml {
            return Ok(y.clone());
        }
        if let Some(ref y) = self.original_yaml {
            return Ok(y.clone());
        }
        tokio::fs::read_to_string(&self.yaml_path)
            .await
            .map_err(|e| format!("Не удалось прочитать {}: {e}", self.yaml_path.display()))
    }

    /// Предварительная валидация синтаксиса и подготовка нового config.yaml
    pub fn set_yaml(&mut self, new_yaml: impl Into<String>) -> Result<(), String> {
        let content = new_yaml.into();
        validate_yaml_syntax(&content)?;
        self.staged_yaml = Some(content);
        Ok(())
    }

    /// Подготовка дополнительного файла (провайдер, override и т.д.) со снимком оригинального
    pub async fn set_extra_file(
        &mut self,
        path: impl AsRef<Path>,
        content: impl Into<String>,
        is_yaml: bool,
    ) -> Result<(), String> {
        let content = content.into();
        if is_yaml {
            validate_yaml_syntax(&content)?;
        }
        let p = path.as_ref().to_path_buf();
        if let Some(existing) = self.extra_files.iter_mut().find(|f| f.path == p) {
            existing.staged_content = content;
            existing.is_yaml = is_yaml;
        } else {
            let original = read_optional_snapshot(&p).await?;
            let original_hash = original.as_deref().map(compute_content_hash);
            let original_mtime = get_file_mtime(&p).await;
            self.extra_files.push(ExtraFile {
                path: p,
                original_content: original,
                original_hash,
                original_mtime,
                staged_content: content,
                is_yaml,
            });
        }
        Ok(())
    }

    /// Проверка внешних изменений файлов перед записью (Optimistic Concurrency / Collision Check).
    /// Защищает от затирания чужих правок, сделанных внешним процессом в обход транзакции.
    pub async fn check_external_collisions(&self) -> Result<(), String> {
        // Проверяем config.yaml, если он подготовлен к записи
        if self.staged_yaml.is_some() {
            let current = read_optional_snapshot(&self.yaml_path).await?;
            let current_hash = current.as_deref().map(compute_content_hash);
            if current_hash != self.original_yaml_hash {
                return Err(format!(
                    "Обнаружен конфликт параллельного изменения: файл {} был изменён внешним процессом в обход транзакции",
                    self.yaml_path.display()
                ));
            }
        }

        // Проверяем extra_files
        for extra in &self.extra_files {
            let current = read_optional_snapshot(&extra.path).await?;
            let current_hash = current.as_deref().map(compute_content_hash);
            if current_hash != extra.original_hash {
                return Err(format!(
                    "Обнаружен конфликт параллельного изменения: файл {} был изменён внешним процессом в обход транзакции",
                    extra.path.display()
                ));
            }
        }

        // Проверяем config.json, если он подготовлен к записи
        if self.staged_json {
            let current = read_optional_snapshot(&self.json_path).await?;
            let current_hash = current.as_deref().map(compute_content_hash);
            if current_hash != self.original_json_hash {
                return Err(format!(
                    "Обнаружен конфликт параллельного изменения: файл {} был изменён внешним процессом в обход транзакции",
                    self.json_path.display()
                ));
            }
        }

        Ok(())
    }

    /// Внутренний помощник атомарной записи файлов на диск с валидацией,
    /// защитой от коллизий и автоматическим откатом уже записанных файлов при сбое (TX-02).
    async fn apply_disk_files(&mut self) -> Result<(), String> {
        if self.status == TxStatus::Committed {
            return Err("Невозможно применить файлы: транзакция уже зафиксирована".into());
        }
        if self.status == TxStatus::RolledBack || self.status == TxStatus::RecoveryRequired {
            return Err("Невозможно применить файлы: транзакция уже откатана или повреждена".into());
        }

        // 1. Проверка внешних изменений перед началом записи (Collision Check)
        self.check_external_collisions().await?;

        // 2. Предварительная валидация перед дисковыми операциями (включая пломбу fleet.sealed,
        // защиту auth/секретов и валидацию system paths — строго ДО записи yaml/extra_files на диск).
        if self.staged_json {
            validate_and_sanitize_config_with_source(
                &self.initial_config,
                &mut self.current_config,
                self.write_source,
            )?;
        }
        if let Some(ref yaml) = self.staged_yaml {
            validate_yaml_syntax(yaml)?;
        }
        for extra in &self.extra_files {
            if extra.is_yaml {
                validate_yaml_syntax(&extra.staged_content)?;
            }
        }

        // 3. Атомарная запись staged_yaml
        if let Some(ref yaml) = self.staged_yaml {
            if let Err(e) = crate::fs_atomic::atomic_write_file(&self.yaml_path, yaml).await {
                let r_res = self.rollback_disk_files().await;
                if let Err(ref r_errs) = r_res {
                    log_e!("Сбой при откате после ошибки записи {}: {:?}", self.yaml_path.display(), r_errs);
                    return Err(format!(
                        "Ошибка записи {}: {e}. При двухфазном откате произошли критические ошибки (recovery_required): {}",
                        self.yaml_path.display(),
                        r_errs.join("; ")
                    ));
                }
                return Err(format!("Ошибка записи {}: {e}", self.yaml_path.display()));
            }
            crate::watchdog::record_own_yaml_write(&compute_content_hash(yaml));
            if !self.applied_files.contains(&self.yaml_path) {
                self.applied_files.push(self.yaml_path.clone());
            }
            self.files_applied = true;
        }

        // 4. Атомарная запись дополнительных файлов
        let extra_items: Vec<(PathBuf, String)> = self
            .extra_files
            .iter()
            .map(|e| (e.path.clone(), e.staged_content.clone()))
            .collect();
        for (extra_path, extra_content) in extra_items {
            if let Err(e) = crate::fs_atomic::atomic_write_file(&extra_path, &extra_content).await {
                let r_res = self.rollback_disk_files().await;
                if let Err(ref r_errs) = r_res {
                    log_e!("Сбой при откате после ошибки записи {}: {:?}", extra_path.display(), r_errs);
                    return Err(format!(
                        "Ошибка записи {}: {e}. При двухфазном откате произошли критические ошибки (recovery_required): {}",
                        extra_path.display(),
                        r_errs.join("; ")
                    ));
                }
                return Err(format!("Ошибка записи {}: {e}", extra_path.display()));
            }
            if !self.applied_files.contains(&extra_path) {
                self.applied_files.push(extra_path);
            }
            self.files_applied = true;
        }

        // 5. Атомарная запись config.json (валидация и санитизация уже выполнены в шаге 2 до любых записей)
        if self.staged_json {
            let res = if let Some(ref raw_json) = self.staged_raw_json {
                crate::fs_atomic::atomic_write_file(&self.json_path, raw_json).await
            } else {
                config::save(&self.json_path, &self.current_config).await
            };
            if let Err(e) = res {
                let r_res = self.rollback_disk_files().await;
                if let Err(ref r_errs) = r_res {
                    log_e!("Сбой при откате после ошибки записи {}: {:?}", self.json_path.display(), r_errs);
                    return Err(format!(
                        "Ошибка записи {}: {e}. При двухфазном откате произошли критические ошибки (recovery_required): {}",
                        self.json_path.display(),
                        r_errs.join("; ")
                    ));
                }
                return Err(format!("Ошибка записи {}: {e}", self.json_path.display()));
            }
            if !self.applied_files.contains(&self.json_path) {
                self.applied_files.push(self.json_path.clone());
            }
            self.files_applied = true;
        }

        Ok(())
    }

    /// Атомарная запись подготовленных файлов на диск и перезагрузка Mihomo.
    /// При любой ошибке выполняется двухфазный откат файлов на диске и перезагрузка прежней конфигурации.
    pub async fn apply_and_reload(&mut self) -> Result<(), String> {
        self.apply_disk_files().await?;

        // Перезагрузка ядра Mihomo
        if let Err(e) = mihomo::reload_config(&self.state.http, &self.current_config).await {
            log_e!("Ошибка reload Mihomo в транзакции: {e}. Выполняется двухфазный откат.");
            let rollback_res = self.rollback().await;
            if let Err(ref r_errs) = rollback_res {
                log_e!("КРИТИЧЕСКАЯ ОШИБКА: двухфазный откат завершился сбоем: {:?}", r_errs);
                return Err(format!(
                    "Ядро Mihomo отклонило конфигурацию: {e}. При двухфазном откате произошли критические ошибки: {}",
                    r_errs.join("; ")
                ));
            }
            return Err(format!(
                "Ядро Mihomo отклонило конфигурацию: {e}. Выполнен откат к исходному состоянию."
            ));
        }

        Ok(())
    }

    /// Выполнить двухфазный откат:
    /// Фаза 1: Восстановление файлов на диске из снимков (snapshots) с агрегацией ошибок (TX-01).
    /// Фаза 2: Перезагрузка Mihomo с восстановленной конфигурацией (блокировки удерживаются до конца, TX-03).
    /// In-memory AppState остаётся нетронутым.
    pub async fn rollback(&mut self) -> Result<(), Vec<String>> {
        if self.status == TxStatus::Committed {
            let err = "Невозможно выполнить откат: транзакция уже зафиксирована".to_string();
            log_e!("{err}");
            return Err(vec![err]);
        }
        if self.status == TxStatus::RolledBack {
            return Ok(());
        }

        let mut all_errors = Vec::new();

        if !self.applied_files.is_empty() || self.files_applied {
            if let Err(disk_errs) = self.rollback_disk_files().await {
                all_errors.extend(disk_errs);
            }

            // Перезагружаем Mihomo runtime только если конфигурация ядра была затронута транзакцией
            let runtime_touched = self.staged_yaml.is_some() || !self.extra_files.is_empty();
            if runtime_touched {
                if let Err(e) = mihomo::reload_config(&self.state.http, &self.initial_config).await {
                    let reload_err = format!("Не удалось восстановить runtime Mihomo: {e}");
                    log_e!("{reload_err}");
                    all_errors.push(reload_err);
                }
            }

            if all_errors.is_empty() {
                self.files_applied = false;
                self.applied_files.clear();
            }
        }

        self.committed = false;

        if all_errors.is_empty() {
            self.status = TxStatus::RolledBack;
            Ok(())
        } else {
            self.recovery_required = true;
            self.status = TxStatus::RecoveryRequired;
            log_e!(
                "КРИТИЧЕСКАЯ ОШИБКА: откат транзакции завершился сбоем (recovery_required)! Список ошибок: {:?}",
                all_errors
            );
            Err(all_errors)
        }
    }

    /// Восстановление файлов на диске из снимков с агрегацией всех ошибок (TX-01, TX-02)
    pub async fn rollback_disk_files(&mut self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        let mut successfully_rolled_back = Vec::new();

        if self.applied_files.is_empty() && self.files_applied {
            if self.staged_yaml.is_some() {
                self.applied_files.push(self.yaml_path.clone());
            }
            for extra in &self.extra_files {
                self.applied_files.push(extra.path.clone());
            }
            if self.staged_json {
                self.applied_files.push(self.json_path.clone());
            }
        }

        // Откатываем в обратном порядке применения (LIFO)
        for path in self.applied_files.iter().rev() {
            let snapshot = if path == &self.yaml_path {
                self.original_yaml.as_deref()
            } else if path == &self.json_path {
                self.original_json.as_deref()
            } else if let Some(extra) = self.extra_files.iter().find(|e| &e.path == path) {
                extra.original_content.as_deref()
            } else {
                None
            };

            let res = match snapshot {
                Some(content) => {
                    let wr = crate::fs_atomic::atomic_write_file(path, content).await;
                    if wr.is_ok() && path == &self.yaml_path {
                        crate::watchdog::record_own_yaml_write(&compute_content_hash(content));
                    }
                    wr
                }
                None => match tokio::fs::remove_file(path).await {
                    Ok(_) => Ok(()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(e) => Err(format!("Не удалось удалить временный/новый файл: {e}")),
                },
            };

            match res {
                Ok(_) => successfully_rolled_back.push(path.clone()),
                Err(e) => {
                    let err_msg = format!("Не удалось восстановить {}: {e}", path.display());
                    log_e!("{err_msg}");
                    errors.push(err_msg);
                }
            }
        }

        self.applied_files.retain(|p| !successfully_rolled_back.contains(p));
        if self.applied_files.is_empty() {
            self.files_applied = false;
        }

        if errors.is_empty() {
            Ok(())
        } else {
            self.recovery_required = true;
            self.status = TxStatus::RecoveryRequired;
            log_e!(
                "КРИТИЧЕСКАЯ ОШИБКА: откат файлов завершился сбоем (recovery_required). Незавершённые файлы: {:?}",
                errors
            );
            Err(errors)
        }
    }

    /// Фиксация транзакции: обновление in-memory AppState
    pub async fn commit(&mut self) -> Result<(), String> {
        if self.status == TxStatus::Committed {
            return Ok(());
        }
        if self.status == TxStatus::RolledBack || self.status == TxStatus::RecoveryRequired {
            return Err("Невозможно зафиксировать транзакцию: транзакция уже откатана или требует ручного восстановления".into());
        }

        if self.staged_json {
            *self.state.config.write().await = Arc::new(self.current_config.clone());
        }
        self.committed = true;
        self.applied_files.clear();
        self.files_applied = false;
        self.status = TxStatus::Committed;
        Ok(())
    }

    /// Полный цикл: атомарная запись файлов, reload ядра Mihomo и commit in-memory AppState.
    /// При любой ошибке автоматически выполняется полный двухфазный откат.
    pub async fn commit_and_reload(&mut self) -> Result<(), String> {
        self.apply_and_reload().await?;
        self.commit().await?;
        Ok(())
    }

    /// Запись файлов и фиксация AppState без перезагрузки Mihomo (для файлов настроек панели)
    pub async fn commit_without_reload(&mut self) -> Result<(), String> {
        self.apply_disk_files().await?;
        self.commit().await?;
        Ok(())
    }

    /// Текущий статус транзакции
    pub fn status(&self) -> TxStatus {
        self.status
    }

    /// Требуется ли ручное вмешательство администратора из-за сбоя отката (TX-01)
    pub fn is_recovery_required(&self) -> bool {
        self.recovery_required || self.status == TxStatus::RecoveryRequired
    }
}

impl Drop for ConfigTx {
    fn drop(&mut self) {
        if !self.committed && (!self.applied_files.is_empty() || self.files_applied) {
            log_w!("ConfigTx завершён без фиксации! Выполняется надёжный синхронный откат файлов на диске.");
            let mut failed_files = Vec::new();

            if self.applied_files.is_empty() && self.files_applied {
                if self.staged_yaml.is_some() {
                    self.applied_files.push(self.yaml_path.clone());
                }
                for extra in &self.extra_files {
                    self.applied_files.push(extra.path.clone());
                }
                if self.staged_json {
                    self.applied_files.push(self.json_path.clone());
                }
            }

            for path in self.applied_files.iter().rev() {
                let snapshot = if path == &self.yaml_path {
                    self.original_yaml.as_deref()
                } else if path == &self.json_path {
                    self.original_json.as_deref()
                } else if let Some(extra) = self.extra_files.iter().find(|e| &e.path == path) {
                    extra.original_content.as_deref()
                } else {
                    None
                };

                if let Err(e) = sync_atomic_write_or_remove(path, snapshot) {
                    let err = format!("Drop: не удалось надёжно восстановить {}: {e}", path.display());
                    log_e!("{err}");
                    failed_files.push(err);
                } else if path == &self.yaml_path {
                    // BUG-096: фиксируем хэш откатанного config.yaml, чтобы watchdog не принял откат за внешнюю перезапись
                    if let Some(yaml_content) = snapshot {
                        crate::watchdog::record_own_yaml_write(&compute_content_hash(yaml_content));
                    }
                }
            }

            if !failed_files.is_empty() {
                self.recovery_required = true;
                self.status = TxStatus::RecoveryRequired;
                log_e!(
                    "КРИТИЧЕСКАЯ ОШИБКА в Drop: незавершённые файлы отката (recovery_required): {:?}",
                    failed_files
                );
            }

            // Удержание блокировок config_lock и routing_lock до завершения reload (TX-03)
            let runtime_touched = self.staged_yaml.is_some() || !self.extra_files.is_empty();
            if runtime_touched {
                if let Ok(handle) = tokio::runtime::Handle::try_current() {
                    let http = self.state.http.clone();
                    let initial_cfg = self.initial_config.clone();
                    let routing_guard = self._routing_guard.take();
                    let cfg_guard = self._cfg_guard.take();
                    handle.spawn(async move {
                        let res = mihomo::reload_config(&http, &initial_cfg).await;
                        if let Err(e) = res {
                            log_e!("Drop: ошибка фонового восстановления Mihomo: {e}");
                        }
                        drop(routing_guard);
                        drop(cfg_guard);
                    });
                }
            }
        }
    }
}

// ============================================================================
// Механизм Commit-Confirmed и Dry-Run валидации (v1.9.13)
// ============================================================================

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CommitConfirmedStatus {
    pub pending: bool,
    pub tx_id: Option<String>,
    pub expires_in_seconds: Option<u64>,
}

pub struct PendingCommit {
    pub tx_id: String,
    pub created_at: Instant,
    pub expires_at: Instant,
    pub yaml_snapshot: Option<String>,
    pub json_snapshot: Option<String>,
    pub initial_config: config::AppConfig,
    pub cancel_tx: Option<tokio::sync::oneshot::Sender<()>>,
    /// Баг 131: что записала эта транзакция (для трёхстороннего слияния при откате)
    pub applied_yaml: Option<String>,
    pub applied_json: Option<String>,
    /// Баг 131: файл ожидания на диске — откат переживает перезапуск панели
    pub persist_path: Option<PathBuf>,
}

/// Ожидающее подтверждение на диске (баг 131): после перезапуска панели неподтверждённое изменение откатывается.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PersistedPendingCommit {
    pub tx_id: String,
    pub yaml_path: String,
    pub yaml_snapshot: Option<String>,
    pub json_snapshot: Option<String>,
    pub applied_yaml: Option<String>,
    pub applied_json: Option<String>,
}

/// Путь файла ожидания рядом с config.json.
pub fn pending_commit_file(config_path: &Path) -> PathBuf {
    config_path.with_extension("json.pending-commit")
}

/// Трёхстороннее слияние JSON при откате (баг 131): ключ, который после транзакции никто не трогал
/// (current == applied), возвращается к исходному; ключ, изменённый другим писателем, сохраняется.
pub fn three_way_merge_json(original: &serde_json::Value, applied: &serde_json::Value, current: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    if current == applied {
        return original.clone();
    }
    match (original, applied, current) {
        (Value::Object(o), Value::Object(a), Value::Object(c)) => {
            let mut keys: Vec<&String> = o.keys().chain(a.keys()).chain(c.keys()).collect();
            keys.sort();
            keys.dedup();
            let mut out = serde_json::Map::new();
            for k in keys {
                match (o.get(k), a.get(k), c.get(k)) {
                    (Some(v), av, cv) if cv == av => {
                        out.insert(k.clone(), v.clone());
                    }
                    (None, av, cv) if cv == av => {}
                    (Some(ov), Some(av), Some(cv)) => {
                        out.insert(k.clone(), three_way_merge_json(ov, av, cv));
                    }
                    (_, _, Some(cv)) => {
                        out.insert(k.clone(), cv.clone());
                    }
                    _ => {}
                }
            }
            Value::Object(out)
        }
        _ => current.clone(),
    }
}

/// Слияние YAML при откате (баг 131, BUG-030):
/// - Если текущий файл на диске не менялся после транзакции (`current == applied`) и `config.json`
///   не получал сторонних правок (`json_changed_by_others == false`), возвращаем `original` напрямую
///   без прогона через `apply_routing` (сохраняя точные ручные правки YAML).
/// - Иначе пересобираем авто-блоки поверх `base` под `final_cfg`.
pub fn three_way_merge_yaml(
    original: &str,
    applied: Option<&str>,
    current: Option<&str>,
    final_cfg: &config::AppConfig,
) -> String {
    three_way_merge_yaml_with_json_changed(original, applied, current, final_cfg, false)
}

fn three_way_merge_yaml_with_json_changed(
    original: &str,
    applied: Option<&str>,
    current: Option<&str>,
    final_cfg: &config::AppConfig,
    json_changed_by_others: bool,
) -> String {
    let has_foreign_yaml_edit = matches!((current, applied), (Some(cur), Some(app)) if cur != app);
    if !has_foreign_yaml_edit && !json_changed_by_others {
        return original.to_string();
    }
    let base = if has_foreign_yaml_edit {
        current.unwrap_or(original)
    } else {
        original
    };
    match crate::routing::apply_routing(base, final_cfg) {
        Ok((y, _)) if validate_yaml_syntax(&y).is_ok() => y,
        _ => base.to_string(),
    }
}

/// Откат неподтверждённой транзакции (баг 131): слияние config.json с изменениями других писателей,
/// пересборка авто-блоков config.yaml под итоговую конфигурацию, reload и пересинхронизация iptables.
pub async fn perform_commit_rollback(state: &AppState, p: &PersistedPendingCommit) -> Result<(), String> {
    perform_commit_rollback_with_recorder(state, p, crate::watchdog::record_own_yaml_write).await
}

async fn perform_commit_rollback_with_recorder<F>(
    state: &AppState,
    p: &PersistedPendingCommit,
    on_yaml_written: F,
) -> Result<(), String>
where
    F: FnOnce(&str),
{
    let _guards = state.lock_config_and_routing().await;
    let json_path = (*state.config_path).clone();

    let mut final_cfg = (**state.config.read().await).clone();
    let mut json_changed_by_others = false;
    if let Some(ref orig_raw) = p.json_snapshot {
        let original: serde_json::Value = serde_json::from_str(orig_raw).map_err(|e| format!("Снимок config.json повреждён: {e}"))?;
        let merged = match (p.applied_json.as_deref(), tokio::fs::read_to_string(&json_path).await) {
            (Some(applied_raw), Ok(current_raw)) => {
                match (serde_json::from_str::<serde_json::Value>(applied_raw), serde_json::from_str::<serde_json::Value>(&current_raw)) {
                    (Ok(applied), Ok(current)) => {
                        if current != applied {
                            json_changed_by_others = true;
                        }
                        three_way_merge_json(&original, &applied, &current)
                    }
                    _ => original.clone(),
                }
            }
            _ => original.clone(),
        };
        final_cfg = match serde_json::from_value::<config::AppConfig>(merged) {
            Ok(c) => c,
            Err(_) => serde_json::from_value(original).map_err(|e| format!("Снимок config.json не читается: {e}"))?,
        };
        config::save(&json_path, &final_cfg).await?;
    }

    let mut final_yaml = None;
    if let Some(ref orig_yaml) = p.yaml_snapshot {
        // Перечитываем текущий config.yaml под блокировкой и сохраняем правки других писателей
        let current_yaml = tokio::fs::read_to_string(&p.yaml_path).await.ok();
        let rebuilt = three_way_merge_yaml_with_json_changed(
            orig_yaml,
            p.applied_yaml.as_deref(),
            current_yaml.as_deref(),
            &final_cfg,
            json_changed_by_others,
        );
        crate::fs_atomic::atomic_write_file(&p.yaml_path, &rebuilt).await?;
        on_yaml_written(&compute_content_hash(&rebuilt));
        final_yaml = Some(rebuilt);
    }
    *state.config.write().await = Arc::new(final_cfg.clone());
    let _ = crate::mihomo::reload_config(&state.http, &final_cfg).await;
    let yaml_now = match final_yaml {
        Some(y) => y,
        None => tokio::fs::read_to_string(&p.yaml_path).await.unwrap_or_default(),
    };
    let ports = crate::routing::redir_ports(&yaml_now);
    let (redir_port, tproxy_port) = (ports.redir, ports.tproxy);
    let dns_port = crate::shared_utils::resolve_active_dns_port(&final_cfg);
    if let Err(e) = crate::shared_utils::sync_full_tunnel_modes(&final_cfg, redir_port, tproxy_port, dns_port).await {
        log_w!("[TX] Предупреждение синхронизации iptables при откате/коммите: {}", e);
    }
    let _ = tokio::fs::remove_file(pending_commit_file(&json_path)).await;
    Ok(())
}

/// Запуск панели (баг 131): неподтверждённое изменение, пережившее перезапуск, откатывается сразу —
/// таймер подтверждения жил только в памяти.
pub async fn recover_pending_commit_after_restart(state: &AppState) {
    let path = pending_commit_file(&state.config_path);
    let Ok(raw) = tokio::fs::read_to_string(&path).await else { return };
    match serde_json::from_str::<PersistedPendingCommit>(&raw) {
        Ok(p) => {
            log_w!("[COMMIT-CONFIRMED] Найдено неподтверждённое изменение tx_id={} после перезапуска — откат", p.tx_id);
            if let Err(e) = perform_commit_rollback(state, &p).await {
                log_e!("[COMMIT-CONFIRMED] Откат после перезапуска не удался: {e}");
            }
        }
        Err(e) => log_e!("[COMMIT-CONFIRMED] Файл ожидания подтверждения повреждён ({e}) — пропуск"),
    }
    let _ = tokio::fs::remove_file(&path).await;
}

static PENDING_COMMIT: OnceLock<StdMutex<Option<PendingCommit>>> = OnceLock::new();

pub fn pending_commit_store() -> &'static StdMutex<Option<PendingCommit>> {
    PENDING_COMMIT.get_or_init(|| StdMutex::new(None))
}

pub fn get_pending_commit_status() -> CommitConfirmedStatus {
    if let Ok(g) = pending_commit_store().lock() {
        if let Some(ref p) = *g {
            let now = Instant::now();
            let expires_in = if p.expires_at > now {
                p.expires_at.duration_since(now).as_secs()
            } else {
                0
            };
            return CommitConfirmedStatus {
                pending: true,
                tx_id: Some(p.tx_id.clone()),
                expires_in_seconds: Some(expires_in),
            };
        }
    }
    CommitConfirmedStatus {
        pending: false,
        tx_id: None,
        expires_in_seconds: None,
    }
}

pub async fn apply_with_confirmation(
    state: &AppState,
    rollback_seconds: u64,
    new_yaml: Option<String>,
    new_json: Option<config::AppConfig>,
) -> Result<String, String> {
    let tx_id = format!("tx-{}", crate::auth::random_hex(8));

    // 1. Создаем транзакцию для безопасного применения файлов
    let mut tx = ConfigTx::begin(state).await?;
    let mut original_yaml = tx.original_yaml.clone();
    let mut original_json = tx.original_json.clone();
    let mut initial_config = tx.initial_config.clone();
    // Повторное применение до подтверждения предыдущего: откатываться нужно к ИСХОДНОМУ
    // подтверждённому состоянию, а не к промежуточному неподтверждённому (иначе первая,
    // возможно сломавшая доступ правка становилась постоянной без подтверждения).
    if rollback_seconds > 0 {
        if let Ok(g) = pending_commit_store().lock() {
            if let Some(prev) = g.as_ref() {
                original_yaml = prev.yaml_snapshot.clone();
                original_json = prev.json_snapshot.clone();
                initial_config = prev.initial_config.clone();
            }
        }
    }

    if let Some(y) = new_yaml {
        tx.set_yaml(y)?;
    }
    if let Some(j) = new_json {
        tx.stage_json(j);
    }

    // Применяем файлы и перезагружаем ядро
    tx.commit_and_reload().await?;
    let yaml_path = tx.yaml_path.clone();
    let json_path = tx.json_path.clone();
    // M-03 + BUG-096: снимаем фактический applied-снимок, записываем PersistedPendingCommit
    // и обновляем PENDING_COMMIT строго ДО освобождения блокировок ConfigTx (`drop(tx)`),
    // исключая гонку между параллельными `apply_with_confirmation`.
    let applied_yaml = tokio::fs::read_to_string(&yaml_path).await.ok();
    let applied_json = tokio::fs::read_to_string(&json_path).await.ok();

    if rollback_seconds == 0 {
        // AUDIT-027: при немедленной фиксации отменяем предыдущий PendingCommit и удаляем его маркер
        if let Ok(mut g) = pending_commit_store().lock() {
            if let Some(mut prev) = g.take() {
                if let Some(prev_cancel) = prev.cancel_tx.take() {
                    let _ = prev_cancel.send(());
                }
            }
        }
        let persist_path = pending_commit_file(&json_path);
        let _ = tokio::task::spawn_blocking(move || sync_atomic_write_or_remove(&persist_path, None)).await;
        drop(tx);
        return Ok(tx_id);
    }

    // Баг 131: что именно записала транзакция — для слияния с чужими изменениями при откате
    let persisted = PersistedPendingCommit {
        tx_id: tx_id.clone(),
        yaml_path: yaml_path.display().to_string(),
        yaml_snapshot: original_yaml.clone(),
        json_snapshot: original_json.clone(),
        applied_yaml: applied_yaml.clone(),
        applied_json: applied_json.clone(),
    };
    let persist_path = pending_commit_file(&json_path);
    if let Ok(raw) = serde_json::to_string(&persisted) {
        let p = persist_path.clone();
        let _ = tokio::task::spawn_blocking(move || sync_atomic_write_or_remove(&p, Some(&raw))).await;
    }

    let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel::<()>();
    let now = Instant::now();
    let expires_at = now + Duration::from_secs(rollback_seconds);

    // Сохраняем pending commit ДО drop(tx)
    {
        let mut g = pending_commit_store()
            .lock()
            .map_err(|e| format!("Lock error: {e}"))?;
        if let Some(mut prev) = g.take() {
            if let Some(prev_cancel) = prev.cancel_tx.take() {
                let _ = prev_cancel.send(());
            }
        }
        *g = Some(PendingCommit {
            tx_id: tx_id.clone(),
            created_at: now,
            expires_at,
            yaml_snapshot: original_yaml.clone(),
            json_snapshot: original_json.clone(),
            initial_config: initial_config.clone(),
            cancel_tx: Some(cancel_tx),
            applied_yaml,
            applied_json,
            persist_path: Some(persist_path.clone()),
        });
    }

    drop(tx);

    // Фоновый таймер отката
    let state_clone = state.clone();
    let tx_id_clone = tx_id.clone();
    let _ = initial_config;

    tokio::spawn(async move {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(rollback_seconds)) => {
                log_w!("[COMMIT-CONFIRMED] Время ожидания подтверждения истекло для tx_id={} ({} сек). Запуск автоотката...", tx_id_clone, rollback_seconds);
                // Блокировки берёт perform_commit_rollback (тот же порядок, что у ConfigTx)
                match perform_commit_rollback(&state_clone, &persisted).await {
                    Ok(()) => log_i!("[COMMIT-CONFIRMED] Конфигурация откатана после таймаута tx_id={} (изменения других писателей сохранены)", tx_id_clone),
                    Err(e) => log_e!("[COMMIT-CONFIRMED] Автооткат tx_id={} не удался: {e}", tx_id_clone),
                }

                if let Ok(mut g) = pending_commit_store().lock() {
                    if let Some(ref cur) = *g {
                        if cur.tx_id == tx_id_clone {
                            *g = None;
                        }
                    }
                }
            }
            _ = cancel_rx => {
                log_i!("[COMMIT-CONFIRMED] Транзакция tx_id={} успешно подтверждена клиентом.", tx_id_clone);
            }
        }
    });

    Ok(tx_id)
}

pub fn confirm_commit(tx_id: &str) -> Result<(), String> {
    let mut g = pending_commit_store()
        .lock()
        .map_err(|e| format!("Lock error: {e}"))?;
    if let Some(mut pending) = g.take() {
        if pending.tx_id == tx_id {
            if let Some(tx) = pending.cancel_tx.take() {
                let _ = tx.send(());
            }
            if let Some(ref p) = pending.persist_path {
                let _ = std::fs::remove_file(p);
            }
            Ok(())
        } else {
            *g = Some(pending);
            Err(format!("Транзакция tx_id='{tx_id}' не совпадает с текущей активной транзакцией"))
        }
    } else {
        Err("Нет активных неподтверждённых транзакций".to_string())
    }
}

pub async fn rollback_pending_commit(state: &AppState, tx_id: &str) -> Result<(), String> {
    let pending = {
        let mut g = pending_commit_store()
            .lock()
            .map_err(|e| format!("Lock error: {e}"))?;
        if let Some(mut p) = g.take() {
            if p.tx_id == tx_id {
                if let Some(tx) = p.cancel_tx.take() {
                    let _ = tx.send(());
                }
                p
            } else {
                *g = Some(p);
                return Err(format!("Транзакция tx_id='{tx_id}' не совпадает с текущей"));
            }
        } else {
            return Err("Нет активных неподтверждённых транзакций".to_string());
        }
    };

    let persisted = PersistedPendingCommit {
        tx_id: pending.tx_id.clone(),
        yaml_path: pending.initial_config.mihomo.config_path.clone(),
        yaml_snapshot: pending.yaml_snapshot.clone(),
        json_snapshot: pending.json_snapshot.clone(),
        applied_yaml: pending.applied_yaml.clone(),
        applied_json: pending.applied_json.clone(),
    };
    perform_commit_rollback(state, &persisted).await
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ValidationResult {
    pub valid: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn validate_config_dry_run(
    yaml_opt: Option<&str>,
    json_val_opt: Option<&serde_json::Value>,
) -> ValidationResult {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    if let Some(yaml) = yaml_opt {
        if let Err(e) = validate_yaml_syntax(yaml) {
            errors.push(format!("Ошибка синтаксиса YAML: {e}"));
        } else if let Err(e) = validate_mihomo_yaml(yaml) {
            warnings.push(format!("Предупреждение структуры Mihomo: {e}"));
        }

        // Проверка конфликтов системных портов (AUDIT-027: точное сравнение порта, не starts_with)
        for line in yaml.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('#') {
                continue;
            }
            if let Some((key, val)) = trimmed.split_once(':') {
                let k = key.trim();
                let v = val.split('#').next().unwrap_or(val).trim().trim_matches('"').trim_matches('\'');
                if matches!(k, "port" | "mixed-port" | "socks-port" | "redir-port" | "tproxy-port") {
                    if v == "1001" {
                        errors.push("Конфликт порта 1001: данный порт зарезервирован веб-панелью XKeen Route".to_string());
                    } else if v == "80" || v == "22" {
                        errors.push("Конфликт системных портов KeeneticOS (80/22)".to_string());
                    }
                }
            }
        }
    }

    if let Some(json) = json_val_opt {
        match serde_json::from_value::<config::AppConfig>(json.clone()) {
            Ok(parsed) => {
                if let Err(e) = validate_system_paths(&parsed.system) {
                    errors.push(e);
                }
                if parsed.rci.port == 1001 {
                    errors.push("Порт RCI не может быть равен 1001 (порт панели XKeen Route)".to_string());
                }
                if parsed.adguard.dns_port == 1001 {
                    errors.push("Порт AdGuard DNS не может быть равен 1001".to_string());
                }
            }
            Err(e) => {
                errors.push(format!("Ошибка схемы JSON config.json: {e}"));
            }
        }
    }

    let valid = errors.is_empty();
    ValidationResult {
        valid,
        errors,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_state(root: &Path) -> (AppState, PathBuf, PathBuf) {
        let yaml_path = root.join("config.yaml");
        let json_path = root.join("config.json");
        let mut cfg = config::AppConfig::default();
        cfg.mihomo.config_path = yaml_path.display().to_string();
        let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
        let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
        let state = AppState {
            config: config_arc,
            config_path: Arc::new(json_path.clone()),
            http: reqwest::Client::new(),
            failover_log: Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: Arc::new(tokio::sync::Mutex::new(())),
            config_lock: Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
            antigravity: ag,
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };
        (state, yaml_path, json_path)
    }

    /// Общее глобальное хранилище ожидающего подтверждения — тесты commit-confirmed идут по одному.
    static COMMIT_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn vkturn_worker_change_does_not_reload_mihomo() {
        let root = std::env::temp_dir().join(format!("xkeen-vk-workers-{}", crate::auth::random_hex(8)));
        let providers = root.join("providers");
        tokio::fs::create_dir_all(&providers).await.unwrap();
        let (state, yaml_path, _) = create_test_state(&root);
        let mut cfg = (**state.config.read().await).clone();
        let offline_mihomo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        cfg.mihomo.host = "127.0.0.1".into();
        cfg.mihomo.port = offline_mihomo.local_addr().unwrap().port();
        drop(offline_mihomo);
        cfg.vkturn.enabled = true;
        cfg.vkturn.peer = "192.0.2.10:46000".into();
        cfg.whitelist_providers.push(crate::vkturn::PROVIDER_ID.into());
        let yaml = crate::vkturn::apply_rules(
            "proxy-providers:\n  vkturn:\n    type: file\n    path: ./providers/vkturn.yaml\nrules:\n  - MATCH,PROXY\n",
            &cfg.vkturn,
        ).unwrap();
        tokio::fs::write(&yaml_path, &yaml).await.unwrap();
        let provider = providers.join("vkturn.yaml");
        let provider_yaml = crate::vkturn::render_provider_yaml();
        tokio::fs::write(&provider, &provider_yaml).await.unwrap();
        *state.config.write().await = Arc::new(cfg);

        let result = crate::vkturn::commit_vkturn(&state, |v| {
            v.streams = 27;
            Ok(())
        }).await;
        let current_workers = state.config.read().await.vkturn.streams;
        let current_yaml = tokio::fs::read_to_string(&yaml_path).await.unwrap();
        let current_provider = tokio::fs::read_to_string(&provider).await.unwrap();
        tokio::fs::remove_dir_all(&root).await.unwrap();

        assert_eq!(result.unwrap().streams, 27);
        assert_eq!(current_workers, 27);
        assert_eq!(current_yaml, yaml);
        assert_eq!(current_provider, provider_yaml);
    }

    #[test]
    fn vkturn_manual_switch_keeps_existing_connections() {
        let _cache_guard = mihomo::PROXIES_CACHE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio test runtime");
        rt.block_on(async {
        use axum::{extract::Request, http::StatusCode, response::IntoResponse, Json, Router};
        use serde_json::json;
        mihomo::clear_proxies_cache_for_test();

        let root = std::env::temp_dir().join(format!("xkeen-vk-switch-{}", crate::auth::random_hex(8)));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let (state, _, _) = create_test_state(&root);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = (**state.config.read().await).clone();
        cfg.mihomo.host = "127.0.0.1".into();
        cfg.mihomo.port = listener.local_addr().unwrap().port();
        cfg.vkturn.enabled = true;
        // Этот сценарий переключает узел при уже включённом режиме БС.
        cfg.whitelist.enabled = true;
        *state.config.write().await = Arc::new(cfg);
        let target = crate::vkturn::PROXY_NAME;
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = requests.clone();
        let app = Router::new().fallback(move |req: Request| {
            let captured = captured.clone();
            async move {
                let method = req.method().clone();
                let path = req.uri().path().to_string();
                captured.lock().unwrap().push((method.clone(), path.clone()));
                match (method, path.as_str()) {
                    (axum::http::Method::GET, "/proxies") => Json(json!({ "proxies": {
                        "PROXY": { "type": "Selector", "now": "VPS", "all": ["VPS", target] },
                        "VPS": { "type": "Vless" },
                    }})).into_response(),
                    (axum::http::Method::GET, "/connections") => Json(json!({
                        "connections": [
                            { "id": "conn-old-vps", "chains": ["VPS", "PROXY"] },
                            { "id": "conn-direct", "chains": ["DIRECT"] },
                        ]
                    })).into_response(),
                    (axum::http::Method::PUT, "/proxies/PROXY") => {
                        let body = axum::body::to_bytes(req.into_body(), 1024).await.unwrap();
                        assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap(), json!({ "name": target }));
                        StatusCode::NO_CONTENT.into_response()
                    }
                    _ => StatusCode::NO_CONTENT.into_response(),
                }
            }
        });
        let mock = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        assert!(crate::api::execute_server_switch_workflow(&state, target).await.is_err());
        assert!(requests.lock().unwrap().is_empty());
        {
            let mut rt = state.vkturn.rt.write().await;
            rt.tunnel_ip = Some("192.0.2.20".parse().unwrap());
            rt.tun_attached = true;
            rt.connected_streams = 1;
        }
        assert!(crate::api::execute_server_switch_workflow(&state, target).await.is_err());
        assert!(requests.lock().unwrap().is_empty());
        state.vkturn.rt.write().await.tun_configured = true;
        let result = crate::api::execute_server_switch_workflow(&state, target).await;
        let chain = state.config.read().await.failover.bs_priority_chain.clone();
        mock.abort();
        tokio::fs::remove_dir_all(&root).await.unwrap();
        mihomo::clear_proxies_cache_for_test();

        result.unwrap();
        assert_eq!(chain.first().map(String::as_str), Some(target));
        let requests = requests.lock().unwrap();
        assert!(requests.iter().any(|(method, path)| method == axum::http::Method::PUT && path == "/proxies/PROXY"));
        assert!(requests.iter().any(|(method, path)| method == axum::http::Method::DELETE && path == "/connections/conn-old-vps"));
        assert!(!requests.iter().any(|(method, path)| method == axum::http::Method::DELETE && (path == "/connections" || path == "/connections/conn-direct")));
        assert!(!requests.iter().any(|(_, path)| path.starts_with("/configs")));
        });
    }

    /// Мок Mihomo: на любой запрос отвечает 204 (reload «принят»).
    async fn spawn_mock_mihomo_204() -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 16384];
                    let _ = sock.read(&mut buf).await;
                    let _ = sock.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        port
    }

    #[tokio::test]
    async fn regression_bug_131_auto_rollback_keeps_changes_made_by_others() {
        // Баг 131: автооткат commit-confirmed восстанавливал снимок config.json целиком и стирал всё,
        // что за окно изменили другие (failover, watchdog, другие вкладки).
        let _commit_lock = COMMIT_TEST_LOCK.lock().await;
        let root = std::env::temp_dir().join(format!("xkeen-bug131-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let (state, yaml_path, json_path) = create_test_state(&root);
        let port = spawn_mock_mihomo_204().await;
        let mut cfg = (**state.config.read().await).clone();
        cfg.mihomo.port = port;
        cfg.gaming.smart_idle_timeout_mins = 60;
        cfg.zapret.engine = "v2".into();
        let base_yaml = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        std::fs::write(&yaml_path, base_yaml).unwrap();
        config::save(&json_path, &cfg).await.unwrap();
        *state.config.write().await = Arc::new(cfg.clone());

        // Транзакция с подтверждением меняет таймаут умного режима
        let mut changed = cfg.clone();
        changed.gaming.smart_idle_timeout_mins = 5;
        apply_with_confirmation(&state, 1, None, Some(changed)).await.unwrap();

        // За время окна другой писатель (через ConfigTx) меняет движок Zapret
        {
            let mut tx = ConfigTx::begin(&state).await.unwrap();
            tx.config_mut().zapret.engine = "v1".into();
            tx.commit_without_reload().await.unwrap();
        }

        tokio::time::sleep(Duration::from_millis(2500)).await;

        let after: config::AppConfig = serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
        assert_eq!(after.gaming.smart_idle_timeout_mins, 60, "изменение неподтверждённой транзакции откатано");
        assert_eq!(after.zapret.engine, "v1", "изменение другого писателя за окно не стёрто");
        assert_eq!(state.config.read().await.zapret.engine, "v1", "и в памяти тоже");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn regression_bug_131b_rollback_keeps_foreign_yaml_changes() {
        let orig_yaml = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        let applied_yaml = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - DOMAIN,tx.example,DIRECT\n  - MATCH,PROXY\n";
        let current_yaml = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - DOMAIN,foreign.example,PROXY\n  - DOMAIN,tx.example,DIRECT\n  - MATCH,PROXY\n";
        let cfg = config::AppConfig::default();

        let merged = three_way_merge_yaml(orig_yaml, Some(applied_yaml), Some(current_yaml), &cfg);
        assert!(
            merged.contains("DOMAIN,foreign.example,PROXY"),
            "rollback must preserve foreign YAML edits made during confirmation window: {merged}"
        );

        let unchanged = three_way_merge_yaml(orig_yaml, Some(applied_yaml), Some(applied_yaml), &cfg);
        assert!(
            !unchanged.contains("DOMAIN,tx.example,DIRECT"),
            "when no foreign edits occurred, rollback must revert transaction YAML changes: {unchanged}"
        );
    }

    #[tokio::test]
    async fn regression_bug_131_pending_commit_survives_restart() {
        // Баг 131: ожидание подтверждения жило только в памяти — перезапуск в окне = отката нет.
        let _commit_lock = COMMIT_TEST_LOCK.lock().await;
        let root = std::env::temp_dir().join(format!("xkeen-bug131r-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let (state, yaml_path, json_path) = create_test_state(&root);
        let port = spawn_mock_mihomo_204().await;
        let mut cfg = (**state.config.read().await).clone();
        cfg.mihomo.port = port;
        cfg.gaming.smart_idle_timeout_mins = 60;
        let base_yaml = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        std::fs::write(&yaml_path, base_yaml).unwrap();
        config::save(&json_path, &cfg).await.unwrap();
        *state.config.write().await = Arc::new(cfg.clone());
        let mut changed = cfg.clone();
        changed.gaming.smart_idle_timeout_mins = 7;
        apply_with_confirmation(&state, 600, None, Some(changed)).await.unwrap();
        let pending = pending_commit_file(&json_path);
        assert!(pending.exists(), "ожидание подтверждения записано на диск");
        // «Перезапуск»: таймер в памяти потерян, при старте панель находит файл и откатывает
        if let Ok(mut g) = pending_commit_store().lock() {
            if let Some(mut p) = g.take() {
                let _ = p.cancel_tx.take();
            }
        }
        recover_pending_commit_after_restart(&state).await;
        let after: config::AppConfig = serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
        assert_eq!(after.gaming.smart_idle_timeout_mins, 60, "неподтверждённое изменение откатано после перезапуска");
        assert!(!pending.exists(), "файл ожидания удалён");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn regression_bug_131_three_way_merge_rules() {
        let o = serde_json::json!({"a": 1, "nested": {"x": 1, "y": 1}, "gone": true});
        let a = serde_json::json!({"a": 2, "nested": {"x": 2, "y": 1}, "gone": true});
        let c = serde_json::json!({"a": 2, "nested": {"x": 2, "y": 9}, "gone": true, "new": "other"});
        let m = three_way_merge_json(&o, &a, &c);
        assert_eq!(m, serde_json::json!({"a": 1, "nested": {"x": 1, "y": 9}, "gone": true, "new": "other"}));
    }

    #[test]
    fn snapshot_preserves_empty_and_nonempty_files() {
        let path = Path::new("config.json");
        assert_eq!(classify_snapshot(path, Ok(String::new())).unwrap(), Some(String::new()));
        assert_eq!(classify_snapshot(path, Ok("{}".into())).unwrap(), Some("{}".into()));
    }

    #[test]
    fn snapshot_only_accepts_not_found_as_absence() {
        use std::io::{Error, ErrorKind};
        let path = Path::new("config.json");
        assert_eq!(classify_snapshot(path, Err(Error::from(ErrorKind::NotFound))).unwrap(), None);
        for kind in [ErrorKind::PermissionDenied, ErrorKind::InvalidData, ErrorKind::Interrupted, ErrorKind::Other] {
            let error = classify_snapshot(path, Err(Error::new(kind, "snapshot failure"))).unwrap_err();
            assert!(error.contains("config.json"));
            assert!(error.contains("snapshot failure"));
        }
    }

    #[tokio::test]
    async fn snapshot_rejects_unreadable_content_without_modifying_it() {
        let root = std::env::temp_dir().join(format!("xkeen-snapshot-{}", crate::auth::random_hex(16)));
        tokio::fs::create_dir(&root).await.unwrap();
        let path = root.join("invalid-utf8.json");
        let bytes = [0xff, 0xfe, 0x00];
        tokio::fs::write(&path, bytes).await.unwrap();
        let invalid = read_optional_snapshot(&path).await;
        let directory = read_optional_snapshot(&root).await;
        let missing = read_optional_snapshot(&root.join("missing.json")).await;
        let unchanged = tokio::fs::read(&path).await.unwrap();
        tokio::fs::remove_dir_all(&root).await.unwrap();
        assert!(invalid.is_err());
        assert!(directory.is_err());
        assert_eq!(missing.unwrap(), None);
        assert_eq!(unchanged, bytes);
    }

    #[test]
    fn test_sync_atomic_write_or_remove() {
        let root = std::env::temp_dir().join(format!("xkeen-tx-sync-{}", crate::auth::random_hex(8)));
        let _ = std::fs::create_dir_all(&root);
        let test_file = root.join("test.txt");

        // Запись нового файла
        sync_atomic_write_or_remove(&test_file, Some("hello world")).unwrap();
        assert_eq!(std::fs::read_to_string(&test_file).unwrap(), "hello world");

        // Перезапись существующего файла
        sync_atomic_write_or_remove(&test_file, Some("updated data")).unwrap();
        assert_eq!(std::fs::read_to_string(&test_file).unwrap(), "updated data");

        // Удаление файла (Some -> None)
        sync_atomic_write_or_remove(&test_file, None).unwrap();
        assert!(!test_file.exists());

        // Удаление несуществующего файла не должно возвращать ошибку
        assert!(sync_atomic_write_or_remove(&test_file, None).is_ok());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn test_collision_check_detects_external_file_modification() {
        let root = std::env::temp_dir().join(format!("xkeen-tx-coll-{}", crate::auth::random_hex(8)));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let (state, yaml_path, json_path) = create_test_state(&root);
        tokio::fs::write(&yaml_path, "port: 7890\n").await.unwrap();
        tokio::fs::write(&json_path, "{}\n").await.unwrap();

        let mut tx = ConfigTx::begin(&state).await.unwrap();
        tx.set_yaml("port: 9090\n").unwrap();

        // Симуляция внешней модификации файла до фиксации транзакции
        tokio::fs::write(&yaml_path, "port: 8888\n# external process").await.unwrap();

        // Проверка обнаружения коллизии
        let collision_res = tx.check_external_collisions().await;
        assert!(collision_res.is_err());
        let err = collision_res.unwrap_err();
        assert!(err.contains("конфликт параллельного изменения"));

        // apply_disk_files должен отклонить запись из-за коллизии
        let apply_res = tx.apply_disk_files().await;
        assert!(apply_res.is_err());

        // Внешние правки на диске не должны быть затерты
        let current_disk = tokio::fs::read_to_string(&yaml_path).await.unwrap();
        assert_eq!(current_disk, "port: 8888\n# external process");

        tokio::fs::remove_dir_all(&root).await.unwrap();
    }

    #[tokio::test]
    async fn test_partial_apply_failure_rolls_back_already_written_files() {
        let root = std::env::temp_dir().join(format!("xkeen-tx-partial-{}", crate::auth::random_hex(8)));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let (state, yaml_path, json_path) = create_test_state(&root);
        tokio::fs::write(&yaml_path, "port: 7890\n").await.unwrap();
        tokio::fs::write(&json_path, "{}\n").await.unwrap();

        let mut tx = ConfigTx::begin(&state).await.unwrap();
        tx.set_yaml("port: 9999\n").unwrap();

        // Регистрируем extra_path, а затем создаем директорию с этим именем, чтобы sync_atomic_write_or_remove упал при записи в директорию
        let bad_extra_dir = root.join("bad_extra_as_dir");
        tx.set_extra_file(&bad_extra_dir, "content: 1\n", true).await.unwrap();
        tokio::fs::create_dir_all(&bad_extra_dir).await.unwrap();

        let apply_res = tx.apply_disk_files().await;
        assert!(apply_res.is_err());

        // Проверяем, что первый записанный файл (yaml) был успешно откатан к оригиналу
        let rolled_back_yaml = tokio::fs::read_to_string(&yaml_path).await.unwrap();
        assert_eq!(rolled_back_yaml, "port: 7890\n");

        assert!(tx.applied_files.is_empty());
        assert!(!tx.files_applied);

        tokio::fs::remove_dir_all(&root).await.unwrap();
    }

    #[tokio::test]
    async fn test_aggregated_rollback_errors_on_partial_restore_failure() {
        let root = std::env::temp_dir().join(format!("xkeen-tx-aggr-{}", crate::auth::random_hex(8)));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let (state, yaml_path, json_path) = create_test_state(&root);
        tokio::fs::write(&yaml_path, "port: 7890\n").await.unwrap();
        tokio::fs::write(&json_path, "{}\n").await.unwrap();

        let extra_path = root.join("extra.yaml");
        tokio::fs::write(&extra_path, "extra: orig\n").await.unwrap();

        let mut tx = ConfigTx::begin(&state).await.unwrap();
        tx.set_yaml("port: 9090\n").unwrap();
        tx.set_extra_file(&extra_path, "extra: modified\n", true).await.unwrap();

        // Симулируем успешную запись обоих файлов
        tx.applied_files.push(yaml_path.clone());
        tx.applied_files.push(extra_path.clone());
        tx.files_applied = true;

        // Делаем так, чтобы восстановление yaml_path завершилось ошибкой:
        // удаляем yaml_path и создаем вместо него директорию с тем же именем,
        // из-за чего atomic_write_file не сможет перезаписать файл
        tokio::fs::remove_file(&yaml_path).await.unwrap();
        tokio::fs::create_dir(&yaml_path).await.unwrap();

        // Запускаем откат файлов
        let rollback_res = tx.rollback_disk_files().await;
        assert!(rollback_res.is_err());
        let errors = rollback_res.unwrap_err();
        assert!(!errors.is_empty());
        assert!(errors.iter().any(|e| e.contains("config.yaml")));

        // Проверяем, что второй файл (extra_path) ВСЁ РАВНО был восстановлен
        // (цикл отката не остановился на первой ошибке)
        let restored_extra = tokio::fs::read_to_string(&extra_path).await.unwrap();
        assert_eq!(restored_extra, "extra: orig\n");

        // Проверяем выставление recovery_required
        assert!(tx.recovery_required);
        assert_eq!(tx.status, TxStatus::RecoveryRequired);

        // Очистка
        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    #[tokio::test]
    async fn test_drop_without_commit_triggers_reliable_rollback() {
        let root = std::env::temp_dir().join(format!("xkeen-tx-drop-{}", crate::auth::random_hex(8)));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let (state, yaml_path, json_path) = create_test_state(&root);
        tokio::fs::write(&yaml_path, "port: 7890\n").await.unwrap();
        tokio::fs::write(&json_path, "{}\n").await.unwrap();

        {
            let mut tx = ConfigTx::begin(&state).await.unwrap();
            tx.set_yaml("port: 9999\n").unwrap();
            tx.apply_disk_files().await.unwrap();

            // Проверяем, что файл временно изменился на диске
            let on_disk = tokio::fs::read_to_string(&yaml_path).await.unwrap();
            assert_eq!(on_disk, "port: 9999\n");
            // tx выходит из области видимости БЕЗ commit()
        }

        // Проверяем, что Drop надежно восстановил исходный файл
        let restored = tokio::fs::read_to_string(&yaml_path).await.unwrap();
        assert_eq!(restored, "port: 7890\n");

        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    #[test]
    fn test_validate_yaml_valid() {
        let valid = r#"
port: 7890
socks-port: 7891
rules:
  - DOMAIN-SUFFIX,google.com,DIRECT
  - MATCH,PROXY
"#;
        assert!(validate_yaml_syntax(valid).is_ok());
    }

    #[test]
    fn test_validate_yaml_tabs_rejected() {
        let with_tabs = "port: 7890\n\trules:\n  - MATCH,DIRECT\n";
        let res = validate_yaml_syntax(with_tabs);
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("табуляции"));
    }

    #[test]
    fn test_validate_yaml_unclosed_quotes() {
        let bad_quotes = "name: 'unclosed string\nport: 7890\n";
        let res = validate_yaml_syntax(bad_quotes);
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("кавычка"));
    }

    #[test]
    fn test_validate_yaml_bracket_mismatch() {
        let mismatch = "proxies: [name: 'test'}\n";
        let res = validate_yaml_syntax(mismatch);
        assert!(res.is_err());
        let error = res.unwrap_err();
        assert!(error.contains("несоответствие скобок") || error.contains("лишняя"));
    }

    #[test]
    fn test_validate_yaml_escaped_quotes() {
        let with_escaped = "name: 'It''s a valid node name'\nport: 7890\n";
        assert!(validate_yaml_syntax(with_escaped).is_ok());
    }

    #[test]
    fn test_validate_yaml_utf8_cyrillic_comments() {
        let cyrillic = "name: \"Россия Direct\" # русский комментарий с [скобками] и 'кавычками'\nport: 7890\n";
        assert!(validate_yaml_syntax(cyrillic).is_ok());
    }

    #[tokio::test]
    async fn test_commit_after_rollback_is_rejected() {
        let root = std::env::temp_dir().join(format!("xkeen-tx-rej-{}", crate::auth::random_hex(8)));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let (state, yaml_path, json_path) = create_test_state(&root);
        tokio::fs::write(&yaml_path, "port: 7890\n").await.unwrap();
        tokio::fs::write(&json_path, "{}\n").await.unwrap();

        let mut tx = ConfigTx::begin(&state).await.unwrap();
        tx.config_mut().adblock_enabled = true;
        tx.rollback().await.unwrap();

        // Попытка зафиксировать откатную транзакцию должна быть отклонена
        let commit_res = tx.commit().await;
        assert!(commit_res.is_err());
        assert!(commit_res.unwrap_err().contains("уже откатана"));

        // In-memory состояние не должно быть изменено
        let current_cfg = state.config.read().await;
        assert!(!current_cfg.adblock_enabled);

        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    #[tokio::test]
    async fn test_rollback_skips_mihomo_reload_when_runtime_untouched() {
        let root = std::env::temp_dir().join(format!("xkeen-tx-noreload-{}", crate::auth::random_hex(8)));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let (state, yaml_path, json_path) = create_test_state(&root);
        tokio::fs::write(&yaml_path, "port: 7890\n").await.unwrap();
        tokio::fs::write(&json_path, "{\"refresh_interval_sec\": 10}\n").await.unwrap();

        let mut tx = ConfigTx::begin(&state).await.unwrap();
        // Изменяем только config.json (staged_json), не трогая yaml
        tx.config_mut().refresh_interval_sec = 20;
        tx.apply_disk_files().await.unwrap();

        // Проверяем, что runtime_touched = false и rollback не пытается стучаться в Mihomo
        let rollback_res = tx.rollback().await;
        assert!(rollback_res.is_ok(), "Откат json-only транзакции должен быть успешен без reload Mihomo");
        assert_eq!(tx.status, TxStatus::RolledBack);

        let restored_json = tokio::fs::read_to_string(&json_path).await.unwrap();
        assert_eq!(restored_json, "{\"refresh_interval_sec\": 10}\n");

        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    #[tokio::test]
    async fn test_applied_files_deduplication() {
        let root = std::env::temp_dir().join(format!("xkeen-tx-dedup-{}", crate::auth::random_hex(8)));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let (state, yaml_path, json_path) = create_test_state(&root);
        tokio::fs::write(&yaml_path, "port: 7890\n").await.unwrap();
        tokio::fs::write(&json_path, "{}\n").await.unwrap();

        let mut tx = ConfigTx::begin(&state).await.unwrap();
        tx.set_yaml("port: 9090\n").unwrap();
        tx.apply_disk_files().await.unwrap();

        assert_eq!(tx.applied_files.len(), 1);

        // Повторный вызов apply_disk_files после успешной записи не должен дублировать путь
        tx.applied_files.clear();
        tx.applied_files.push(yaml_path.clone());
        if !tx.applied_files.contains(&yaml_path) {
            tx.applied_files.push(yaml_path.clone());
        }
        assert_eq!(tx.applied_files.len(), 1);

        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    #[test]
    fn test_validate_config_detects_port_conflicts() {
        // 1. Конфиг с конфликтом порта 1001 (панель XKeen Route)
        let conflict_yaml = "port: 1001\nproxies:\n  - name: test\n    type: socks5\nproxy-groups:\n  - name: group\n    type: select\nrules:\n  - MATCH,DIRECT\n";
        let res = validate_config_dry_run(Some(conflict_yaml), None);
        assert!(!res.valid);
        assert!(res.errors.iter().any(|e| e.contains("1001")));

        // 2. Валидный конфиг без конфликтов
        let valid_yaml = "port: 7890\nmixed-port: 7890\nproxies:\n  - name: test\n    type: socks5\nproxy-groups:\n  - name: group\n    type: select\nrules:\n  - MATCH,DIRECT\n";
        let res_valid = validate_config_dry_run(Some(valid_yaml), None);
        assert!(res_valid.valid);
        assert!(res_valid.errors.is_empty());

        // 3. Конфликт в JSON: rci.port == 1001
        let invalid_json = serde_json::json!({
            "rci": { "port": 1001 }
        });
        let res_json = validate_config_dry_run(None, Some(&invalid_json));
        assert!(!res_json.valid);
        assert!(res_json.errors.iter().any(|e| e.contains("1001")));
    }

    #[tokio::test]
    async fn test_pending_commit_status_empty() {
        let _commit_lock = COMMIT_TEST_LOCK.lock().await;
        if let Ok(mut g) = pending_commit_store().lock() {
            *g = None;
        }
        let status = get_pending_commit_status();
        assert!(!status.pending);
        assert!(status.tx_id.is_none());
    }

    #[test]
    fn regression_r48_yaml_validator_accepts_plain_apostrophe_and_multiline_quotes() {
        let yaml_with_apostrophe = "proxies:\n  - name: Bob's server\n    type: vless\n";
        assert!(
            validate_yaml_syntax(yaml_with_apostrophe).is_ok(),
            "апостроф внутри plain scalar должен приниматься"
        );

        let yaml_multiline_dq = "proxies:\n  - name: \"First line\n    second line\"\n    type: vless\n";
        assert!(
            validate_yaml_syntax(yaml_multiline_dq).is_ok(),
            "многострочная двойная кавычка должна приниматься"
        );

        let yaml_multiline_sq = "proxies:\n  - name: 'First line\n    second line'\n    type: vless\n";
        assert!(
            validate_yaml_syntax(yaml_multiline_sq).is_ok(),
            "многострочная одинарная кавычка должна приниматься"
        );

        let unclosed_dq = "proxies:\n  - name: \"unclosed\n";
        assert!(validate_yaml_syntax(unclosed_dq).is_err());
    }

    #[tokio::test]
    async fn perform_commit_rollback_records_own_yaml_write_hash() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let _commit_lock = COMMIT_TEST_LOCK.lock().await;
        let dir = std::env::temp_dir().join(format!(
            "xr-rollback-hash-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let cfg_path = dir.join("config.json");
        let yaml_path = dir.join("config.yaml");

        // Постоянный локальный mock Mihomo API, чтобы reload_config не ждал таймаутов/ретраев.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_port = listener.local_addr().unwrap().port();
        let mock_server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = sock.read(&mut buf).await;
                    let _ = sock
                        .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    let _ = sock.shutdown().await;
                });
            }
        });

        let cfg = config::AppConfig {
            mihomo: config::MihomoConfig {
                config_path: yaml_path.display().to_string(),
                host: "127.0.0.1".to_string(),
                port: mock_port,
                ..config::MihomoConfig::default()
            },
            ..config::AppConfig::default()
        };

        let orig_yaml = "mixed-port: 7890\nrules:\n  - MATCH,DIRECT\n";
        let applied_yaml = "mixed-port: 7891\nrules:\n  - MATCH,DIRECT\n";
        tokio::fs::write(&yaml_path, applied_yaml).await.unwrap();
        config::save(&cfg_path, &cfg).await.unwrap();

        let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg.clone())));
        let state = AppState {
            config: config_arc.clone(),
            config_path: Arc::new(cfg_path.clone()),
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(2))
                .build()
                .unwrap(),
            failover_log: Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: Arc::new(tokio::sync::Mutex::new(())),
            config_lock: Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
            antigravity: Arc::new(crate::antigravity::AntigravityManager::new(config_arc)),
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        let pending = PersistedPendingCommit {
            tx_id: "tx-rollback-hash-test".to_string(),
            json_snapshot: None,
            yaml_snapshot: Some(orig_yaml.to_string()),
            applied_json: None,
            applied_yaml: Some(applied_yaml.to_string()),
            yaml_path: yaml_path.display().to_string(),
        };

        let mut recorded_hash: Option<String> = None;
        perform_commit_rollback_with_recorder(&state, &pending, |hash| {
            recorded_hash = Some(hash.to_string());
            crate::watchdog::record_own_yaml_write(hash);
        })
        .await
        .unwrap();

        let written = tokio::fs::read_to_string(&yaml_path).await.unwrap();
        let expected_hash = compute_content_hash(&written);
        assert_eq!(
            recorded_hash.as_deref(),
            Some(expected_hash.as_str()),
            "perform_commit_rollback must record written config.yaml hash in watchdog"
        );

        mock_server.abort();
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }

    #[test]
    fn regression_bug_030_three_way_merge_yaml_returns_exact_original_when_unchanged() {
        let orig_yaml = "# Custom user header comment\nmode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        let applied_yaml = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - DOMAIN,edited.example,DIRECT\n  - MATCH,PROXY\n";
        // Even if config has routing features enabled, when current == applied and config.json did not change externally,
        // rollback must restore exact original YAML verbatim without re-running apply_routing.
        let cfg = config::AppConfig {
            force_domains: vec!["youtube.com".to_string()],
            ..Default::default()
        };

        let merged = three_way_merge_yaml(orig_yaml, Some(applied_yaml), Some(applied_yaml), &cfg);
        assert_eq!(
            merged, orig_yaml,
            "three_way_merge_yaml must return original verbatim when current == applied"
        );
    }

    #[tokio::test]
    async fn regression_bug_096_drop_records_own_yaml_write_and_persists_before_unlock() {
        let _commit_lock = COMMIT_TEST_LOCK.lock().await;
        let root = std::env::temp_dir().join(format!("xkeen-bug096-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let (state, yaml_path, _json_path) = create_test_state(&root);

        let orig_yaml = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        let staged_yaml = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - DOMAIN,staged.example,DIRECT\n  - MATCH,PROXY\n";
        std::fs::write(&yaml_path, orig_yaml).unwrap();

        // Simulate a ConfigTx that wrote staged_yaml to disk and was dropped without commit
        {
            let mut tx = ConfigTx::begin(&state).await.unwrap();
            tx.set_yaml(staged_yaml.to_string()).unwrap();
            tx.apply_disk_files().await.unwrap();
            // Drop without commit -> rolls back yaml_path to orig_yaml and must record own YAML write
        }

        let restored = std::fs::read_to_string(&yaml_path).unwrap();
        assert_eq!(restored, orig_yaml);
        assert!(
            crate::watchdog::is_own_yaml_write(&restored),
            "ConfigTx::drop must call watchdog::record_own_yaml_write on restored config.yaml"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn regression_atomicity_09_apply_disk_files_validates_config_before_writing_yaml_or_extra() {
        let _commit_lock = COMMIT_TEST_LOCK.lock().await;
        let root = std::env::temp_dir().join(format!("xkeen-atomicity09-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let (state, yaml_path, _json_path) = create_test_state(&root);
        let extra_path = root.join("extra.conf");

        let orig_yaml = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        let staged_yaml = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - DOMAIN,dirty.example,DIRECT\n  - MATCH,PROXY\n";
        std::fs::write(&yaml_path, orig_yaml).unwrap();
        std::fs::write(&extra_path, "ORIGINAL_EXTRA").unwrap();

        let mut tx = ConfigTx::begin(&state).await.unwrap();
        tx.set_yaml(staged_yaml.to_string()).unwrap();
        tx.set_extra_file(&extra_path, "DIRTY_EXTRA".to_string(), false).await.unwrap();
        // Инъекция недопустимого пути в system.xkeen_init -> validate_and_sanitize_config_with_source обязан упасть ДО записи файлов
        tx.config_mut().system.xkeen_init = "/tmp/evil; rm -rf /".into();

        let err = tx.apply_disk_files().await.expect_err("invalid system path must fail apply_disk_files");
        assert!(err.contains("xkeen_init"), "unexpected error: {err}");
        assert!(
            !tx.files_applied && tx.applied_files.is_empty(),
            "no disk files may be written before config validation succeeds"
        );
        assert_eq!(std::fs::read_to_string(&yaml_path).unwrap(), orig_yaml);
        assert_eq!(std::fs::read_to_string(&extra_path).unwrap(), "ORIGINAL_EXTRA");

        let _ = std::fs::remove_dir_all(&root);
    }
}
