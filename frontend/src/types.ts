export interface SystemStats {
  cpu_percent: number
  memory_used_mb: number
  memory_total_mb: number
  app_memory_mb?: number
  app_cpu_percent?: number
  core_memory_mb?: number
  total_xkeen_memory_mb?: number
  cpu_temp_c?: number | null
}

export interface ProcessMemoryInfo {
  name: string
  display_name: string
  pid?: number | null
  rss_bytes: number
  rss_mb: number
  running: boolean
}

export interface StackMemoryInfo {
  total_stack_rss_mb: number
  keenetic_free_mb: number
  keenetic_total_mb: number
  keenetic_available_mb: number
  processes: ProcessMemoryInfo[]
}

export interface FailoverConfig {
  enabled: boolean
  ping_threshold_ms: number
  priority_server: string
  priority_chain?: string[]
  bs_priority_chain?: string[]
  provider_chain?: string[]
  auto_restore_priority: boolean
  interval_secs: number
  canary_duration_secs?: number
  device_failover_enabled?: boolean
  best_ping_enabled?: boolean
  best_ping_pool_size?: number
  best_ping_hysteresis_ms?: number
  quarantine_enabled?: boolean
  smart_failover_enabled?: boolean
  smart_failover_canary_duration_secs?: number
  active_tier?: number
  whitelist_episode_bytes?: number
  priority_chain_pings?: Record<string, number>
  presets?: FailoverPresetSlot[]
  whitelist_detector?: WhitelistDetectorConfig
  whitelist_detector_status?: WhitelistDetectorStatus
  canary?: {
    active: boolean
    target_id: string
    target_name: string
    from_name: string
    elapsed_secs: number
    duration_secs?: number
    remaining_secs: number
    probes_passed: number
    total_bytes: number
  } | null
  quarantine?: Array<{
    server_id: string
    server_name: string
    fail_count: number
    remaining_secs: number
    reason: string
  }>
  last_test?: CanaryLastResult | null
  zombie_servers?: string[]
  current_status?: string
}

export type ServiceState =
  | 'running'
  | 'starting'
  | 'restarting'
  | 'applying'
  | 'stopping'
  | 'degraded'
  | 'stopped'

export interface StatusInfo {
  version: string
  edition?: 'lite' | 'full'
  flash_safe_mode?: boolean
  available?: boolean
  rci_available?: boolean
  mihomo_available?: boolean
  config_path: string
  service_running?: boolean
  service_stopped?: boolean
  service_state?: ServiceState
  service_progress?: number
  service_phase_label?: string | null
  router: { model?: string; version?: string; hostname?: string; uptime?: string } | null
  router_ip?: string | null
  system?: SystemStats | null
  stack_memory?: StackMemoryInfo | null
  whitelist_mode_active?: boolean
  whitelist_servers?: string[]
  whitelist_providers?: string[]
  server_aliases?: Record<string, string>
  mihomo_version?: string | null
  mixed_port?: number
  zapret?: {
    engine: 'v1' | 'v2'
    version: string
    label: string
    installed: boolean
    v1_installed?: boolean
    v2_installed?: boolean
    running: boolean
    update_available: boolean
    latest_version?: string
  } | null
  gaming?: {
    enabled: boolean
    mode: GamingMode
    smart_mode: boolean
    smart_idle_timeout_mins: number
  } | null
  active_server: {
    id: string
    name: string
    protocol?: string
    host?: string
    port?: number
    ping_ms: number
    provider?: string
    provider_name?: string
    is_whitelist?: boolean
  } | null
  mihomo: { host: string; port: number }
  rci: { host: string; port: number }
  failover: FailoverConfig
  refresh_interval_sec: number
  adblock_enabled?: boolean
  match_direct_without_zapret?: boolean
}

export interface CanaryLastResult {
  timestamp: number | string
  server_id?: string
  server_name?: string
  target_id?: string
  target_name?: string
  success: boolean
  message?: string
  reason?: string
  is_zombie?: boolean
  elapsed_secs: number
}

export interface DomainCheckResult {
  domain: string
  is_blocked: boolean
  block_reason?: string | null
  rule?: string | null
  filter_name?: string | null
  routing_target: string
  adguard_online: boolean
}

export interface ServerInfo {
  id: string
  name: string
  protocol: string
  host: string
  port: number
  resolved_ip?: string | null
  is_active: boolean
  is_pool_selected?: boolean
  is_priority: boolean
  is_google_ai?: boolean
  flow_status?: 'ok' | 'blocked' | 'unknown'
  ping_ms: number
  provider?: string
  provider_name?: string
  is_pool?: boolean
  custom_alias?: string
  is_whitelist?: boolean
  now_node?: string
  raw?: Record<string, unknown>
}

export interface ProviderInfo {
  id: string
  name: string
  count: number
  vehicle_type: string
  updated_at?: string
  url?: string
  hwid?: string
  enabled?: boolean
  is_whitelist?: boolean
  upload_bytes?: number | null
  download_bytes?: number | null
  total_bytes?: number | null
  expire_timestamp?: number | null
}

export type FreeSubMode = 'vpn' | 'whitelist'

export type FreeSubStage = 'idle' | 'sources' | 'prefilter' | 'l7' | 'publishing' | 'connected' | 'error'

export interface FreeSubStats {
  total_raw: number
  rejected_invalid: number
  rejected_dns: number
  deduplicated: number
  tcp_checked: number
  tcp_passed: number
  tcp_retried: number
  l7_checked: number
  l7_passed: number
  l7_target?: number
  working_count: number
}

