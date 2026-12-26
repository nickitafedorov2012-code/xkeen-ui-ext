//! Модуль мониторинга, тестирования и безопасного разгона CPU роутера (cpufreq / MT7981 ARMPLL LKM).

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Безопасные границы частот для MediaTek MT7981 (Filogic 820).
pub const MT7981_STOCK_MHZ: u32 = 1300;
pub const MT7981_MIN_MHZ: u32 = 1000;
pub const MT7981_MAX_MHZ: u32 = 1600;
pub const MT7981_PRESETS_MHZ: &[u32] = &[1300, 1400, 1450, 1500, 1550, 1600];

/// Путь к внешнему модулю ядра (LKM) для динамического управления ARMPLL на KeeneticOS 4.9-ndm-5.
pub const MT7981_LKM_PATH: &str = "/opt/lib/modules/mt7981_oc.ko";
pub const MT7981_SYSFS_FREQ_PATH: &str = "/sys/kernel/mt7981_oc/freq_mhz";

/// Таймаут подтверждения стабильности (dead-man's switch) в секундах.
pub const CONFIRM_TIMEOUT_SECS: u64 = 45;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CpuBenchmarkResult {
    pub ops_per_sec: f64,
    pub duration_ms: u64,
    pub threads: usize,
    pub freq_before_mhz: Option<u32>,
    pub freq_after_mhz: Option<u32>,
    pub temp_start_c: Option<f64>,
    pub temp_peak_c: Option<f64>,
    pub temp_end_c: Option<f64>,
    pub overheated: bool,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverclockStatus {
    pub supported: bool,
    pub can_apply: bool,
    /// `"cpufreq"` | `"mt7981_lkm"` | `"readonly_clk"` | `"unsupported"`
    pub method: String,
    pub method_label: String,
    pub soc_model: String,
    pub soc_compatible: String,
    pub arch: String,
    pub kernel_version: String,
    pub cpu_cores: usize,
    pub current_freq_mhz: Option<u32>,
    pub stock_freq_mhz: u32,
    pub min_freq_mhz: u32,
    pub max_freq_mhz: u32,
    pub target_freq_mhz: u32,
    pub available_freqs_mhz: Vec<u32>,
    pub cpu_temp_c: Option<f64>,
    pub cpu_load_percent: f64,
    pub thermal_limit_c: u32,
    pub apply_on_boot: bool,
    pub lkm_installed: bool,
    pub lkm_path: String,
    pub pending_confirm: bool,
    pub confirm_remaining_secs: Option<u64>,
    pub last_benchmark: Option<CpuBenchmarkResult>,
    pub note: String,
}

struct PendingConfirmState {
    deadline: Instant,
    rollback_freq_mhz: u32,
    applied_freq_mhz: u32,
    generation: u64,
}

#[derive(Default)]
struct OverclockRuntime {
    pending: Option<PendingConfirmState>,
    generation: u64,
    last_benchmark: Option<CpuBenchmarkResult>,
    benchmark_running: bool,
}

fn runtime() -> &'static Mutex<OverclockRuntime> {
    static RT: OnceLock<Mutex<OverclockRuntime>> = OnceLock::new();
    RT.get_or_init(|| Mutex::new(OverclockRuntime::default()))
}

/// Парсит частоту в МГц из `/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq` (значение в кГц).
pub fn parse_cpufreq_khz_to_mhz(raw: &str) -> Option<u32> {
    let khz: u64 = raw.trim().parse().ok()?;
    if khz < 100_000 {
        return None;
    }
    Some(((khz + 500) / 1000) as u32)
}

/// Парсит частоту в МГц из `/sys/kernel/debug/clk/armpll/clk_rate` (значение в Гц).
pub fn parse_clk_rate_hz_to_mhz(raw: &str) -> Option<u32> {
    let hz: u64 = raw.trim().parse().ok()?;
    if hz < 100_000_000 {
        return None;
    }
    Some(((hz + 500_000) / 1_000_000) as u32)
}

