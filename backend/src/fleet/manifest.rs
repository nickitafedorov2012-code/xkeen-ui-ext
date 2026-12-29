//! Схема и криптографическая проверка подписанных манифестов Fleet (Ed25519 / ring 0.17).
//!
//! Инвариант INV-2:
//! - Конверт `xkeen-fleet-envelope/1` с подписью Ed25519 над `"xkeen-fleet-v1\n" || payload_bytes`.
//! - Строгий рост `manifest_version`, проверка `min_agent_version` через `updater::version_tuple`,
//!   проверка `expires_at` при правдоподобных системных часах, строгий `deny_unknown_fields`.

use base64::Engine;
use ring::signature;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const ENVELOPE_FORMAT: &str = "xkeen-fleet-envelope/1";
pub const SIGNATURE_DOMAIN_PREFIX: &[u8] = b"xkeen-fleet-v1\n";
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
pub const MAX_SUBSCRIPTION_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_BINARY_BYTES: u64 = 40 * 1024 * 1024;
/// Минимально правдоподобная системная дата (2025-12-01 UTC).
/// Если системные часы роутера сброшены (например 1970-01-01 после отключения света),
/// проверка `expires_at` пропускается, а подпись и монотонность остаются обязательными.
pub const BUILD_EPOCH_SECS: u64 = 1_764_547_200;

/// Вшитые публичные ключи сборки (`key_id=base64,key_id2=base64`).
const EMBEDDED_PUBKEYS_ENV: Option<&str> = option_env!("XKEEN_FLEET_PUBKEYS");

/// Внешний подписанный конверт манифеста.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FleetEnvelope {
    pub format: String,
    pub key_id: String,
    pub payload: String,
    pub sig: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PollPolicy {
    pub min_minutes: u32,
    pub max_minutes: u32,
}