export interface FreeSubStatus {
  running: boolean
  mode: FreeSubMode
  stage: FreeSubStage
  stage_label: string
  progress?: number
  ttff_ms: number | null
  stats: FreeSubStats
  active_node: string | null
  preserved_active: boolean
  source_used: string | null
  error: string | null
  updated_at: number | null
}

export interface FreeSubPoolNode {
  name: string
  host: string
  port: number
  ping_ms: number | null
  is_active: boolean
}

export interface FreeSubSessionRecord {
  node_name: string
  host: string
  port: number
  started_at: number
  ended_at: number | null
  duration_secs: number
  down_bytes: number
  up_bytes: number
  end_reason: string
}

export interface FreeSubPoolInfo {
  mode: FreeSubMode
  provider_id: string
  active_node: string | null
  pool_index: number | null
  pool_total: number
  blacklist_count: number
  nodes: FreeSubPoolNode[]
  history: FreeSubSessionRecord[]
}

export interface ZapretCustomEntry {
  domain: string
  enabled: boolean
  cdns: string[]
}

export interface ZapretHardwareInfo {
  model: string
  arch_label: string
  target_arch: string
  ram_mb: number
  recommended_engine: 'v1' | 'v2'
  hint_text: string
}

export interface ZapretFeatures {
  enabled: boolean
  hybrid_youtube: boolean
  hybrid_discord: boolean
  discord_voice_udp: boolean
  youtube_turbo: boolean
  general_bypass: boolean
  aggressive_dpi: boolean
  isolated_proxy: boolean
  bypass_github?: boolean
  bypass_torrents?: boolean
  bypass_adult?: boolean
  custom_entries?: ZapretCustomEntry[]
  smart_tv_mode?: boolean
  community_hostlist_enabled?: boolean
  community_hostlist_url?: string
  community_hostlist_auto_update?: boolean
  community_hostlist_last_updated?: string
  community_hostlist_count?: number
  excluded_devices?: string[]
  engine?: 'v1' | 'v2'
  period_saved_bytes?: number
}

export interface ZapretAnalytics {
  bytes_intercepted: number
  packets_intercepted: number
  vps_saved_bytes: number
  period_bytes?: number
  tcp_packets?: number
  udp_packets?: number
  nfqws_cpu_pct?: number
  nfqws_mem_bytes?: number
  uptime_seconds?: number
  is_active?: boolean
}

export interface BlockcheckStrategy {
  id: string
  name: string
  description: string
  args: string
  youtube_ok: boolean
  youtube_time_ms: number
  youtube_cdn_ok?: boolean
  discord_ok: boolean
  discord_time_ms: number
  discord_cdn_ok?: boolean
  tls_handshake_ms?: number
  cpu_impact?: string
  tspu_resistance?: string
  udp_voice_ready?: boolean
  score: number
  is_best: boolean
}

export interface BlockcheckResult {
  strategies: BlockcheckStrategy[]
  best_strategy_id: string
  active_strategy_id?: string | null
}

export interface ZapretStatus {
  installed: boolean
  running: boolean
  pid?: number
  autostart?: boolean
  iptables_active?: boolean
  preset?: string
  active_strategy_id?: string | null
  cmdline?: string
  config?: string
  hosts?: string
  features?: ZapretFeatures
  analytics?: ZapretAnalytics
  engine?: 'v1' | 'v2'
  version?: string
  version_label?: string
  update_available?: boolean
  latest_version?: string
  v2_installed?: boolean
  v1_installed?: boolean
  can_rollback_v1?: boolean
  hardware?: ZapretHardwareInfo
}

export interface DpiTestResult {
  youtube: { code: number; time_secs: number; ok: boolean; proxy_code?: number; proxy_time_secs?: number; proxy_ok?: boolean }
  discord: { code: number; time_secs: number; ok: boolean; proxy_code?: number; proxy_time_secs?: number; proxy_ok?: boolean }
}

export interface PolicyInfo {
  id: string
  name: string
  is_default: boolean
}

export interface DeviceInfo {
  mac: string
  name: string
  ip: string
  ipv6?: string[]
  policy: string
  policy_name: string
  online: boolean
  interface: string
  is_current_device: boolean
  rxbytes: number
  txbytes: number
  speed_limit_kbps: number
  current_server: string
  zapret_enabled?: boolean
  is_whitelist?: boolean
}

export interface RoutingAssignmentInfo {
  ip: string
  group: string
  current_server: string
  is_gaming?: boolean
}

export interface DeviceRoutingEntry {
  servers: string[]
  ping_threshold_ms: number
  auto_restore: boolean
  follow_whitelist?: boolean
}

export interface FailoverEventInfo {
  time: string
  message: string
  switched: boolean
}

export interface FailoverPresetSlot {
  id: string
  name: string
  chain: string[]
}

export interface WhitelistDetectorConfig {
  enabled: boolean
  monitored_provider: string
  exclude_ru_nodes: boolean
  target_bs_provider: string
  threshold_mode: 'percent' | 'count'
  trigger_offline_percent: number
  trigger_offline_count: number
  max_acceptable_ping_ms: number
  exit_offline_percent: number
  exit_offline_count: number
  check_interval_mins: number
  auto_restore_vps: boolean
  sample_size?: number
  check_domestic_beacons?: boolean
  confirm_checks?: number
  manual_cooldown_mins?: number
  mobile_mode?: boolean
}