/// Парсит частоту `armpll` из `/sys/kernel/debug/clk/clk_summary`.
pub fn parse_clk_summary_armpll_mhz(summary: &str) -> Option<u32> {
    for line in summary.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("armpll") {
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            // Формат: armpll <enable_cnt> <prepare_cnt> <rate_hz> ...
            if parts.len() >= 4 {
                if let Some(mhz) = parse_clk_rate_hz_to_mhz(parts[3]) {
                    return Some(mhz);
                }
            }
        }
    }
    None
}

/// Парсит список доступных частот из `scaling_available_frequencies` (кГц -> отсортированные МГц).
pub fn parse_available_freqs_khz(raw: &str) -> Vec<u32> {
    let mut freqs: Vec<u32> = raw
        .split_whitespace()
        .filter_map(parse_cpufreq_khz_to_mhz)
        .collect();
    freqs.sort_unstable();
    freqs.dedup();
    freqs
}

/// Парсит температуру из `/sys/class/thermal/thermal_zone0/temp` (миллиградусы или градусы -> °C).
pub fn parse_thermal_temp_c(raw: &str) -> Option<f64> {
    let val: f64 = raw.trim().parse().ok()?;
    let c = if val > 1000.0 { val / 1000.0 } else { val };
    if (0.0..=150.0).contains(&c) {
        Some((c * 10.0).round() / 10.0)
    } else {
        None
    }
}

/// Валидирует целевую частоту разгона с учётом аппаратных ограничений и текущей температуры.
pub fn validate_target_freq(
    freq_mhz: u32,
    min_mhz: u32,
    max_mhz: u32,
    available_freqs: &[u32],
    cpu_temp_c: Option<f64>,
    thermal_limit_c: u32,
    stock_mhz: u32,
) -> Result<(), String> {
    if freq_mhz < min_mhz || freq_mhz > max_mhz {
        return Err(format!(
            "Частота {freq_mhz} МГц выходит за безопасный диапазон {min_mhz}..={max_mhz} МГц"
        ));
    }
    if !available_freqs.is_empty() && !available_freqs.contains(&freq_mhz) {
        return Err(format!(
            "Частота {freq_mhz} МГц не входит в список поддерживаемых: {:?}",
            available_freqs
        ));
    }
    if freq_mhz > stock_mhz {
        if let Some(t) = cpu_temp_c {
            if t >= thermal_limit_c as f64 {
                return Err(format!(
                    "Разгон заблокирован термозащитой: текущая температура CPU {t:.1}°C >= порога {thermal_limit_c}°C"
                ));
            }
        }
    }
    Ok(())
}