impl Default for PollPolicy {
    fn default() -> Self {
        Self {
            min_minutes: 15,
            max_minutes: 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FleetMihomoSub {
    pub id: String,
    pub urls: Vec<String>,
    #[serde(default)]
    pub send_hwid: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct FleetVkTurnParams {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub links: Option<Vec<String>>,
    #[serde(default)]
    pub streams: Option<u8>,
    #[serde(default)]
    pub turn_transport: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct FleetVkTurnProfile {
    #[serde(default)]
    pub subscriptions: Vec<String>,
    #[serde(default)]
    pub profile: Option<FleetVkTurnParams>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct FleetFailoverPolicy {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub check_interval_sec: Option<u64>,
    #[serde(default)]
    pub whitelist_fallback: Option<bool>,
    #[serde(default)]
    pub preferred_servers: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct FleetRoutingPolicy {
    #[serde(default)]
    pub whitelist_domains_add: Vec<String>,
    #[serde(default)]
    pub whitelist_domains_remove: Vec<String>,
    #[serde(default)]
    pub preset: Option<String>,
}

/// Фиксированный типизированный профиль настроек (произвольные JSON-патчи запрещены).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct FleetProfile {
    #[serde(default)]
    pub mihomo_subscriptions: Vec<FleetMihomoSub>,
    #[serde(default)]
    pub vkturn: Option<FleetVkTurnProfile>,
    #[serde(default)]
    pub failover: Option<FleetFailoverPolicy>,
    #[serde(default)]
    pub routing: Option<FleetRoutingPolicy>,
    #[serde(default)]
    pub support_phone: Option<String>,
    #[serde(default)]
    pub support_message: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ClientStatus {
    #[default]
    Active,
    PausedUnpaid,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ClientOverride {
    #[serde(default)]
    pub status: ClientStatus,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub overrides: Option<FleetProfile>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BinaryComponent {
    XkeenRoute,
    CsqttClient,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BinaryEntry {
    pub component: BinaryComponent,
    pub version: String,
    #[serde(default)]
    pub core_tag: Option<String>,
    pub arch: String,
    pub variant: String,
    pub size: u64,
    pub sha256: String,
    pub urls: Vec<String>,
}

/// Полезная нагрузка подписанного манифеста.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FleetManifest {
    pub schema: u32,
    pub fleet_id: String,
    pub manifest_version: u64,
    pub issued_at: u64,
    pub expires_at: u64,
    pub min_agent_version: String,
    #[serde(default)]
    pub poll: PollPolicy,
    #[serde(default)]
    pub mirrors: Vec<String>,
    /// Опциональный обновлённый набор доверенных ключей (плавная ротация через подписанный манифест).
    #[serde(default)]
    pub trusted_keys: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub defaults: FleetProfile,
    #[serde(default)]
    pub clients: BTreeMap<String, ClientOverride>,
    #[serde(default)]
    pub binaries: Vec<BinaryEntry>,
}

/// Результат успешной проверки и разбора манифеста.
#[derive(Debug, Clone)]
pub struct VerifiedManifest {
    pub key_id: String,
    pub payload_sha256: String,
    pub manifest: FleetManifest,
}

/// Эффективный профиль для конкретного `client_id` после слияния `defaults` + `clients[client_id]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveClientProfile {
    pub status: ClientStatus,
    pub message: Option<String>,
    pub profile: FleetProfile,
}

impl FleetManifest {
    /// Вычисляет эффективный профиль для `client_id`. Неизвестный `client_id` получает `defaults` и `Active`.
    pub fn resolve_for_client(&self, client_id: &str) -> EffectiveClientProfile {
        let mut profile = self.defaults.clone();
        let Some(ov) = self.clients.get(client_id) else {
            return EffectiveClientProfile {
                status: ClientStatus::Active,
                message: self.defaults.support_message.clone(),
                profile,
            };
        };

        if let Some(ref cp) = ov.overrides {
            if !cp.mihomo_subscriptions.is_empty() {
                profile.mihomo_subscriptions = cp.mihomo_subscriptions.clone();
            }
            if cp.vkturn.is_some() {
                profile.vkturn = cp.vkturn.clone();
            }
            if cp.failover.is_some() {
                profile.failover = cp.failover.clone();
            }
            if cp.routing.is_some() {
                profile.routing = cp.routing.clone();
            }
            if cp.support_phone.is_some() {
                profile.support_phone = cp.support_phone.clone();
            }
            if cp.support_message.is_some() {
                profile.support_message = cp.support_message.clone();
            }
        }

        EffectiveClientProfile {
            status: ov.status,
            message: ov.message.clone().or_else(|| profile.support_message.clone()),
            profile,
        }
    }
}

/// Типизированная ошибка проверки подписанного манифеста Fleet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestVerifyError {
    /// Версия манифеста точно совпадает с уже применённой (`manifest_version == last_version`).
    AlreadyCurrent(u64),
    /// Попытка отката на устаревшую версию (`manifest_version < last_version` или `0`).
    Replay { version: u64, current: u64 },
    /// Любая криптографическая, структурная или политическая ошибка.
    Invalid(String),
}

impl std::fmt::Display for ManifestVerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyCurrent(v) => write!(
                f,
                "Replay-защита: manifest_version={v} не больше текущей версии {v}"
            ),
            Self::Replay { version, current } => write!(
                f,
                "Replay-защита: manifest_version={version} не больше текущей версии {current}"
            ),
            Self::Invalid(msg) => f.write_str(msg),
        }
    }
}

/// Валидирует карту доверенных публичных ключей Ed25519 (для ротации `trusted_keys`).
pub fn validate_trusted_keys_map(keys: &BTreeMap<String, String>) -> Result<(), String> {
    if keys.is_empty() {
        return Err("Поле trusted_keys не может быть пустым".into());
    }
    let b64 = base64::engine::general_purpose::STANDARD;
    for (raw_id, raw_b64) in keys {
        let id = raw_id.trim();
        if id.is_empty() || id != raw_id {
            return Err(format!("Некорректный key_id в trusted_keys: '{raw_id}'"));
        }
        let decoded = b64
            .decode(raw_b64.trim())
            .map_err(|e| format!("Некорректный base64 ключа '{id}' в trusted_keys: {e}"))?;
        if decoded.len() != 32 {
            return Err(format!(
                "Некорректная длина ключа '{id}' в trusted_keys ({}, ожидалось 32)",
                decoded.len()
            ));
        }
    }
    Ok(())
}

fn validate_fleet_subscription_url(url: &str) -> Result<(), String> {
    let parsed = crate::safe_http::validate_public_url(url)?;
    if parsed.scheme() != "https" {
        return Err(format!("URL подписки должен использовать https:// ({url})"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Учётные данные в URL подписки запрещены".into());
    }
    Ok(())
}

fn validate_profile_subscription_urls(profile: &FleetProfile) -> Result<(), String> {
    for sub in &profile.mihomo_subscriptions {
        for u in &sub.urls {
            let trimmed = u.trim();
            if trimmed.is_empty() {
                continue;
            }
            validate_fleet_subscription_url(trimmed).map_err(|e| {
                format!("Недопустимый URL подписки Mihomo '{}' ({trimmed}): {e}", sub.id)
            })?;
        }
    }
    if let Some(ref vk) = profile.vkturn {
        for u in &vk.subscriptions {
            let trimmed = u.trim();
            if trimmed.is_empty() {
                continue;
            }
            validate_fleet_subscription_url(trimmed)
                .map_err(|e| format!("Недопустимый URL подписки VK-туннеля ({trimmed}): {e}"))?;
        }
    }
    Ok(())
}

/// Объединяет вшитые ключи (`XKEEN_FLEET_PUBKEYS`) и доверенные ключи из `cfg.fleet.trusted_keys`.
/// Вшитые ключи сборки имеют приоритет и не могут быть перезаписаны через `cfg.fleet.trusted_keys` с тем же `key_id`.
pub fn merged_trusted_keys(cfg_keys: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut keys = BTreeMap::new();
    if let Some(raw) = EMBEDDED_PUBKEYS_ENV {
        for pair in raw.split(',') {
            if let Some((id, b64)) = pair.trim().split_once('=') {
                let id = id.trim();
                let b64 = b64.trim();
                if !id.is_empty() && !b64.is_empty() {
                    keys.insert(id.to_string(), b64.to_string());
                }
            }
        }
    }
    for (k, v) in cfg_keys {
        let k = k.trim();
        let v = v.trim();
        if !k.is_empty() && !v.is_empty() {
            keys.entry(k.to_string()).or_insert_with(|| v.to_string());
        }
    }
    keys
}

/// Проверяет, что текущая версия агента не ниже `min_agent_version`.
pub fn agent_meets_min_version(current_version: &str, min_agent_version: &str) -> bool {
    let min_v = min_agent_version.trim();
    if min_v.is_empty() {
        return true;
    }
    let cur_t = crate::updater::version_tuple(current_version);
    let min_t = crate::updater::version_tuple(min_v);
    cur_t >= min_t
}

/// Полная криптографическая и структурная проверка конверта манифеста (с типизированной ошибкой).
pub fn verify_and_parse_manifest_typed(
    raw_bytes: &[u8],
    cfg_trusted_keys: &BTreeMap<String, String>,
    last_version: u64,
    last_issued_at: u64,
    now_epoch: u64,
    current_agent_version: &str,
) -> Result<VerifiedManifest, ManifestVerifyError> {
    if raw_bytes.len() > MAX_MANIFEST_BYTES {
        return Err(ManifestVerifyError::Invalid(format!(
            "Размер манифеста ({} байт) превышает лимит {} байт",
            raw_bytes.len(),
            MAX_MANIFEST_BYTES
        )));
    }

    let envelope: FleetEnvelope = serde_json::from_slice(raw_bytes)
        .map_err(|e| ManifestVerifyError::Invalid(format!("Некорректный JSON конверта манифеста: {e}")))?;

    if envelope.format != ENVELOPE_FORMAT {
        return Err(ManifestVerifyError::Invalid(format!(
            "Неподдерживаемый формат конверта: {} (ожидался {ENVELOPE_FORMAT})",
            envelope.format
        )));
    }

    let keys = merged_trusted_keys(cfg_trusted_keys);
    let pubkey_b64 = keys
        .get(&envelope.key_id)
        .ok_or_else(|| ManifestVerifyError::Invalid(format!("Неизвестный key_id подписи: {}", envelope.key_id)))?;

    let b64 = base64::engine::general_purpose::STANDARD;
    let pubkey_bytes = b64
        .decode(pubkey_b64.trim())
        .map_err(|e| ManifestVerifyError::Invalid(format!("Некорректный base64 публичного ключа {}: {e}", envelope.key_id)))?;
    if pubkey_bytes.len() != 32 {
        return Err(ManifestVerifyError::Invalid(format!(
            "Некорректная длина публичного ключа Ed25519 ({}, ожидалось 32)",
            pubkey_bytes.len()
        )));
    }

    let payload_bytes = b64
        .decode(envelope.payload.trim())
        .map_err(|e| ManifestVerifyError::Invalid(format!("Некорректный base64 payload: {e}")))?;
    if payload_bytes.len() > MAX_MANIFEST_BYTES {
        return Err(ManifestVerifyError::Invalid(format!(
            "Размер декодированного payload ({} байт) превышает лимит {MAX_MANIFEST_BYTES} байт",
            payload_bytes.len()
        )));
    }

    let sig_bytes = b64
        .decode(envelope.sig.trim())
        .map_err(|e| ManifestVerifyError::Invalid(format!("Некорректный base64 подписи: {e}")))?;
    if sig_bytes.len() != 64 {
        return Err(ManifestVerifyError::Invalid(format!(
            "Некорректная длина Ed25519 подписи ({}, ожидалось 64)",
            sig_bytes.len()
        )));
    }

    let mut signed_msg = Vec::with_capacity(SIGNATURE_DOMAIN_PREFIX.len() + payload_bytes.len());
    signed_msg.extend_from_slice(SIGNATURE_DOMAIN_PREFIX);
    signed_msg.extend_from_slice(&payload_bytes);

    let public_key = signature::UnparsedPublicKey::new(&signature::ED25519, &pubkey_bytes);
    public_key
        .verify(&signed_msg, &sig_bytes)
        .map_err(|_| ManifestVerifyError::Invalid("Недействительная Ed25519-подпись манифеста".to_string()))?;

    let payload_sha256 = hex::encode(Sha256::digest(&payload_bytes));

    let manifest: FleetManifest = serde_json::from_slice(&payload_bytes)
        .map_err(|e| ManifestVerifyError::Invalid(format!("Ошибка разбора payload манифеста: {e}")))?;

    if manifest.schema != MANIFEST_SCHEMA_VERSION {
        return Err(ManifestVerifyError::Invalid(format!(
            "Неподдерживаемая версия схемы манифеста: {} (ожидалась {MANIFEST_SCHEMA_VERSION})",
            manifest.schema
        )));
    }
    if manifest.fleet_id.trim().is_empty() {
        return Err(ManifestVerifyError::Invalid("Поле fleet_id не может быть пустым".into()));
    }

    // Проверка expires_at выполняется ДО replay-проверки (если системные часы правдоподобны),
    // чтобы просроченный манифест на зеркале не принимался за актуальный AlreadyCurrent.
    let clock_plausible = now_epoch >= BUILD_EPOCH_SECS && now_epoch >= last_issued_at;
    if clock_plausible && manifest.expires_at > 0 && now_epoch > manifest.expires_at {
        return Err(ManifestVerifyError::Invalid(format!(
            "Срок действия манифеста истёк (expires_at={}, now={})",
            manifest.expires_at, now_epoch
        )));
    }

    if manifest.manifest_version <= last_version {
        if last_version > 0 && manifest.manifest_version == last_version {
            return Err(ManifestVerifyError::AlreadyCurrent(last_version));
        }
        return Err(ManifestVerifyError::Replay {
            version: manifest.manifest_version,
            current: last_version,
        });
    }
    if !agent_meets_min_version(current_agent_version, &manifest.min_agent_version) {
        return Err(ManifestVerifyError::Invalid(format!(
            "Требуется версия агента >= {}, текущая: {}",
            manifest.min_agent_version, current_agent_version
        )));
    }

    if manifest.poll.min_minutes == 0 || manifest.poll.min_minutes > manifest.poll.max_minutes {
        return Err(ManifestVerifyError::Invalid(
            "Некорректный интервал опроса poll.min_minutes / poll.max_minutes".into(),
        ));
    }

    if let Some(ref new_keys) = manifest.trusted_keys {
        validate_trusted_keys_map(new_keys).map_err(ManifestVerifyError::Invalid)?;
    }

    for mirror in &manifest.mirrors {
        crate::ru_cloud::validate_ru_cloud_https_url(mirror)
            .map_err(|e| ManifestVerifyError::Invalid(format!("Недопустимое зеркало в манифесте ({mirror}): {e}")))?;
    }

    validate_profile_subscription_urls(&manifest.defaults).map_err(ManifestVerifyError::Invalid)?;
    for (cid, ov) in &manifest.clients {
        if let Some(ref cp) = ov.overrides {
            validate_profile_subscription_urls(cp).map_err(|e| {
                ManifestVerifyError::Invalid(format!("Недопустимый URL в overrides клиента '{cid}': {e}"))
            })?;
        }
    }

    for bin in &manifest.binaries {
        if !matches!(bin.arch.as_str(), "aarch64" | "mipsel") {
            return Err(ManifestVerifyError::Invalid(format!(
                "Недопустимая архитектура бинарника: {}",
                bin.arch
            )));
        }
        if !matches!(bin.variant.as_str(), "full" | "lite") {
            return Err(ManifestVerifyError::Invalid(format!(
                "Недопустимый вариант бинарника: {}",
                bin.variant
            )));
        }
        if bin.size == 0 || bin.size > MAX_BINARY_BYTES {
            return Err(ManifestVerifyError::Invalid(format!(
                "Недопустимый размер бинарника {}: {} байт",
                bin.version, bin.size
            )));
        }
        if bin.sha256.len() != 64 || !bin.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(ManifestVerifyError::Invalid(format!(
                "Некорректный sha256 бинарника {}",
                bin.version
            )));
        }
        if bin.urls.is_empty() {
            return Err(ManifestVerifyError::Invalid(format!(
                "У бинарника {} не указаны URL",
                bin.version
            )));
        }
        for u in &bin.urls {
            crate::ru_cloud::validate_ru_cloud_https_url(u).map_err(|e| {
                ManifestVerifyError::Invalid(format!("Недопустимый URL бинарника ({u}): {e}"))
            })?;
        }
    }

    Ok(VerifiedManifest {
        key_id: envelope.key_id,
        payload_sha256,
        manifest,
    })
}

/// Полная криптографическая и структурная проверка конверта манифеста.
pub fn verify_and_parse_manifest(
    raw_bytes: &[u8],
    cfg_trusted_keys: &BTreeMap<String, String>,
    last_version: u64,
    last_issued_at: u64,
    now_epoch: u64,
    current_agent_version: &str,
) -> Result<VerifiedManifest, String> {
    verify_and_parse_manifest_typed(
        raw_bytes,
        cfg_trusted_keys,
        last_version,
        last_issued_at,
        now_epoch,
        current_agent_version,
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn sign_payload(kp: &Ed25519KeyPair, key_id: &str, payload: &[u8]) -> Vec<u8> {
        let b64 = base64::engine::general_purpose::STANDARD;
        let mut msg = Vec::with_capacity(SIGNATURE_DOMAIN_PREFIX.len() + payload.len());
        msg.extend_from_slice(SIGNATURE_DOMAIN_PREFIX);
        msg.extend_from_slice(payload);
        let sig = kp.sign(&msg);
        let env = FleetEnvelope {
            format: ENVELOPE_FORMAT.into(),
            key_id: key_id.into(),
            payload: b64.encode(payload),
            sig: b64.encode(sig.as_ref()),
        };
        serde_json::to_vec(&env).unwrap()
    }

    fn sample_payload(version: u64, min_agent: &str, expires_at: u64) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "schema": 1,
            "fleet_id": "test-fleet",
            "manifest_version": version,
            "issued_at": 1_765_000_000u64,
            "expires_at": expires_at,
            "min_agent_version": min_agent,
            "poll": { "min_minutes": 15, "max_minutes": 30 },
            "mirrors": ["https://disk.yandex.ru/d/AbCdEf123/manifest.json"],
            "defaults": {
                "support_phone": "+7 (901) 800-52-90",
                "mihomo_subscriptions": [
                    { "id": "main_sub", "urls": ["https://disk.yandex.ru/i/xXnBLHAuIfFpSA"], "send_hwid": false }
                ]
            },
            "clients": {
                "client-1": {
                    "status": "paused_unpaid",
                    "message": "Оплатите продление доступа"
                }
            },
            "binaries": []
        }))
        .unwrap()
    }

    #[test]
    fn test_verify_golden_vector_and_tamper_checks() {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pub_b64 = base64::engine::general_purpose::STANDARD.encode(kp.public_key().as_ref());

        let mut keys = BTreeMap::new();
        keys.insert("k1".into(), pub_b64);

        let payload = sample_payload(2, "1.18.1-beta.3", 1_900_000_000);
        let env_bytes = sign_payload(&kp, "k1", &payload);

        let verified = verify_and_parse_manifest(
            &env_bytes,
            &keys,
            1,
            1_764_900_000,
            1_765_500_000,
            "v1.18.1-beta.4",
        )
        .unwrap();
        assert_eq!(verified.manifest.manifest_version, 2);

        // Tamper 1 byte in payload
        let mut tampered_env: FleetEnvelope = serde_json::from_slice(&env_bytes).unwrap();
        let mut tampered_payload = payload.clone();
        tampered_payload[10] ^= 0x01;
        tampered_env.payload = base64::engine::general_purpose::STANDARD.encode(&tampered_payload);
        let tampered_bytes = serde_json::to_vec(&tampered_env).unwrap();
        assert!(verify_and_parse_manifest(
            &tampered_bytes,
            &keys,
            1,
            1_764_900_000,
            1_765_500_000,
            "v1.18.1-beta.4",
        )
        .is_err());

        // Unknown key
        let wrong_keys = BTreeMap::new();
        assert!(verify_and_parse_manifest(
            &env_bytes,
            &wrong_keys,
            1,
            1_764_900_000,
            1_765_500_000,
            "v1.18.1-beta.4",
        )
        .is_err());

        // Replay protection (version <= last_version)
        assert!(verify_and_parse_manifest(
            &env_bytes,
            &keys,
            2,
            1_764_900_000,
            1_765_500_000,
            "v1.18.1-beta.4",
        )
        .is_err());

        // Oversized manifest > 256 KB
        let huge = vec![b' '; MAX_MANIFEST_BYTES + 1];
        assert!(verify_and_parse_manifest(&huge, &keys, 0, 0, 1_765_500_000, "v1.18.1-beta.4").is_err());
    }

    #[test]
    fn test_unknown_schema_and_deny_unknown_fields() {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let mut keys = BTreeMap::new();
        keys.insert(
            "k1".into(),
            base64::engine::general_purpose::STANDARD.encode(kp.public_key().as_ref()),
        );

        let bad_schema = serde_json::to_vec(&serde_json::json!({
            "schema": 99,
            "fleet_id": "f",
            "manifest_version": 2,
            "issued_at": 1_765_000_000u64,
            "expires_at": 1_900_000_000u64,
            "min_agent_version": "1.18.1-beta.3",
            "defaults": {}
        }))
        .unwrap();
        let env = sign_payload(&kp, "k1", &bad_schema);
        assert!(verify_and_parse_manifest(&env, &keys, 1, 0, 1_765_500_000, "v1.18.1-beta.4").is_err());

        let unknown_field = serde_json::to_vec(&serde_json::json!({
            "schema": 1,
            "fleet_id": "f",
            "manifest_version": 2,
            "issued_at": 1_765_000_000u64,
            "expires_at": 1_900_000_000u64,
            "min_agent_version": "1.18.1-beta.3",
            "defaults": { "evil_patch": true }
        }))
        .unwrap();
        let env2 = sign_payload(&kp, "k1", &unknown_field);
        assert!(verify_and_parse_manifest(&env2, &keys, 1, 0, 1_765_500_000, "v1.18.1-beta.4").is_err());
    }

    #[test]
    fn test_min_agent_version_and_clock_reset_behavior() {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let mut keys = BTreeMap::new();
        keys.insert(
            "k1".into(),
            base64::engine::general_purpose::STANDARD.encode(kp.public_key().as_ref()),
        );

        // min_agent_version > current (pre-release & 4-part)
        let p_beta = sample_payload(2, "1.18.1-beta.4", 1_900_000_000);
        let env_beta = sign_payload(&kp, "k1", &p_beta);
        assert!(verify_and_parse_manifest(&env_beta, &keys, 1, 0, 1_765_500_000, "v1.18.1-beta.3.0").is_err());
        assert!(verify_and_parse_manifest(&env_beta, &keys, 1, 0, 1_765_500_000, "v1.18.1-beta.4").is_ok());

        let p_four = sample_payload(3, "1.19.0.0", 1_900_000_000);
        let env_four = sign_payload(&kp, "k1", &p_four);
        assert!(verify_and_parse_manifest(&env_four, &keys, 2, 0, 1_765_500_000, "v1.18.1-beta.4").is_err());
        assert!(verify_and_parse_manifest(&env_four, &keys, 2, 0, 1_765_500_000, "v1.19.0.0").is_ok());

        // Expired manifest: rejected when clock is plausible, accepted when clock < BUILD_EPOCH_SECS
        let p_exp = sample_payload(4, "1.18.1-beta.3", 1_765_100_000);
        let env_exp = sign_payload(&kp, "k1", &p_exp);
        assert!(verify_and_parse_manifest(&env_exp, &keys, 3, 1_765_000_000, 1_766_000_000, "v1.18.1-beta.4").is_err());
        // Router clock reset to 1970 (now = 1000 < BUILD_EPOCH_SECS)
        assert!(verify_and_parse_manifest(&env_exp, &keys, 3, 1_765_000_000, 1000, "v1.18.1-beta.4").is_ok());
        // Replay still rejected even when clock is reset
        assert!(verify_and_parse_manifest(&env_exp, &keys, 4, 1_765_000_000, 1000, "v1.18.1-beta.4").is_err());
    }

    #[test]
    fn test_golden_fixture_matches_fleet_sign_cli() {
        let fixture_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("tests")
            .join("fixtures")
            .join("fleet");
        let pub_path = fixture_dir.join("golden.pub");
        let env_path = fixture_dir.join("golden_envelope.json");
        if pub_path.exists() && env_path.exists() {
            let pub_b64 = std::fs::read_to_string(&pub_path).unwrap().trim().to_string();
            let env_bytes = std::fs::read(&env_path).unwrap();
            let mut keys = BTreeMap::new();
            keys.insert("golden-k1".into(), pub_b64);
            let verified = verify_and_parse_manifest(
                &env_bytes,
                &keys,
                0,
                0,
                1_765_500_000,
                "v1.18.1-beta.4",
            )
            .expect("golden fixture must verify");
            assert_eq!(verified.manifest.fleet_id, "golden-fleet");
            assert_eq!(verified.manifest.manifest_version, 1);
        }
    }

    #[test]
    fn regression_bug_016_rejects_invalid_trusted_keys_rotation() {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pub_b64 = base64::engine::general_purpose::STANDARD.encode(kp.public_key().as_ref());
        let mut keys = BTreeMap::new();
        keys.insert("k1".into(), pub_b64.clone());

        // 1. Empty trusted_keys map
        let p_empty = serde_json::to_vec(&serde_json::json!({
            "schema": 1, "fleet_id": "f", "manifest_version": 2,
            "issued_at": 1_765_000_000u64, "expires_at": 1_900_000_000u64,
            "min_agent_version": "1.18.1-beta.3", "trusted_keys": {}
        })).unwrap();
        assert!(verify_and_parse_manifest(&sign_payload(&kp, "k1", &p_empty), &keys, 1, 0, 1_765_500_000, "v1.18.1-beta.4").is_err());

        // 2. Broken base64
        let p_bad_b64 = serde_json::to_vec(&serde_json::json!({
            "schema": 1, "fleet_id": "f", "manifest_version": 2,
            "issued_at": 1_765_000_000u64, "expires_at": 1_900_000_000u64,
            "min_agent_version": "1.18.1-beta.3", "trusted_keys": { "k2": "not-valid-base64!!!" }
        })).unwrap();
        assert!(verify_and_parse_manifest(&sign_payload(&kp, "k1", &p_bad_b64), &keys, 1, 0, 1_765_500_000, "v1.18.1-beta.4").is_err());

        // 3. Wrong key length (16 bytes instead of 32)
        let short_b64 = base64::engine::general_purpose::STANDARD.encode([7u8; 16]);
        let p_short = serde_json::to_vec(&serde_json::json!({
            "schema": 1, "fleet_id": "f", "manifest_version": 2,
            "issued_at": 1_765_000_000u64, "expires_at": 1_900_000_000u64,
            "min_agent_version": "1.18.1-beta.3", "trusted_keys": { "k2": short_b64 }
        })).unwrap();
        assert!(verify_and_parse_manifest(&sign_payload(&kp, "k1", &p_short), &keys, 1, 0, 1_765_500_000, "v1.18.1-beta.4").is_err());

        // 4. Valid 32-byte key succeeds
        let p_ok = serde_json::to_vec(&serde_json::json!({
            "schema": 1, "fleet_id": "f", "manifest_version": 2,
            "issued_at": 1_765_000_000u64, "expires_at": 1_900_000_000u64,
            "min_agent_version": "1.18.1-beta.3", "trusted_keys": { "k2": pub_b64 }
        })).unwrap();
        assert!(verify_and_parse_manifest(&sign_payload(&kp, "k1", &p_ok), &keys, 1, 0, 1_765_500_000, "v1.18.1-beta.4").is_ok());
    }

    #[test]
    fn regression_bug_046_validates_subscription_urls_in_manifest() {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let mut keys = BTreeMap::new();
        keys.insert("k1".into(), base64::engine::general_purpose::STANDARD.encode(kp.public_key().as_ref()));

        let bad_mihomo = serde_json::to_vec(&serde_json::json!({
            "schema": 1, "fleet_id": "f", "manifest_version": 2,
            "issued_at": 1_765_000_000u64, "expires_at": 1_900_000_000u64,
            "min_agent_version": "1.18.1-beta.3",
            "defaults": {
                "mihomo_subscriptions": [
                    { "id": "sub1", "urls": ["http://127.0.0.1:9090/configs"], "send_hwid": false }
                ]
            }
        })).unwrap();
        assert!(verify_and_parse_manifest(&sign_payload(&kp, "k1", &bad_mihomo), &keys, 1, 0, 1_765_500_000, "v1.18.1-beta.4").is_err());

        let bad_vk = serde_json::to_vec(&serde_json::json!({
            "schema": 1, "fleet_id": "f", "manifest_version": 2,
            "issued_at": 1_765_000_000u64, "expires_at": 1_900_000_000u64,
            "min_agent_version": "1.18.1-beta.3",
            "clients": {
                "c1": {
                    "overrides": {
                        "vkturn": { "subscriptions": ["file:///etc/passwd"] }
                    }
                }
            }
        })).unwrap();
        assert!(verify_and_parse_manifest(&sign_payload(&kp, "k1", &bad_vk), &keys, 1, 0, 1_765_500_000, "v1.18.1-beta.4").is_err());
    }
}
