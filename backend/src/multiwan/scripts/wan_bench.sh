#!/bin/sh
# XKeen Route — Multi-WAN & Tunnel Speed Benchmark Script (POSIX / BusyBox ash compatible)
# Measures real throughput via kernel interface counters (/sys/class/net/*/statistics/rx_bytes)
# and per-core CPU utilization (/proc/stat) while running N parallel curl streams.
#
# Output: single-line JSON on stdout.

IFACE=""
IFACES=""
CONC=8
DUR=8
URLS="https://cachefly.cachefly.net/100mb.test,https://mirror.yandex.ru/ubuntu-releases/24.04.2/ubuntu-24.04.2-live-server-amd64.iso,https://mirror.yandex.ru/centos-stream/9-stream/BaseOS/x86_64/iso/CentOS-Stream-9-latest-x86_64-boot.iso"

while [ $# -gt 0 ]; do
  case "$1" in
    --iface) IFACE="$2"; shift 2 ;;
    --ifaces) IFACES="$2"; shift 2 ;;
    --conc) CONC="$2"; shift 2 ;;
    --duration) DUR="$2"; shift 2 ;;
    --urls) URLS="$2"; shift 2 ;;
    *) shift ;;
  esac
done

[ -z "$CONC" ] && CONC=8
[ -z "$DUR" ] && DUR=8

PIDS=""
cleanup() {
  if [ -n "$PIDS" ]; then
    for p in $PIDS; do
      kill "$p" 2>/dev/null
    done
    wait 2>/dev/null
  fi
}
trap cleanup EXIT INT TERM

# Pick first reachable URL (quick 4s probe, fallback to first in list)
PICKED_URL=""
OLD_IFS="$IFS"
IFS=","
for u in $URLS; do
  [ -z "$u" ] && continue
  if [ -n "$IFACE" ]; then
    CODE=$(curl -sS --interface "$IFACE" --max-time 4 -o /dev/null -w "%{http_code}" -r 0-65535 "$u" 2>/dev/null)
  else
    CODE=$(curl -sS --max-time 4 -o /dev/null -w "%{http_code}" -r 0-65535 "$u" 2>/dev/null)
  fi
  case "$CODE" in
    200|206)
      PICKED_URL="$u"
      break
      ;;
  esac
done
IFS="$OLD_IFS"

if [ -z "$PICKED_URL" ]; then
  PICKED_URL=$(printf "%s" "$URLS" | cut -d',' -f1)
fi

read_rx() {
  cat "/sys/class/net/$1/statistics/rx_bytes" 2>/dev/null || echo 0
}
read_rx_drop() {
  cat "/sys/class/net/$1/statistics/rx_dropped" 2>/dev/null || echo 0
}
read_tx_drop() {
  cat "/sys/class/net/$1/statistics/tx_dropped" 2>/dev/null || echo 0
}
read_cpu_cores() {
  awk '/^cpu[0-9]+ / {print $1,$2,$3,$4,$5,$6,$7,$8}' /proc/stat 2>/dev/null
}

# Build deduplicated list of tracked WAN interfaces
WAN_LIST=""
OLD_IFS="$IFS"
IFS=","
for w in $IFACES; do
  [ -n "$w" ] && [ -d "/sys/class/net/$w" ] && WAN_LIST="$WAN_LIST $w"
done
IFS="$OLD_IFS"

# Capture baseline counters
SNAP0=""
for w in $WAN_LIST; do
  SNAP0="$SNAP0 $w:$(read_rx "$w")"
done

TGT0=0
DRP0_RX=0
DRP0_TX=0
if [ -n "$IFACE" ] && [ -d "/sys/class/net/$IFACE" ]; then
  TGT0=$(read_rx "$IFACE")
  DRP0_RX=$(read_rx_drop "$IFACE")
  DRP0_TX=$(read_tx_drop "$IFACE")
fi

CPU_START=$(read_cpu_cores)
T1=$(date +%s)

i=1
while [ "$i" -le "$CONC" ]; do
  if [ -n "$IFACE" ]; then
    curl -sS --interface "$IFACE" --max-time "$DUR" -o /dev/null "$PICKED_URL" 2>/dev/null &
  else
    curl -sS --max-time "$DUR" -o /dev/null "$PICKED_URL" 2>/dev/null &
  fi
  PIDS="$PIDS $!"
  i=$((i + 1))
done
wait $PIDS 2>/dev/null
PIDS=""

T2=$(date +%s)
CPU_END=$(read_cpu_cores)

SNAP1=""
for w in $WAN_LIST; do
  SNAP1="$SNAP1 $w:$(read_rx "$w")"
done

TGT1=0
DRP1_RX=0
DRP1_TX=0
if [ -n "$IFACE" ] && [ -d "/sys/class/net/$IFACE" ]; then
  TGT1=$(read_rx "$IFACE")
  DRP1_RX=$(read_rx_drop "$IFACE")
  DRP1_TX=$(read_tx_drop "$IFACE")