export interface WhitelistDetectorStatus {
  state: 'Normal' | 'WhitelistDetected' | string
  enabled?: boolean
  monitored_provider: string
  target_bs_provider?: string
  total_nodes: number
  monitored_total_nodes?: number
  offline_nodes: number
  online_nodes: number
  offline_percent: number
  last_checked: string | null
  last_event: string | null
  warning?: string | null
  check_interval_mins?: number
  auto_restore_vps?: boolean
  domestic_ok?: boolean | null
  wan_offline?: boolean
  pending_confirmations?: number
  confirm_required?: number
  cooldown_remaining_secs?: number
}

export interface RoutingPresetsConfig {
  proxy_mode: 'blocked_only' | 'all_except_ru' | string
  torrent_trackers_mode?: 'proxy' | 'direct' | string
  torrent_mode: 'direct' | 'proxy' | string
  torrent_client_ports: number[]
  ru_tlds_direct: boolean
  block_quic: boolean
  game_downloads_direct: boolean
}

export interface AppSettings {
  rci: { host: string; port: number; login: string; password: string; use_https: boolean; token: string }
  mihomo: { host: string; port: number; secret: string; config_path: string; device_providers: string[]; gomemlimit_mb?: number }
  routing_presets?: RoutingPresetsConfig
  failover: {
    enabled: boolean
    ping_threshold_ms: number
    priority_server: string
    priority_chain?: string[]
    bs_priority_chain?: string[]
    provider_chain?: string[]
    auto_restore_priority: boolean
    interval_secs: number
    canary_duration_secs?: number
    device_failover_enabled: boolean
    best_ping_enabled?: boolean
    best_ping_pool_size?: number
    best_ping_hysteresis_ms?: number
    quarantine_enabled?: boolean
    smart_failover_enabled?: boolean
    smart_failover_canary_duration_secs?: number
    presets?: FailoverPresetSlot[]
    whitelist_detector?: WhitelistDetectorConfig
  }
  refresh_interval_sec: number
  system: { xkeen_init: string; backup_dir: string }
  logs: { level: string; remote_syslog: string; log_requests: boolean }
  auth?: { enabled: boolean; password_hash: string; salt: string; session_secret: string }
  notifications?: { telegram_enabled: boolean; telegram_bot_token: string; telegram_chat_id: string; webhook_url: string }
}

export interface AuthStatus {
  enabled: boolean
  authenticated: boolean
  setup_recommended?: boolean
}

export interface ConfigFile {
  id: string
  name: string
  path: string
  syntax: 'yaml' | 'json' | 'shell' | 'text'
}

export interface DeviceTraffic {
  ip: string
  download_bytes: number
  upload_bytes: number
  active_connections: number
  active_server: string
  recent_hosts: string[]
}

export interface DeviceTrafficResponse {
  download_total: number
  upload_total: number
  devices: Record<string, DeviceTraffic>
}

export interface DeviceDomainRule {
  domain: string
  target: string
}

export interface SpeedtestResult {
  server_id: string
  latency_ms: number
  speed_mbps: number
  bytes_downloaded: number
  duration_secs: number
}

export type DnsEnhancedMode = 'fake-ip' | 'redir-host'

export interface DnsMode {
  enhanced_mode: DnsEnhancedMode
  proxy_dns: string
}

export function pingClass(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return 'ping-none'
  if (ms < 50) return 'ping-good'
  if (ms <= 100) return 'ping-mid'
  return 'ping-bad'
}

export function fmtBytes(n: number): string {
  if (!Number.isFinite(n) || n < 0) return '0 Б'
  if (n < 1024) return `${n} Б`
  if (n < 1048576) return `${(n / 1024).toFixed(1)} КБ`
  if (n < 1073741824) return `${(n / 1048576).toFixed(1)} МБ`
  return `${(n / 1073741824).toFixed(2)} ГБ`
}

export function fmtSpeed(kbps: number): string {
  if (!Number.isFinite(kbps) || kbps <= 0) return '—'
  if (kbps >= 1024) return `${Math.round(kbps / 1024)} Мбит/с`
  return `${kbps} Кбит/с`
}

export const SPEED_PRESETS: { label: string; value: number }[] = [
  { label: 'Без лимита', value: 0 },
  { label: '10 Мбит/с', value: 10240 },
  { label: '30 Мбит/с', value: 30720 },
  { label: '100 Мбит/с', value: 102400 },
]

export interface DnsProviderStatus {
  name: string
  provider_type: string
  is_substituting: boolean
  last_latency_ms?: number
  resolved_ips: string[]
  error?: string
  last_check?: string
}

export interface AntigravityEvent {
  time: string
  message: string
  level: 'info' | 'warn' | 'error' | 'success'
}

export interface AntigravityStatus {
  enabled: boolean
  state: 'working' | 'healing' | 'disabled' | 'error'
  current_route: string
  active_ip?: string
  latency_ms?: number
  proxy_port: number
  proxy_enabled?: boolean
  proxy_running: boolean
  mode: string
  providers: DnsProviderStatus[]
  events: AntigravityEvent[]
  targets: string[]
  own_proxy: string
  router_ip?: string | null
  health_check_interval?: number
}

export interface GoogleGeoStatus {
  is_clean: boolean
  google_lang: string
  active_server: string
  message: string
}

export type FlowStatus = 'ok' | 'blocked' | 'unknown'

export const FLOW_OK_KEYWORDS: readonly string[] = [
  'сша', 'usa', 'united states', 'us ', '[us]', 'us-', 'us_',
  'вашингтон', 'washington', 'chicago', 'чикаго', 'miami', 'майами',
  'seattle', 'сиэтл', 'лос-анджелес', 'los angeles', 'атланта', 'atlanta',
  'феникс', 'phoenix', 'канад', 'canada', 'ca ', '[ca]', 'ca-', 'ca_',
]