pub fn read_current_freq_mhz() -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(raw) = std::fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq") {
            if let Some(mhz) = parse_cpufreq_khz_to_mhz(&raw) {
                return Some(mhz);
            }
        }
        if let Ok(raw) = std::fs::read_to_string("/sys/kernel/debug/clk/armpll/clk_rate") {
            if let Some(mhz) = parse_clk_rate_hz_to_mhz(&raw) {
                return Some(mhz);
            }
        }
        if let Ok(raw) = std::fs::read_to_string("/sys/kernel/debug/clk/clk_summary") {
            if let Some(mhz) = parse_clk_summary_armpll_mhz(&raw) {
                return Some(mhz);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

pub fn read_cpu_temp_c() -> Option<f64> {
    #[cfg(target_os = "linux")]
    {
        for path in [
            "/sys/class/thermal/thermal_zone0/temp",
            "/sys/class/hwmon/hwmon0/temp1_input",
        ] {
            if let Ok(raw) = std::fs::read_to_string(path) {
                if let Some(c) = parse_thermal_temp_c(&raw) {
                    return Some(c);
                }
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

fn read_dt_string(path: &str) -> String {
    std::fs::read(path)
        .ok()
        .map(|bytes| {
            bytes
                .split(|&b| b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).trim().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn detect_soc_and_method() -> (String, String, String, String, Vec<u32>, u32, u32, u32, bool, bool, String) {
    let model = read_dt_string("/proc/device-tree/model");
    let compat = read_dt_string("/proc/device-tree/compatible");
    let is_mt7981 = compat.contains("mediatek,mt7981") || model.contains("KN-3811");

    let cpufreq_setspeed = Path::new("/sys/devices/system/cpu/cpu0/cpufreq/scaling_setspeed");
    let cpufreq_avail = Path::new("/sys/devices/system/cpu/cpu0/cpufreq/scaling_available_frequencies");
    let has_cpufreq = cpufreq_setspeed.exists() || cpufreq_avail.exists();

    let lkm_installed = Path::new(MT7981_LKM_PATH).exists() || Path::new(MT7981_SYSFS_FREQ_PATH).exists();

    if has_cpufreq {
        let avail = std::fs::read_to_string(cpufreq_avail)
            .ok()
            .map(|s| parse_available_freqs_khz(&s))
            .unwrap_or_default();
        let min_f = avail.first().copied().unwrap_or(600);
        let max_f = avail.last().copied().unwrap_or(1600);
        let stock = read_current_freq_mhz().unwrap_or(min_f);
        return (
            if model.is_empty() { "Linux CPU (cpufreq)".into() } else { model },
            compat,
            "cpufreq".into(),
            "Linux cpufreq (sysfs)".into(),
            avail,
            stock,
            min_f,
            max_f,
            true,
            lkm_installed,
            "Управление частотой напрямую через подсистему ядра Linux cpufreq.".into(),
        );
    }

    if is_mt7981 && lkm_installed {
        return (
            if model.is_empty() { "MediaTek MT7981 (Filogic 820)".into() } else { model },
            compat,
            "mt7981_lkm".into(),
            "MT7981 ARMPLL (модуль ядра)".into(),
            MT7981_PRESETS_MHZ.to_vec(),
            MT7981_STOCK_MHZ,
            MT7981_MIN_MHZ,
            MT7981_MAX_MHZ,
            true,
            true,
            "Динамическое управление частотой ARMPLL до 1600 МГц через модуль ядра mt7981_oc.ko с автооткатом при сбое или перегреве.".into(),
        );
    }

    let cur = read_current_freq_mhz();
    if is_mt7981 || cur.is_some() {
        let soc = if !model.is_empty() {
            model
        } else if is_mt7981 {
            "MediaTek MT7981 (Filogic 820)".into()
        } else {
            "Keenetic / Linux SoC".into()
        };
        let presets = if is_mt7981 {
            MT7981_PRESETS_MHZ.to_vec()
        } else {
            cur.map(|f| vec![f]).unwrap_or_default()
        };
        let stock = if is_mt7981 {
            MT7981_STOCK_MHZ
        } else {
            cur.unwrap_or(0)
        };
        let note = if is_mt7981 {
            "Ядро KeeneticOS 4.9 на MT7981 собрано без cpufreq, а регистры ARMPLL (0x1001E204) защищены TrustZone/DEVAPC от записи из Linux EL1. Доступен живой мониторинг ARMPLL, температуры и CPU-бенчмарк; аппаратный разгон до 1600 МГц задаётся загрузчиком BL2 (bl-mt798x, OC7981=16) либо на ядрах с открытым cpufreq/LKM.".into()
        } else {
            "Доступен живой мониторинг частоты, температуры и CPU-бенчмарк. Изменение частоты ядром не поддерживается (нет cpufreq).".into()
        };
        return (
            soc,
            compat,
            "readonly_clk".into(),
            "Мониторинг ARMPLL (только чтение)".into(),
            presets,
            stock,
            if is_mt7981 { MT7981_MIN_MHZ } else { stock },
            if is_mt7981 { MT7981_MAX_MHZ } else { stock },
            false,
            false,
            note,
        );
    }

    (
        if model.is_empty() { std::env::consts::ARCH.to_string() } else { model },
        compat,
        "unsupported".into(),
        "Не поддерживается".into(),
        Vec::new(),
        0,
        0,
        0,
        false,
        false,
        "На текущей платформе интерфейс управления частотой CPU недоступен. Встроенный CPU-бенчмарк доступен для оценки производительности.".into(),
    )
}

/// Собирает полный статус подсистемы разгона.
pub fn collect_status(
    oc_cfg: &crate::config::OverclockConfig,
    cpu_load_percent: f64,
    fallback_temp_c: Option<f64>,
) -> OverclockStatus {
    let (
        soc_model,
        soc_compatible,
        method,
        method_label,
        available_freqs_mhz,
        stock_freq_mhz,
        min_freq_mhz,
        max_freq_mhz,
        can_apply,
        lkm_installed,
        note,
    ) = detect_soc_and_method();

    let current_freq_mhz = read_current_freq_mhz();
    let cpu_temp_c = read_cpu_temp_c().or(fallback_temp_c);
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let kernel_version = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| std::env::consts::OS.to_string());

    let (pending_confirm, confirm_remaining_secs, last_benchmark) = {
        let mut rt = runtime().lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let rem = rt.pending.as_ref().and_then(|p| {
            if p.deadline > now {
                Some(p.deadline.duration_since(now).as_secs())
            } else {
                None
            }
        });
        if rem.is_none() {
            rt.pending = None;
        }
        (rem.is_some(), rem, rt.last_benchmark.clone())
    };

    let target_freq_mhz = if oc_cfg.target_freq_mhz > 0 {
        oc_cfg.target_freq_mhz
    } else {
        current_freq_mhz.unwrap_or(stock_freq_mhz)
    };

    OverclockStatus {
        supported: method != "unsupported",
        can_apply,
        method,
        method_label,
        soc_model,
        soc_compatible,
        arch: std::env::consts::ARCH.to_string(),
        kernel_version,
        cpu_cores,
        current_freq_mhz,
        stock_freq_mhz,
        min_freq_mhz,
        max_freq_mhz,
        target_freq_mhz,
        available_freqs_mhz,
        cpu_temp_c,
        cpu_load_percent,
        thermal_limit_c: oc_cfg.thermal_limit_c.clamp(65, 95),
        apply_on_boot: oc_cfg.apply_on_boot,
        lkm_installed,
        lkm_path: MT7981_LKM_PATH.to_string(),
        pending_confirm,
        confirm_remaining_secs,
        last_benchmark,
        note,
    }
}

/// Низкоуровневое применение частоты через `cpufreq` или `mt7981_oc.ko`.
pub fn apply_hardware_freq(method: &str, freq_mhz: u32) -> Result<Option<u32>, String> {
    match method {
        "cpufreq" => {
            let khz = (freq_mhz as u64) * 1000;
            let _ = std::fs::write("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor", "userspace");
            std::fs::write(
                "/sys/devices/system/cpu/cpu0/cpufreq/scaling_setspeed",
                khz.to_string(),
            )
            .map_err(|e| format!("Не удалось записать scaling_setspeed ({freq_mhz} МГц): {e}"))?;
            Ok(read_current_freq_mhz())
        }
        "mt7981_lkm" => {
            if Path::new(MT7981_SYSFS_FREQ_PATH).exists() {
                std::fs::write(MT7981_SYSFS_FREQ_PATH, freq_mhz.to_string())
                    .map_err(|e| format!("Ошибка записи в {MT7981_SYSFS_FREQ_PATH}: {e}"))?;
                return Ok(read_current_freq_mhz());
            }
            if !Path::new(MT7981_LKM_PATH).exists() {
                return Err(format!("Модуль ядра {MT7981_LKM_PATH} не найден"));
            }
            let _ = std::process::Command::new("rmmod").arg("mt7981_oc").output();
            let out = std::process::Command::new("insmod")
                .arg(MT7981_LKM_PATH)
                .arg(format!("freq_mhz={freq_mhz}"))
                .output()
                .map_err(|e| format!("Не удалось запустить insmod: {e}"))?;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(format!("insmod mt7981_oc.ko завершился ошибкой: {stderr}"));
            }
            Ok(read_current_freq_mhz())
        }
        _ => Err(
            "Изменение частоты CPU на этом устройстве недоступно (нет cpufreq и модуля mt7981_oc.ko)"
                .to_string(),
        ),
    }
}

/// Регистрирует таймер автоотката (45 сек) и запускает фоновую задачу возврата на сток.
pub fn schedule_confirm_rollback(method: String, rollback_freq_mhz: u32, applied_freq_mhz: u32) -> u64 {
    let gen = {
        let mut rt = runtime().lock().unwrap_or_else(|e| e.into_inner());
        rt.generation = rt.generation.wrapping_add(1);
        let gen = rt.generation;
        rt.pending = Some(PendingConfirmState {
            deadline: Instant::now() + Duration::from_secs(CONFIRM_TIMEOUT_SECS),
            rollback_freq_mhz,
            applied_freq_mhz,
            generation: gen,
        });
        gen
    };

    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(CONFIRM_TIMEOUT_SECS)).await;
        let should_rollback = {
            let mut rt = runtime().lock().unwrap_or_else(|e| e.into_inner());
            if rt.pending.as_ref().is_some_and(|p| p.generation == gen) {
                rt.pending = None;
                true
            } else {
                false
            }
        };
        if should_rollback {
            crate::log_w!(
                "[OVERCLOCK] Частота {} МГц не подтверждена за {} с — выполняем автооткат на {} МГц",
                applied_freq_mhz,
                CONFIRM_TIMEOUT_SECS,
                rollback_freq_mhz
            );
            let _ = tokio::task::spawn_blocking(move || {
                let _ = apply_hardware_freq(&method, rollback_freq_mhz);
            })
            .await;
        }
    });

    CONFIRM_TIMEOUT_SECS
}

/// Подтверждает текущую частоту и отменяет таймер автоотката.
pub fn confirm_pending() -> Option<u32> {
    let mut rt = runtime().lock().unwrap_or_else(|e| e.into_inner());
    rt.pending.take().map(|p| p.applied_freq_mhz)
}

/// Снимает таймер автоотката и возвращает частоту отката.
pub fn cancel_pending() -> Option<u32> {
    let mut rt = runtime().lock().unwrap_or_else(|e| e.into_inner());
    rt.pending.take().map(|p| p.rollback_freq_mhz)
}

/// Встроенный многопоточный CPU стресс-тест / бенчмарк (целочисленное хеширование xorshift+mix)
/// с контролем температуры каждые 250 мс и мгновенным стопом при перегреве.
pub fn run_cpu_benchmark(duration_secs: u64, thermal_limit_c: u32) -> Result<CpuBenchmarkResult, String> {
    let dur_s = duration_secs.clamp(1, 15);
    {
        let mut rt = runtime().lock().unwrap_or_else(|e| e.into_inner());
        if rt.benchmark_running {
            return Err("Бенчмарк CPU уже выполняется".to_string());
        }
        rt.benchmark_running = true;
    }

    let _guard = BenchmarkGuard;
    let threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 8))
        .unwrap_or(1);

    let freq_before = read_current_freq_mhz();
    let temp_start = read_cpu_temp_c();
    let mut temp_peak = temp_start;

    if let Some(t) = temp_start {
        if t >= thermal_limit_c as f64 {
            return Err(format!(
                "Тест отменён термозащитой: температура CPU {t:.1}°C >= порога {thermal_limit_c}°C"
            ));
        }
    }

    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let total_ops = std::sync::Arc::new(portable_atomic::AtomicU64::new(0));
    let start = Instant::now();

    let mut handles = Vec::with_capacity(threads);
    for tid in 0..threads {
        let stop_c = stop.clone();
        let ops_c = total_ops.clone();
        handles.push(std::thread::spawn(move || {
            let mut state: u64 = 0x9E37_79B9_7F4A_7C15u64 ^ ((tid as u64 + 1) * 0xBF58_476D_1CE4_E5B9);
            let mut local_ops: u64 = 0;
            while !stop_c.load(std::sync::atomic::Ordering::Relaxed) {
                for _ in 0..4096u32 {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    state = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
                }
                std::hint::black_box(state);
                local_ops = local_ops.wrapping_add(4096);
            }
            ops_c.fetch_add(local_ops, portable_atomic::Ordering::Relaxed);
        }));
    }

    let target_end = start + Duration::from_secs(dur_s);
    let mut overheated = false;
    while Instant::now() < target_end {
        std::thread::sleep(Duration::from_millis(250));
        if let Some(t) = read_cpu_temp_c() {
            temp_peak = Some(temp_peak.map_or(t, |p| p.max(t)));
            if t >= thermal_limit_c as f64 {
                overheated = true;
                break;
            }
        }
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    for h in handles {
        let _ = h.join();
    }

    let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
    let ops = total_ops.load(portable_atomic::Ordering::Relaxed);
    let ops_per_sec = ((ops as f64) / (elapsed_ms as f64 / 1000.0) / 1_000_000.0 * 100.0).round() / 100.0; // M ops/sec
    let freq_after = read_current_freq_mhz();
    let temp_end = read_cpu_temp_c();
    if let Some(t) = temp_end {
        temp_peak = Some(temp_peak.map_or(t, |p| p.max(t)));
    }

    let res = CpuBenchmarkResult {
        ops_per_sec,
        duration_ms: elapsed_ms,
        threads,
        freq_before_mhz: freq_before,
        freq_after_mhz: freq_after,
        temp_start_c: temp_start,
        temp_peak_c: temp_peak,
        temp_end_c: temp_end,
        overheated,
        timestamp: chrono::Utc::now().to_rfc3339(),
    };

    if let Ok(mut rt) = runtime().lock() {
        rt.last_benchmark = Some(res.clone());
    }

    Ok(res)
}

struct BenchmarkGuard;
impl Drop for BenchmarkGuard {
    fn drop(&mut self) {
        if let Ok(mut rt) = runtime().lock() {
            rt.benchmark_running = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_cpufreq_and_clk_rate() {
        assert_eq!(parse_cpufreq_khz_to_mhz("1300000\n"), Some(1300));
        assert_eq!(parse_cpufreq_khz_to_mhz("1600000"), Some(1600));
        assert_eq!(parse_cpufreq_khz_to_mhz("0"), None);

        assert_eq!(parse_clk_rate_hz_to_mhz("1300000000\n"), Some(1300));
        assert_eq!(parse_clk_rate_hz_to_mhz("1600000000"), Some(1600));
        assert_eq!(parse_clk_rate_hz_to_mhz("bad"), None);
    }

    #[test]
    fn test_parse_clk_summary_armpll() {
        let sample = "\
   eth_wocpu0_en             1            1   720000000          0 0
          arm_db_main_sel    1            1   133333333          0 0
    armpll                   2            2  1300000000          0 0
";
        assert_eq!(parse_clk_summary_armpll_mhz(sample), Some(1300));
    }

    #[test]
    fn test_parse_available_freqs_and_thermal() {
        assert_eq!(
            parse_available_freqs_khz("1600000 1300000 1400000 1300000"),
            vec![1300, 1400, 1600]
        );
        assert_eq!(parse_thermal_temp_c("59792\n"), Some(59.8));
        assert_eq!(parse_thermal_temp_c("62.4"), Some(62.4));
        assert_eq!(parse_thermal_temp_c("-5"), None);
    }

    #[test]
    fn test_validate_target_freq_bounds_and_thermal_guard() {
        let presets = MT7981_PRESETS_MHZ;
        assert!(validate_target_freq(1600, 1000, 1600, presets, Some(62.0), 85, 1300).is_ok());
        // Выше 1600 МГц — отказ
        assert!(validate_target_freq(1700, 1000, 1600, presets, Some(60.0), 85, 1300).is_err());
        // Термозащита блокирует разгон при >= 85°C
        assert!(validate_target_freq(1500, 1000, 1600, presets, Some(86.0), 85, 1300).is_err());
        // Но возврат на сток (1300 МГц) разрешён даже при высокой температуре!
        assert!(validate_target_freq(1300, 1000, 1600, presets, Some(89.0), 85, 1300).is_ok());
    }

    #[test]
    fn test_cpu_benchmark_produces_real_ops() {
        let res = run_cpu_benchmark(1, 95).expect("benchmark should succeed");
        assert!(res.ops_per_sec > 0.0);
        assert!(res.duration_ms >= 900);
        assert!(res.threads >= 1);
        assert!(!res.overheated);
    }
}
