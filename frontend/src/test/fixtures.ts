import type {
  AppSettings,
  AutoTuneStatus,
  DpiTestResult,
  FailoverConfig,
  MultiWanChannelStatus,
  MultiWanStatus,
  ProcessInfo,
  ServerInfo,
  StatusInfo,
  SystemResources,
  TaskManagerSnapshot,
  ZapretStatus,
} from '../types'

export function makeFailoverConfig(overrides: Partial<FailoverConfig> = {}): FailoverConfig {
  return {
    enabled: true,
    ping_threshold_ms: 300,
    priority_server: 'srv_main_vps',
    priority_chain: ['srv_main_vps', 'srv_backup_bs'],
    auto_restore_priority: true,
    interval_secs: 15,
    active_tier: 1,
    smart_failover_enabled: true,
    whitelist_episode_bytes: 0,
    zombie_servers: [],
    ...overrides,
  }
}

export function makeStatusInfo(overrides: Partial<StatusInfo> = {}): StatusInfo {
  return {
    version: '1.2.0',
    config_path: '/opt/etc/mihomo/config.yaml',
    service_running: true,
    refresh_interval_sec: 10,
    active_server: {
      id: 'srv_main_vps',
      name: 'Main VPS Node',
      protocol: 'vless',
      host: '1.2.3.4',
      port: 443,
      ping_ms: 45,
    },
    router: {
      model: 'Keenetic Hero 4G+',
      version: '4.2.1',
    },
    mihomo: { host: '127.0.0.1', port: 9090 },
    rci: { host: '127.0.0.1', port: 79 },
    failover: makeFailoverConfig(overrides.failover),
    ...overrides,
  }
}

export function makeServerInfo(overrides: Partial<ServerInfo> = {}): ServerInfo {
  return {
    id: 's1',
    name: 'NL Amsterdam',
    protocol: 'vless',
    host: '1.2.3.4',
    port: 443,
    ping_ms: 50,
    is_active: true,
    is_priority: false,
    ...overrides,
  }
}

export function makeAppSettings(overrides: Partial<AppSettings> = {}): AppSettings {
  return {
    rci: { host: '127.0.0.1', port: 79, login: '', password: '', use_https: false, token: '' },
    mihomo: {
      host: '127.0.0.1',
      port: 9090,
      secret: '',
      config_path: '/opt/etc/mihomo/config.yaml',
      device_providers: [],
    },
    failover: {
      enabled: false,
      ping_threshold_ms: 300,
      priority_server: '',
      auto_restore_priority: true,
      interval_secs: 15,
      device_failover_enabled: false,
    },
    refresh_interval_sec: 10,
    system: { xkeen_init: '/opt/etc/init.d/S05xkeen', backup_dir: '/opt/etc/xkeen-route/backups' },
    logs: { level: 'info', remote_syslog: '', log_requests: false },
    ...overrides,
  }
}

export function makeMultiWanChannel(overrides: Partial<MultiWanChannelStatus> = {}): MultiWanChannelStatus {
  return {
    rci_id: 'WifiMaster0/WifiStation0',
    name: 'Modem-1',
    kind: 'wisp',
    linux_iface: 'apcli0',
    ipv4: '192.168.10.22',
    gateway: '192.168.10.1',
    slot: 0,
    table_id: 180,
    fwmark_hex: '0x10000000',
    enabled: true,
    state: 'online',
    flapping: false,
    rx_mbps: 30.0,
    tx_mbps: 7.0,
    rtt_ms: 24,
    loss_pct: 0,
    manual_weight: 50,
    effective_weight: 50,
    ...overrides,
  }
}

export function makeMultiWanStatus(overrides: Partial<MultiWanStatus> = {}): MultiWanStatus {
  return {
    enabled: true,
    mode: 'auto',
    single_ip_subscriptions: false,
    active_count: 2,
    total_rx_mbps: 54.3,
    total_tx_mbps: 12.1,
    wan_marks_spec: '0x10000000:50,0x20000000:50',
    last_reconcile_ts: 1700000000,
    last_error: null,
    channels: [
      makeMultiWanChannel(),
      makeMultiWanChannel({
        rci_id: 'WifiMaster1/WifiStation0',
        name: 'Modem-2',
        linux_iface: 'apcli1',
        ipv4: '192.168.2.52',
        gateway: '192.168.2.1',
        slot: 1,
        table_id: 181,
        fwmark_hex: '0x20000000',
        rx_mbps: 24.3,
        tx_mbps: 5.1,
        rtt_ms: 31,
      }),
    ],
    ...overrides,
  }
}

export function makeAutoTuneStatus(overrides: Partial<AutoTuneStatus> = {}): AutoTuneStatus {
  return {
    running: false,
    generation: 0,
    stage: 'idle',
    progress_pct: 0,
    current_step_label: '',
    started_ts: 0,
    finished_ts: null,
    elapsed_secs: 0,
    auto_apply: true,
    applied: false,
    log_lines: [],
    per_wan: [],
    direct_result: null,
    vk_steps: [],
    recommendation: null,
    error: null,
    ...overrides,
  }
}

export function makeSystemResources(overrides: Partial<SystemResources> = {}): SystemResources {
  return {
    cpu_total_percent: 10,
    cpu_cores: [],
    memory_total_kb: 102400,
    memory_used_kb: 51200,
    memory_free_kb: 51200,
    memory_buffers_kb: 0,
    memory_cached_kb: 0,
    memory_available_kb: 51200,
    memory_percent: 50,
    swap_total_kb: 0,
    swap_used_kb: 0,
    load_avg_1m: 0.1,
    load_avg_5m: 0.1,
    load_avg_15m: 0.1,
    uptime_seconds: 600,
    tasks_total: 1,
    tasks_running: 1,
    tasks_sleeping: 0,
    ...overrides,
  }
}

export function makeProcessInfo(overrides: Partial<ProcessInfo> = {}): ProcessInfo {
  return {
    pid: 42,
    ppid: 1,
    name: 'mihomo',
    cmdline: 'mihomo',
    state: 'S',
    user: 'root',
    cpu_percent: 1.2,
    mem_rss_kb: 1024,
    mem_percent: 0.5,
    threads: 1,
    category: 'xkeen',
    protected: false,
    ...overrides,
  }
}

export function makeTaskManagerSnapshot(overrides: Partial<TaskManagerSnapshot> = {}): TaskManagerSnapshot {
  return {
    resources: makeSystemResources(overrides.resources),
    processes: overrides.processes ?? [makeProcessInfo()],
  }
}

export function makeZapretStatus(overrides: Partial<ZapretStatus> = {}): ZapretStatus {
  return {
    installed: true,
    running: true,
    iptables_active: false,
    engine: 'v2',
    ...overrides,
  }
}

export function makeDpiTestResult(overrides: Partial<DpiTestResult> = {}): DpiTestResult {
  return {
    youtube: { code: 200, time_secs: 0.2, ok: true },
    discord: { code: 200, time_secs: 0.2, ok: true },
    ...overrides,
  }
}