export const FLOW_BLOCKED_KEYWORDS: readonly string[] = [
  'росси', 'russia', 'ru ', '[ru]', '🇷🇺',
  'беларус', 'belarus', 'by ', '[by]', '🇧🇾',
]

const FLOW_BLOCKED_SUBSTRINGS: readonly string[] = [
  'росси', 'russia', '[ru]', '🇷🇺',
  'беларус', 'belarus', '[by]', '🇧🇾',
]
const FLOW_BLOCKED_CODE_RE = /(?:^|[\s[\]()_-])(ru|by)(?:$|[\s[\]()_-])/i
const FLOW_CA_SUBSTRINGS: readonly string[] = ['канад', 'canada', '[ca]', '🇨🇦']
const FLOW_CA_CODE_RE = /(?:^|[\s[\]()_-])ca(?:$|[\s[\]()_-])/i
const FLOW_US_SUBSTRINGS: readonly string[] = [
  'сша', 'usa', 'united states', '[us]', '🇺🇸',
  'вашингтон', 'washington', 'chicago', 'чикаго', 'miami', 'майами',
  'seattle', 'сиэтл', 'лос-анджелес', 'los angeles', 'атланта', 'atlanta',
  'феникс', 'phoenix',
]
const FLOW_US_CODE_RE = /(?:^|[\s[\]()_-])us(?:$|[\s[\]()_-])/i

function hasFlowBlockedKeyword(text: string): boolean {
  const n = text.toLowerCase()
  return FLOW_BLOCKED_SUBSTRINGS.some((kw) => n.includes(kw)) || FLOW_BLOCKED_CODE_RE.test(text)
}

export function getFlowRegion(serverOrName: ServerInfo | string | undefined | null): 'us' | 'ca' | null {
  if (!serverOrName) return null
  const name = typeof serverOrName === 'object' ? `${serverOrName.id} ${serverOrName.name}` : serverOrName
  const n = name.toLowerCase()
  if (hasFlowBlockedKeyword(name)) return null
  if (FLOW_CA_SUBSTRINGS.some((kw) => n.includes(kw)) || FLOW_CA_CODE_RE.test(name)) return 'ca'
  if (FLOW_US_SUBSTRINGS.some((kw) => n.includes(kw)) || FLOW_US_CODE_RE.test(name)) return 'us'
  return null
}

export function formatFlowServerName(name: string): string {
  if (!name) return ''
  const region = getFlowRegion(name)
  const clean = name
    .replace(/[\u{1F1E6}-\u{1F1FF}]{2}/gu, '') // remove country flag emojis
    .trim()
    .replace(/^\[(США|US|Канада|CA)\]\s*/i, '')
    .trim()
    .replace(/^(США|USA|US|Канада|Canada)\s+/i, '')
    .trim()

  if (region === 'ca') {
    return clean && clean.toLowerCase() !== 'канада' && clean.toLowerCase() !== 'canada'
      ? `🇨🇦 [Канада] ${clean}`
      : '🇨🇦 [Канада]'
  }
  if (region === 'us') {
    return clean && clean.toLowerCase() !== 'сша' && clean.toLowerCase() !== 'usa' && clean.toLowerCase() !== 'us'
      ? `🇺🇸 [США] ${clean}`
      : '🇺🇸 [США]'
  }
  return name
}

export function getFlowStatus(serverOrName: ServerInfo | string | undefined | null): FlowStatus {
  if (!serverOrName) return 'unknown'
  if (typeof serverOrName === 'object') {
    if (serverOrName.flow_status) return serverOrName.flow_status
    const combined = `${serverOrName.id || ''} ${serverOrName.name || ''}`.trim()
    if (!combined) return 'unknown'
    return getFlowStatus(combined)
  }

  if (hasFlowBlockedKeyword(serverOrName)) {
    return 'blocked'
  }
  return 'ok'
}

export type ProcessCategory = 'xkeen' | 'zapret' | 'keenetic' | 'system'

export interface ProcessInfo {
  pid: number
  ppid: number
  name: string
  cmdline: string
  user: string
  state: string
  cpu_percent: number
  mem_percent: number
  mem_rss_kb: number
  threads: number
  category: ProcessCategory
  protected: boolean
}

export interface CpuCoreUsage {
  core_id: number
  usage_percent: number
}

export interface SystemResources {
  cpu_total_percent: number
  cpu_cores: CpuCoreUsage[]
  memory_total_kb: number
  memory_used_kb: number
  memory_free_kb: number
  memory_buffers_kb: number
  memory_cached_kb: number
  memory_available_kb: number
  memory_percent: number
  swap_total_kb: number
  swap_used_kb: number
  load_avg_1m: number
  load_avg_5m: number
  load_avg_15m: number
  uptime_seconds: number
  tasks_total: number
  tasks_running: number
  tasks_sleeping: number
  tasks_stopped?: number
  tasks_zombie?: number
}

export interface TaskManagerSnapshot {
  resources: SystemResources
  processes: ProcessInfo[]
}

export type GamingMode = 'compatibility' | 'bypass_ru' | 'smart_split' | 'known_services'

export interface GamingDevice {
  mac: string
  ip: string
  ipv6?: string[]
  name: string
  enabled: boolean
  server?: string
}

export interface GamingPlatforms {
  discord: boolean
  steam: boolean
  playstation: boolean
  xbox: boolean
  battlenet: boolean
  epicgames: boolean
  ea: boolean
  riot: boolean
  supercell: boolean
  nintendo: boolean
  roblox: boolean
  category_games: boolean
}