fi

DT=$((T2 - T1))
[ "$DT" -lt 1 ] && DT=1

# Compute CPU avg & max core pct via awk
CPU_STATS=$(awk -v cs="$CPU_START" -v ce="$CPU_END" '
BEGIN {
  n1 = split(cs, l1, "\n");
  n2 = split(ce, l2, "\n");
  for (i = 1; i <= n1; i++) {
    split(l1[i], a, " ");
    if (a[1] == "") continue;
    s_tot[a[1]] = a[2]+a[3]+a[4]+a[5]+a[6]+a[7]+a[8];
    s_idl[a[1]] = a[5];
  }
  cnt = 0; sum = 0; mx = 0;
  for (i = 1; i <= n2; i++) {
    split(l2[i], b, " ");
    if (b[1] == "" || !(b[1] in s_tot)) continue;
    dtot = (b[2]+b[3]+b[4]+b[5]+b[6]+b[7]+b[8]) - s_tot[b[1]];
    didl = b[5] - s_idl[b[1]];
    pct = dtot > 0 ? (dtot - didl) * 100.0 / dtot : 0;
    if (pct < 0) pct = 0;
    if (pct > 100) pct = 100;
    sum += pct;
    if (pct > mx) mx = pct;
    cnt++;
  }
  avg = cnt > 0 ? sum / cnt : 0;
  printf "%.1f %.1f", avg, mx;
}')
CPU_AVG=$(printf "%s" "$CPU_STATS" | awk '{print $1}')
CPU_MAX=$(printf "%s" "$CPU_STATS" | awk '{print $2}')

# Compute per-WAN Mbps and WAN sum (awk float64 with 32-bit u32 wrap-around safety for MIPS/BusyBox ash)
WAN_JSON=""
WAN_SUM_BYTES=0
for w in $WAN_LIST; do
  v0=$(printf "%s" "$SNAP0" | tr ' ' '\n' | awk -F: -v k="$w" '$1==k {print $2; exit}')
  v1=$(printf "%s" "$SNAP1" | tr ' ' '\n' | awk -F: -v k="$w" '$1==k {print $2; exit}')
  [ -z "$v0" ] && v0=0
  [ -z "$v1" ] && v1=0
  db=$(awk -v v0="$v0" -v v1="$v1" 'BEGIN { d = (v1 >= v0) ? (v1 - v0) : ((4294967296.0 - v0) + v1); if (d < 0) d = 0; printf "%.0f", d }')
  WAN_SUM_BYTES=$(awk -v s="$WAN_SUM_BYTES" -v d="$db" 'BEGIN { printf "%.0f", s + d }')
  mbps=$(awk -v b="$db" -v dt="$DT" 'BEGIN { printf "%.2f", (b * 8.0) / (dt * 1000000.0) }')
  if [ -n "$WAN_JSON" ]; then
    WAN_JSON="$WAN_JSON,\"$w\":$mbps"
  else
    WAN_JSON="\"$w\":$mbps"
  fi
done

WAN_SUM_MBPS=$(awk -v b="$WAN_SUM_BYTES" -v dt="$DT" 'BEGIN { printf "%.2f", (b * 8.0) / (dt * 1000000.0) }')

if [ -n "$IFACE" ]; then
  TGT_DB=$(awk -v v0="$TGT0" -v v1="$TGT1" 'BEGIN { d = (v1 >= v0) ? (v1 - v0) : ((4294967296.0 - v0) + v1); if (d < 0) d = 0; printf "%.0f", d }')
  TGT_MBPS=$(awk -v b="$TGT_DB" -v dt="$DT" 'BEGIN { printf "%.2f", (b * 8.0) / (dt * 1000000.0) }')
else
  TGT_MBPS="$WAN_SUM_MBPS"
fi

RX_DROPS=$(awk -v v0="$DRP0_RX" -v v1="$DRP1_RX" 'BEGIN { d = (v1 >= v0) ? (v1 - v0) : ((4294967296.0 - v0) + v1); if (d < 0) d = 0; printf "%.0f", d }')
TX_DROPS=$(awk -v v0="$DRP0_TX" -v v1="$DRP1_TX" 'BEGIN { d = (v1 >= v0) ? (v1 - v0) : ((4294967296.0 - v0) + v1); if (d < 0) d = 0; printf "%.0f", d }')

printf '{"duration_s":%d,"iface":"%s","url":"%s","target_mbps":%s,"wan_sum_mbps":%s,"wan_mbps":{%s},"cpu_avg_pct":%s,"cpu_max_core_pct":%s,"rx_drops":%d,"tx_drops":%d}\n' \
  "$DT" "$IFACE" "$PICKED_URL" "$TGT_MBPS" "$WAN_SUM_MBPS" "$WAN_JSON" "$CPU_AVG" "$CPU_MAX" "$RX_DROPS" "$TX_DROPS"