export interface GamingConfig {
  enabled: boolean
  mode: GamingMode
  target_server: string
  devices: GamingDevice[]
  smart_split: boolean
  fix_nat_fake_ip: boolean
  platforms: GamingPlatforms
  custom_domains: string[]
  smart_mode?: boolean
  smart_idle_timeout_mins?: number
  ignored_game_conns?: string[]
}

export interface RecentGamingConn {
  host?: string
  target?: string
  destination: string
  network: string
  device_ip?: string
  last_seen: string
  ignored: boolean
}

export interface GamingPingResult {
  name: string
  host: string
  ping_ms: number
  available: boolean
}

export interface GamingTunnelStatus {
  target: string
  active_node: string
  reachable: boolean
  latency_ms: number | null
}

export interface GamingIpv6Status {
  supported: boolean
  active: boolean
  addresses: string[]
}

export interface GamingRealConnection {
  id: string
  host: string
  destination: string
  network: string
  chains: string[]
  rule: string
  download: number
  upload: number
  device_name?: string
  device_ip?: string
}

export interface GamingStatus {
  config: GamingConfig
  active_server: string
  domains_count: number
  is_active: boolean
  tunnel_status?: GamingTunnelStatus
  tcp_interception?: boolean
  udp_interception?: boolean
  ipv6_status?: GamingIpv6Status
  active_device?: GamingDevice | null
  active_devices?: GamingDevice[]
  real_connections?: GamingRealConnection[]
  recent_gaming_conns?: RecentGamingConn[]
  verification_error?: string | null
}

// ==================== AdGuard Home Types ====================

export interface AdGuardConfig {
  enabled: boolean
  host: string
  http_port: number
  dns_port: number
  username?: string
  password?: string
  integration_mode: 'managed' | 'external'
  upstream_dns: string[]
  failsafe_rollback: boolean
  config_path: string
}

export interface AghWatchdogStatus {
  enabled: boolean
  adblock_enabled: boolean
  dns_port: number
}

export interface AghStatus {
  running: boolean
  version: string
  protection_enabled: boolean
  dns_addresses: string[]
  dns_port: number
  http_port: number
  language: string
  start_time?: number
  iptables_active?: boolean
  watchdog?: AghWatchdogStatus
  /** @deprecated Legacy alias kept for compatibility; backend returns `iptables_active`. */
  iptables_redirect_active?: boolean
}

export interface AghCapabilities {
  protection_control: boolean
  query_log: boolean
  filtering: boolean
  custom_rules: boolean
  rewrites: boolean
  clients: boolean
  stats: boolean
  managed_service: boolean
}

export interface AghHealth {
  process_alive: boolean
  api_ok: boolean
  api_latency_ms: number
  dns_listener_ok: boolean
  loop_risk: boolean
  loop_warning?: string
  version?: string
  protection_enabled: boolean
}

export interface AghDomainStat {
  domain: string
  count: number
}

export interface AghClientStat {
  ip: string
  name?: string
  count: number
}

export interface AghOverview {
  running: boolean
  protection_enabled: boolean
  num_dns_queries: number
  num_blocked_filtering: number
  num_replaced_safebrowsing: number
  num_replaced_parental: number
  num_replaced_safesearch: number
  avg_processing_time_ms: number
  block_percentage: number
  active_rules_count: number
  top_queried_domains: AghDomainStat[]
  top_blocked_domains: AghDomainStat[]
  top_clients: AghClientStat[]
}

export interface AghQueryLogItem {
  timestamp: string
  client_ip: string
  client_name?: string
  question_name: string
  question_type: string
  status: string
  elapsed_ms: number
  reason: string
  rule?: string
  filter_id?: number
  answer: string[]
}

export interface AghQueryLogResponse {
  data: AghQueryLogItem[]
  oldest?: string
}

export interface AghFilterSubscription {
  id: number
  name: string
  url: string
  rules_count: number
  enabled: boolean
  last_updated?: string
}

export interface AghFilteringStatus {
  enabled: boolean
  interval: number
  filters: AghFilterSubscription[]
  whitelist_filters: AghFilterSubscription[]
  user_rules: string[]
}

export interface AghRewriteEntry {
  domain: string
  answer: string
}

export interface AghClient {
  name: string
  ids: string[]
  use_global_settings: boolean
  filtering_enabled: boolean
  parental_enabled: boolean
  safebrowsing_enabled: boolean
  blocked_services: string[]
  upstreams: string[]
}

export interface AghDiagnostics {
  port_53_status: string
  port_3000_status: string
  dnsmasq_redirect_active: boolean
  iptables_redirect_active: boolean
  detected_service_path?: string
  detected_config_path?: string
  loop_risk: boolean
  recommendations: string[]
}

export interface AghInstallStatus {
  running: boolean
  stage: string
  stage_label: string
  percent: number
  downloaded_bytes: number
  total_bytes?: number | null
  speed_bps: number
  source_label?: string | null
  route?: string | null
  output?: string | null
  error?: string | null
  updated_at?: number | null
}

// ==================== Xbox DNS & SmartDNS Types ====================
export interface XboxDnsServerInfo {
  id: string
  name: string
  provider: string
  ips: string[]
  ipv6: string[]
  status: string
  latency_ms?: number
  is_recommended: boolean
  supported_features: string[]
}

export interface XboxDnsStatusResponse {
  active: boolean
  servers: XboxDnsServerInfo[]
  reverse_proxy_ips: string[]
  targets: string[]
  antigravity_fallback_ready: boolean
}

export interface XboxDnsCheckResult {
  server: string
  ip: string
  reachable: boolean
  latency_ms?: number
  resolved_ips: string[]
  error?: string
}

export interface XboxDnsCheckResponse {
  timestamp: string
  results: XboxDnsCheckResult[]
}

// ============================================================================
// Глубокая системная диагностика (v1.9.13+)
// ============================================================================

export interface PolicySummary {
  has_xkeen_policy: boolean
  xkeen_policy_id?: string | null
  xkeen_policy_name?: string | null
  active_xkeen_count: number
  active_default_count: number
  total_active_count: number
  current_device_in_default: boolean
  current_device_mac?: string | null
  current_device_name?: string | null
  current_device_ip?: string | null
  default_active_macs: string[]
}

export interface SystemDiagnostics {
  status: 'healthy' | 'degraded' | 'error'
  components: {
    mihomo: {
      installed: boolean
      running: boolean
      version?: string | null
      tun_active: boolean
      pid?: number | null
    }
    zapret: {
      installed: boolean
      running: boolean
      version?: string | null
      engine?: string | null
      binaries_found: string[]
      missing: string[]
    }
    adguard: {
      installed: boolean
      running: boolean
      dns_port: number
      loop_detected: boolean
      pid?: number | null
    }
  }
  iptables: {
    redirect_active: boolean
    adguard_chain_active: boolean
    zapret_chain_active: boolean
  }
  storage: {
    opt_mounted: boolean
    opt_rw: boolean
    free_space_mb: number
    total_space_mb: number
  }
  listening_ports: Record<string, string>
  system_summary: {
    cpu_total_percent: number
    ram_used_mb: number
    ram_total_mb: number
    uptime_seconds: number
  }
  timestamp: string
  match_direct_without_zapret?: boolean
  policy_summary?: PolicySummary | null
}

// ============================================================================
// Режим белых списков (Whitelist Mode)
// ============================================================================

export type WhitelistStrategy = 'strict_x_keen' | 'strict_xkeen' | 'standard'

export interface WhitelistDevice {
  mac: string
  ip: string
  name?: string
  enabled: boolean
  /** BS-PIN: закреплённая выходная нода устройства (вне Failover-качелей) */
  server?: string | null
}

export interface WhitelistConfig {
  enabled: boolean
  auto_by_failover?: boolean
  strategy?: WhitelistStrategy
  target_server?: string | null
  follow_failover: boolean
  excluded_devices?: string[]
  devices: WhitelistDevice[]
  gaming_suspended?: boolean
  custom_domains: string[]
  proxy_catalog_domains?: string[]
}

export interface WhitelistStatusResponse {
  enabled: boolean
  auto_by_failover: boolean
  strategy: WhitelistStrategy
  target_server?: string | null
  follow_failover: boolean
  excluded_devices: string[]
  devices: WhitelistDevice[]
  gaming_suspended: boolean
  custom_domains: string[]
  proxy_catalog_domains?: string[]
  domestic_catalog_count: number
  active_server?: string
  is_bs_server?: boolean
  whitelist_servers?: string[]
  whitelist_providers?: string[]
}

export interface WhitelistCatalogItem {
  domain: string
  category: string
  name?: string
  description?: string
}

export interface WhitelistCatalogResponse {
  total: number
  domains: string[]
  categories: Record<string, string[]>
  items?: WhitelistCatalogItem[]
}

// ============================================================================
// VK-туннель (VK-turn)
// ============================================================================

export type VkTurnPhase =
  | 'disabled'
  | 'not_installed'
  | 'starting'
  | 'connecting'
  | 'reconnecting'
  | 'stopping'
  | 'authorizing'
  | 'solving_captcha'
  | 'connected'
  | 'degraded'
  | 'captcha_required'
  | 'link_invalid'
  | 'auth_failed'
  | 'auth_required'
  | 'server_unreachable'
  | 'crashed'
  | 'backoff'

export interface VkTurnProfile {
  id: string
  name: string
  peer: string
  has_password: boolean
  power: number
  threads_limit?: number | null
  has_token: boolean
  sub_uuid?: string | null
  subscription_url?: string | null
  cert_fingerprint?: string | null
}

export interface VkTurnSubscription {
  id: string
  url: string
  title: string
  last_updated?: number | null
  node_count: number
  auto_apply_hashes: boolean
}

export interface VkTurnSubscriptionSummary {
  subscription_id: string
  title: string
  added: number
  updated: number
  removed: number
  skipped: number
  hashes_applied: boolean
  active_switched: boolean
  stopped_no_profiles: boolean
}

export interface VkTurnStatus {
  arch?: string
  core_supported?: boolean
  unsupported_reason?: string | null
  installed: boolean
  core_version: string
  core_update_required?: boolean
  phase: VkTurnPhase
  pid?: number | null
  connected_streams: number
  target_streams: number
  bytes_up: number
  bytes_down: number
  links_count: number
  /** Ссылки для показа: хеш звонка обрезан */
  links: string[]
  max_links: number
  restarts: number
  last_error?: string | null
  error_source?: 'csqtt' | 'vk' | 'network' | null
  error_reason?: string | null
  enabled: boolean
  peer: string
  has_password: boolean
  /** Режим авторизации: "oauth" | "manual" | "token" */
  auth_mode?: string
  /** Флаг наличия сохранённого токена VK */
  has_token?: boolean
  vk_token_present?: boolean
  has_profile_token?: boolean
  vk_token_verified?: boolean
  /** Маскированный токен VK (vk1.a.***) */
  vk_token?: string | null
  /** ID авторизованного пользователя VK */
  vk_user_id?: number | null
  /** Отображаемое имя пользователя VK */
  vk_user_name?: string | null
  /** Уникальный UUID v4 устройства для VK API / auto_js */
  device_id?: string
  /** Пользователь принял предупреждение о риске ограничений аккаунта VK */
  ban_disclaimer_accepted?: boolean
  /** Разрешить перераспределение воркеров при нехватке хешей */
  allow_hash_redistribution?: boolean
  /** Строгое соблюдение числа воркеров (--exact-workers) */
  exact_workers?: boolean
  /** Дополнительные потоки рантайма (--runtime-threads) */
  extra_threads?: boolean
  /** ID текущего активного профиля */
  active_profile_id?: string | null
  /** Профили серверов VK-туннеля (пароли и токены маскированы) */
  profiles?: VkTurnProfile[]
  /** Подписки focsq */
  subscriptions?: VkTurnSubscription[]
  /** Разрешить незашифрованный HTTP для подписок */
  allow_insecure_http_sub?: boolean
  /** Внутренняя доменная маршрутизация ядра focsq */
  domain_routing?: boolean
  exclude_ru_zones?: boolean
  template_domains?: boolean
  domain_whitelist?: boolean
  direct_domains?: string
  /** Внутренняя IP-маршрутизация ядра focsq */
  ip_routing?: boolean
  ip_whitelist?: boolean
  direct_ips?: string
  core_upstream?: string
  core_upstream_commit?: string
  /** Сервер csqtt выдал адрес туннеля и интерфейс передан клиенту — трафик Mihomo идёт в туннель */
  tunnel_ready: boolean
  /** Адрес роутера внутри туннеля (выдаёт сервер csqtt) */
  tunnel_ip?: string | null
  tunnel_dns?: string | null
  /** TUN-интерфейс туннеля на роутере */
  interface: string
  /** PEER-порт сервера csqtt по умолчанию */
  default_port: number
  /** Режим транспорта TURN: auto (UDP с автопереходом на TCP), udp или tcp */
  turn_transport?: 'auto' | 'udp' | 'tcp'
  /** Фактически активный сейчас транспорт TURN (udp или tcp) */
  active_transport?: 'udp' | 'tcp'
  /** Число потоков с успешным DTLS-SRTP рукопожатием */
  dtls_ok_streams?: number
  /** Число потоков, откатившихся с DTLS на обычный WRAP-SRTP */
  dtls_fallback_streams?: number
  /** Распределение активных потоков по WAN-каналам (fwmark -> число потоков) */
  wan_streams?: Record<string, number>
  /** Режим авторизации VK в csqtt: "vkcalls" | "legacy" | "auto_js" */
  vk_auth_mode?: 'vkcalls' | 'legacy' | 'auto_js' | string
  /** Режим хэша звонка VK: "auto" | "auto_js" | "manual" */
  vk_hash_mode?: 'auto' | 'auto_js' | 'manual' | string
  /** Режим SRTP: "auto" | "dtls-srtp" | "wrap-srtp" */
  srtp_mode?: 'auto' | 'dtls-srtp' | 'wrap-srtp' | string
  /** Режим обфускации трафика: "audio" | "video" | "unified" */
  obfs_mode?: 'audio' | 'video' | 'unified' | string
  /** TLS-отпечаток браузера для VK API */
  fingerprint?: 'chrome' | 'firefox' | 'safari' | 'edge' | 'opera' | string
  /** Подсеть TURN: "" (автовыбор) или ID из turn_subnets */
  turn_subnet?: string
  /** Список доступных подсетей TURN */
  turn_subnets?: Array<{ id: string; title: string; cidr: string; count: number }>
  /** Пользовательские IP TURN-серверов (строка через запятую) */
  custom_turn_ips?: string
  /** Включён ли Gooby */
  gooby_enabled?: boolean
  /** Стратегия Gooby: "current" | "gentle" | "extended" */
  gooby_strategy?: 'current' | 'gentle' | 'extended' | string
  /** Отпечаток сертификата сервера (SHA-256 hex) */
  server_cert_fingerprint?: string
  /** Поддерживается ли пиннинг сертификата текущим ядром csqtt */
  server_cert_fingerprint_supported?: boolean
  /** Список client_id */
  client_ids?: string[]
  /** Наличие сохранённого vk_js_bootstrap */
  has_vk_js_bootstrap?: boolean
  /** Текущий этап/прогресс запуска ядра */
  startup_progress?: string | null
  /** Скорость передачи туннеля (байт/с) из __CSQTT_TRAFFIC__ */
  traffic_tx_bps?: number
  /** Скорость приёма туннеля (байт/с) из __CSQTT_TRAFFIC__ */
  traffic_rx_bps?: number
  /** Опциональное авто-снижение потоков до 4 в простое */
  idle_auto_scale?: boolean
  /** Активно ли сейчас снижение потоков в простое */
  idle_scaled_down?: boolean
  /** Подозрение на шейпинг TCP (< 3 Мбит/с без Gooby) */
  tcp_shaping_suspect?: boolean
  /** Потребление RAM (VmRSS, кБ) дочернего процесса */
  rss_kb?: number | null
  /** Unix timestamp окончания паузы circuit-breaker */
  circuit_breaker_until?: number | null
  /** Фоновая установка компонента (ядра) */
  install?: VkTurnCoreInstall
}

export interface VkTurnCoreInstall {
  running: boolean
  downloaded: number
  total?: number | null
  error?: string | null
}

export interface VkTurnConfigPayload {
  enabled?: boolean
  /** IP или домен сервера csqtt, можно с портом (по умолчанию 46000) */
  peer?: string
  /** Пароль подключения; пустая строка — оставить прежний */
  password?: string
  links?: string[]
  streams?: number
  /** Новая основная ссылка: встаёт первой, запасные сохраняются */
  primary_link?: string
  /** Добавить запасную ссылку без дублей */
  append_link?: string
  /** Удалить ссылку по индексу */
  remove_link_index?: number
  auth_mode?: string
  vk_token?: string
  profile_token?: string
  vk_user_id?: number
  vk_user_name?: string
  turn_transport?: 'auto' | 'udp' | 'tcp' | string
  vk_auth_mode?: string
  vk_hash_mode?: string
  srtp_mode?: string
  obfs_mode?: string
  fingerprint?: string
  turn_subnet?: string
  custom_turn_ips?: string
  gooby_enabled?: boolean
  gooby_strategy?: string
  server_cert_fingerprint?: string
  client_ids?: string[]
  vk_js_bootstrap?: string
  ban_disclaimer_accepted?: boolean
  allow_hash_redistribution?: boolean
  exact_workers?: boolean
  extra_threads?: boolean
  allow_insecure_http_sub?: boolean
  domain_routing?: boolean
  exclude_ru_zones?: boolean
  template_domains?: boolean
  domain_whitelist?: boolean
  direct_domains?: string
  ip_routing?: boolean
  ip_whitelist?: boolean
  direct_ips?: string
  idle_auto_scale?: boolean
}

export interface VkTurnActionResponse {
  output?: string
  message?: string
  success?: boolean
  delay_ms?: number
  [key: string]: unknown
}


export type MultiWanWeightMode = 'auto' | 'manual'
export type MultiWanKind = 'modem' | 'wisp' | 'ethernet'
export type MultiWanChannelState = 'online' | 'offline' | 'standby' | 'quarantine'

export interface MultiWanChannelStatus {
  rci_id: string
  name: string
  kind: MultiWanKind
  linux_iface: string
  ipv4: string
  gateway: string
  slot: number
  table_id: number
  fwmark_hex: string
  enabled: boolean
  state: MultiWanChannelState
  flapping: boolean
  rx_mbps: number
  tx_mbps: number
  rtt_ms: number | null
  loss_pct: number
  manual_weight: number
  effective_weight: number
  probe_reason?: string | null
  vk_streams?: number | null
  vk_excluded?: boolean
}

export interface MultiWanStatus {
  enabled: boolean
  mode: MultiWanWeightMode
  single_ip_subscriptions: boolean
  active_count: number
  total_rx_mbps: number
  total_tx_mbps: number
  wan_marks_spec: string
  gateway_collision_warning?: string | null
  last_reconcile_ts: number
  last_error: string | null
  channels: MultiWanChannelStatus[]
}

export interface MultiWanChannelConfig {
  rci_id: string
  weight: number
  enabled: boolean
}

export interface MultiWanConfig {
  enabled: boolean
  mode: MultiWanWeightMode
  single_ip_subscriptions: boolean
  channels: MultiWanChannelConfig[]
}

export interface WanBenchResult {
  rci_id: string
  name: string
  linux_iface: string
  max_mbps: number
  cpu_max_core_pct: number
  recommended_weight: number
}

export interface DirectBenchResult {
  total_mbps: number
  per_wan_mbps: Record<string, number>
  sum_of_singles_mbps: number
  efficiency_pct: number
  cpu_avg_pct: number
  cpu_max_core_pct: number
}

export interface VkStepBenchResult {
  label: string
  links_count: number
  streams: number
  extra_threads: boolean
  allow_hash_redistribution: boolean
  connected_streams: number
  csq0_mbps: number
  wan_sum_mbps: number
  per_wan_mbps: Record<string, number>
  cpu_avg_pct: number
  cpu_max_core_pct: number
  rx_drops: number
  tx_drops: number
  is_baseline: boolean
  is_best: boolean
}

export interface AutoTuneRecommendation {
  weights: MultiWanChannelConfig[]
  vk_links_count?: number | null
  vk_streams?: number | null
  vk_extra_threads?: boolean | null
  vk_allow_hash_redistribution?: boolean | null
  vk_baseline_mbps?: number | null
  vk_best_mbps?: number | null
  direct_total_mbps?: number | null
  summary: string
}

export interface AutoTuneStatus {
  running: boolean
  generation: number
  stage: string
  progress_pct: number
  current_step_label: string
  started_ts: number
  finished_ts?: number | null
  elapsed_secs: number
  auto_apply: boolean
  applied: boolean
  log_lines: string[]
  per_wan: WanBenchResult[]
  direct_result?: DirectBenchResult | null
  vk_steps: VkStepBenchResult[]
  recommendation?: AutoTuneRecommendation | null
  error?: string | null
}

// ==================== Zero-Visit Fleet Control Plane ====================

export interface FleetConfig {
  enabled: boolean
  manifest_urls: string[]
  trusted_keys: Record<string, string>
  client_id: string
  sealed: boolean
  managed_usb_profile: boolean
  managed_providers: string[]
  managed_vkturn_subscriptions: string[]
}

export interface FleetAppliedBinary {
  version: string
  core_tag?: string | null
  sha256: string
}

export interface FleetStatus {
  enabled: boolean
  sealed: boolean
  managed_usb_profile: boolean
  client_id: string
  manifest_urls: string[]
  trusted_key_ids: string[]
  managed_providers: string[]
  last_version: number
  last_ok_at: number
  last_checked_at: number
  last_error?: string | null
  client_status: 'active' | 'paused_unpaid'
  client_message?: string | null
  support_phone?: string | null
  applied_binaries: Record<string, FleetAppliedBinary>
  bad_versions: number[]
  poll_min_minutes: number
  poll_max_minutes: number
}
