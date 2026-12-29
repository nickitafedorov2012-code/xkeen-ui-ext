#!/bin/sh
# XKeen Route — установочный скрипт для Entware (Keenetic/Netcraze)
# Рекомендуемый способ установки (с проверкой):
#   curl -fsSL --proto '=https' -o setup.sh https://raw.githubusercontent.com/nickitafedorov2012-code/xkeen-ui-ext/main/setup.sh
#   sh setup.sh
# Бета:      sh setup.sh beta
# Удаление:  sh setup.sh uninstall            (конфиги сохраняются)
# Удаление полностью (с конфигами):
#            sh setup.sh uninstall purge

export PATH="/opt/sbin:/opt/bin:/usr/sbin:/usr/bin:/sbin:/bin:$PATH"
set -u

GREEN=$(printf '\033[32m')
RED=$(printf '\033[31m')
NC=$(printf '\033[0m')

BIN="/opt/sbin/xkeen-route"
CONF_DIR="/opt/etc/xkeen-route"
INIT="/opt/etc/init.d/S99xkeen-route"

REPO="nickitafedorov2012-code/xkeen-ui-ext"

BETA=false
LITE="${LITE:-false}"
ACTION="install"
UNINSTALL_MODE=""
case "${1:-}" in
  beta) BETA=true ;;
  lite) LITE=true ;;
  uninstall)
    ACTION="uninstall"
    [ "${2:-}" = "purge" ] && UNINSTALL_MODE="purge"
    ;;
esac

msg() { printf "%b\n" "$1"; }

disable_ipv6() {
  msg "${GREEN}🌐 Отключение IPv6 (KeeneticOS + XKeen)...${NC}"
  if command -v ndmc >/dev/null 2>&1; then
    _cfg=$(ndmc -c "show running-config" 2>/dev/null)
    _cmds=$(printf '%s\n' "$_cfg" | awk '
      /^interface / { iface=$2 }
      /^!/ { iface="" }
      iface != "" && /^[[:space:]]+ipv6 address/ { print "interface " iface " no ipv6 address" }
      iface != "" && /^[[:space:]]+ipv6 prefix/ { print "interface " iface " no ipv6 prefix" }
      iface != "" && /^[[:space:]]+ipv6cp$/ { print "interface " iface " no ipv6cp" }
      /^ipv6 subnet / { print "no ipv6 subnet " $3 }
    ')
    if [ -n "$_cmds" ]; then
      printf '%s\n' "$_cmds" | while IFS= read -r _ndm_cmd; do
        [ -n "$_ndm_cmd" ] && ndmc -c "$_ndm_cmd" >/dev/null 2>&1 || true
      done
      ndmc -c "system configuration save" >/dev/null 2>&1 || true
    fi
  fi
  for _f in /opt/etc/init.d/S*xkeen*; do
    [ -f "$_f" ] && sed -i 's/ipv6_support="[a-z]*"/ipv6_support="off"/' "$_f" 2>/dev/null || true
  done
  if [ -x /opt/sbin/xkeen ]; then
    /opt/sbin/xkeen -ipv6 off </dev/null >/dev/null 2>&1 || true
  fi
  sysctl -w net.ipv6.conf.default.disable_ipv6=1 >/dev/null 2>&1 || true
  for _dir in /proc/sys/net/ipv6/conf/*; do
    [ -d "$_dir" ] || continue
    _iface="${_dir##*/}"
    case "$_iface" in
      all|ezcfg0|t2s*) continue ;;
      *) [ -f "$_dir/disable_ipv6" ] && echo 1 > "$_dir/disable_ipv6" 2>/dev/null || true ;;
    esac
  done
}

get_arch() {
  OPKG_BIN=$(command -v opkg 2>/dev/null || echo /opt/bin/opkg)
  OPKG_ARCH=""
  if [ -x "$OPKG_BIN" ]; then
    OPKG_ARCH=$("$OPKG_BIN" print-architecture 2>/dev/null)
  fi
  case "$OPKG_ARCH" in
    *aarch64*) echo 'arm64-v8a'; return 0 ;;
    *mips32le*|*mipsel*) echo 'mipsel'; return 0 ;;
    *mips32*|*mips*)     echo 'mips'; return 0 ;;
    *armv7*|*cortex-a9*|*cortex-a7*|*arm_*) echo 'armv7-v7a'; return 0 ;;
  esac

  UNAME_ARCH=$(uname -m 2>/dev/null)
  case "$UNAME_ARCH" in
    aarch64|arm64) echo 'arm64-v8a' ;;
    armv7*|armv6*|arm*) echo 'armv7-v7a' ;;
    mipsel|mipsle) echo 'mipsel' ;;
    mips*)
      ELF_PROBE="/opt/bin/busybox"
      [ -r "$ELF_PROBE" ] || ELF_PROBE="/bin/sh"
      EI_DATA=$(od -t x1 -j 5 -N 1 "$ELF_PROBE" 2>/dev/null | awk 'NR==1{print $2}')
      if [ -z "$EI_DATA" ]; then
        EI_DATA=$(hexdump -s 5 -n 1 -e '"%02x"' "$ELF_PROBE" 2>/dev/null)
      fi
      if [ "$EI_DATA" = "02" ]; then
        echo 'mips'
      else
        echo 'mipsel'
      fi
      ;;
    *) msg "${RED} ❌ Не удалось определить архитектуру${NC}"; exit 1 ;;
  esac
}

download_url() {
  # Через API: первый browser_download_url в списке релизов = самый свежий.
  # (прямой /releases/latest/download ненадёжен: «latest» может не иметь ассета)
  # busybox grep не умеет -m1 — берём head -1.
  du_candidates=""
  case "$ARCH" in
    mipsel|mips32le) du_candidates="mipsel mips32le" ;;
    mips|mips32)     du_candidates="mips mips32" ;;
    armv7-v7a|armv7) du_candidates="armv7-v7a armv7" ;;
    *)               du_candidates="$ARCH" ;;
  esac

  du_prefix="xkeen-route-"
  [ "$LITE" = "true" ] && du_prefix="xkeen-route-lite-"

  du_api_url="https://api.github.com/repos/$REPO/releases/latest"
  [ "$BETA" = "true" ] && du_api_url="https://api.github.com/repos/$REPO/releases"
  du_releases_json=$(curl -fsSL --proto '=https' --max-time 15 "$du_api_url" 2>/dev/null || true)
  if [ "$BETA" = "false" ] && { [ -z "$du_releases_json" ] || echo "$du_releases_json" | grep -q '"message": "Not Found"'; }; then
    # Fallback to /releases list, but keep ONLY non-prerelease entries when BETA=false
    du_all_json=$(curl -fsSL --proto '=https' --max-time 15 "https://api.github.com/repos/$REPO/releases" 2>/dev/null || true)
    du_releases_json=$(printf '%s\n' "$du_all_json" | awk '
      /"prerelease"[[:space:]]*:/ { is_pre = ($0 ~ /true/) }
      /"browser_download_url"/ { if (!is_pre) print }
    ')
  elif [ -z "$du_releases_json" ] || echo "$du_releases_json" | grep -q '"message": "Not Found"'; then
    du_releases_json=$(curl -fsSL --proto '=https' --max-time 15 "https://api.github.com/repos/$REPO/releases" 2>/dev/null || true)
  fi
  for cand in $du_candidates; do
    du_url=$(printf '%s\n' "$du_releases_json" | grep '"browser_download_url".*'"${du_prefix}${cand}"'"' | head -1 | cut -d '"' -f4 || true)
    if [ -n "$du_url" ]; then
      echo "$du_url"
      return 0
    fi
  done
}

do_install() {
  ARCH=$(get_arch) || return 1
  msg "${GREEN}ℹ️ Архитектура: $ARCH${NC}"

  DOWNLOAD_URL=$(download_url)
  [ -z "$DOWNLOAD_URL" ] && { msg "${RED} ❌ Не удалось определить ссылку загрузки${NC}"; return 1; }

  # Валидация URL загрузки (AUD-29): только официальный HTTPS-релиз репозитория без управляющих символов
  case "$DOWNLOAD_URL" in
    "https://github.com/${REPO}/releases/download/"*) ;;
    *)
      msg "${RED} ❌ Недоверенный или некорректный URL загрузки: $DOWNLOAD_URL${NC}"
      return 1
      ;;
  esac
  if ! printf '%s\n' "$DOWNLOAD_URL" | grep -qE '^[A-Za-z0-9._~:/?#@!$&()*+,;=%-]+$'; then
    msg "${RED} ❌ URL загрузки содержит недопустимые символы${NC}"
    return 1
  fi

  msg "${GREEN}⬇️ Загрузка бинарника...${NC}"
  # Проверяем наличие CA-сертификатов в Entware
  if [ ! -f /opt/etc/ssl/certs/ca-certificates.crt ] && which opkg >/dev/null 2>&1; then
    opkg update >/dev/null 2>&1
    opkg install ca-bundle ca-certificates >/dev/null 2>&1
  fi

  # Прямая загрузка только по HTTPS с github.com (без недоверенных прокси-зеркал)
  OK=0
  msg "${NC}   загрузка с github.com (до 60 сек)...${NC}"
  rm -f "$BIN.tmp" "$BIN.tmp.sha256"
  if curl -fsSL --proto '=https' --max-time 60 --connect-timeout 10 "$DOWNLOAD_URL" -o "$BIN.tmp" </dev/null; then
    if [ -f "$BIN.tmp" ] && [ "$(wc -c < "$BIN.tmp")" -gt 1000000 ]; then
      OK=1
    fi
  fi

  if [ "$OK" = 1 ]; then
    # Обязательная проверка SHA-256 контрольной суммы (AUDIT-084 / AUD-29)
    SHA_URL="${DOWNLOAD_URL}.sha256"
    curl -fsSL --proto '=https' --max-time 15 "${SHA_URL}" -o "$BIN.tmp.sha256" 2>/dev/null
    if [ ! -s "$BIN.tmp.sha256" ] || ! which sha256sum >/dev/null 2>&1; then
      msg "${RED} ❌ Не удалось получить контрольную сумму SHA-256 или отсутствует sha256sum${NC}"
      rm -f "$BIN.tmp" "$BIN.tmp.sha256"
      return 1
    fi
    EXPECTED_SHA=$(awk '{print $1}' "$BIN.tmp.sha256")
    rm -f "$BIN.tmp.sha256"
    if [ ${#EXPECTED_SHA} -ne 64 ] || [ -n "$(echo "$EXPECTED_SHA" | tr -d '0-9a-fA-F')" ]; then
      msg "${RED} ❌ Некорректный формат SHA-256 контрольной суммы${NC}"
      rm -f "$BIN.tmp"
      return 1
    fi
    ACTUAL_SHA=$(sha256sum "$BIN.tmp" | awk '{print $1}')
    if [ "$EXPECTED_SHA" != "$ACTUAL_SHA" ]; then
      msg "${RED} ❌ Ошибка проверки целостности SHA-256:${NC}"
      msg "${RED}    Ожидалось: $EXPECTED_SHA${NC}"
      msg "${RED}    Получено:  $ACTUAL_SHA${NC}"
      rm -f "$BIN.tmp"
      return 1
    fi
    msg "${GREEN}✅ Контрольная сумма SHA-256 проверена успешно${NC}"

    # Проверка ELF-заголовка (\x7fELF)
    ELF_MAGIC=$(head -c 4 "$BIN.tmp" 2>/dev/null)
    if [ "$ELF_MAGIC" != "$(printf '\x7fELF')" ]; then
      msg "${RED} ❌ Загруженный файл поврежден или не является корректным ELF-бинарником${NC}"
      rm -f "$BIN.tmp"
      return 1
    fi
    # Резервная копия работающего бинарника для отката при сбое create-init
    HAS_BIN_BAK=0
    if [ -f "$BIN" ]; then
      if cp -f "$BIN" "$BIN.bak" 2>/dev/null; then
        HAS_BIN_BAK=1
      fi
    fi
    if ! chmod +x "$BIN.tmp" || ! mv -f "$BIN.tmp" "$BIN"; then
      msg "${RED} ❌ Ошибка установки бинарника${NC}"
      rm -f "$BIN.tmp"
      [ "$HAS_BIN_BAK" = "1" ] && mv -f "$BIN.bak" "$BIN" 2>/dev/null || true
      return 1
    fi
  else
    msg "${RED} ❌ Не удалось загрузить бинарник${NC}"
    rm -f "$BIN.tmp"
    return 1
  fi

  msg "${GREEN}🧩 Init-скрипт и Watchdog...${NC}"
  if ! "$BIN" create-init; then
    msg "${RED} ❌ Ошибка создания init — откат предыдущего бинарника${NC}"
    if [ "$HAS_BIN_BAK" = "1" ] && [ -f "$BIN.bak" ]; then
      mv -f "$BIN.bak" "$BIN" 2>/dev/null || true
    fi
    return 1
  fi
  rm -f "$BIN.bak"

  mkdir -p "$CONF_DIR"

  disable_ipv6

  # Резервный watchdog: start идемпотентен и заодно восстанавливает XKeen/Mihomo.
  if which crontab >/dev/null 2>&1; then
    _cron_err=""
    _cron_tmp="/tmp/xkeen-route-cron.$$"
    if crontab -l > "$_cron_tmp" 2>/tmp/xkeen-route-cron.err.$$; then
      _cron_ok=1
    else
      _cron_err=$(cat /tmp/xkeen-route-cron.err.$$ 2>/dev/null || true)
      case "$_cron_err" in
        *"no crontab"*|*"can't open"*|"") _cron_ok=1; : > "$_cron_tmp" ;;
        *) _cron_ok=0 ;;
      esac
    fi
    rm -f /tmp/xkeen-route-cron.err.$$
    if [ "$_cron_ok" = "1" ]; then
      (grep -v 'xkeen-route' "$_cron_tmp" || true; echo "*/5 * * * * /opt/etc/init.d/S99xkeen-route start >/dev/null 2>&1") | crontab - || true
    else
      msg "${RED} ⚠️ Не удалось прочитать текущий crontab — пропускаем обновление cron${NC}"
    fi
    rm -f "$_cron_tmp"
  fi

  msg "${GREEN}🚀 Запуск...${NC}"
  if [ -f "$INIT" ]; then
    sh "$INIT" restart
  else
    "$BIN" -p 1001 &
  fi

  IP=$(ip -4 addr show br0 2>/dev/null | grep -o 'inet [0-9.]*' | cut -d' ' -f2 | cut -d/ -f1)
  msg "${GREEN}✅ XKeen Route установлен: http://${IP:-<router-ip>}:1001${NC}"
  msg "   Порт/настройки: $CONF_DIR/config.json"
  msg "   Управление: sh $INIT start|stop|restart|status"
}

do_uninstall() {
  PURGE="${1:-}"
  msg "${GREEN}🛑 Остановка сервиса...${NC}"
  [ -f "$INIT" ] && sh "$INIT" stop 2>/dev/null || true
  rm -f "$INIT" "$BIN" "$BIN.bak"
  if which crontab >/dev/null 2>&1; then
    _cron_tmp="/tmp/xkeen-route-cron.$$"
    if crontab -l > "$_cron_tmp" 2>/dev/null; then
      _cron_filtered=$(grep -v 'xkeen-route' "$_cron_tmp" || true)
      if [ -n "$_cron_filtered" ]; then
        printf '%s\n' "$_cron_filtered" | crontab - || true
      else
        crontab -r 2>/dev/null || printf '' | crontab - 2>/dev/null || true
      fi
    fi
    rm -f "$_cron_tmp"
  fi
  if [ "$PURGE" = "purge" ]; then
    rm -rf "$CONF_DIR"
    msg "${GREEN}✅ XKeen Route полностью удалён (бинарь, init-скрипт, конфиги).${NC}"
  else
    msg "${GREEN}✅ XKeen Route удалён (бинарь и init-скрипт).${NC}"
    msg "   Конфиг сохранён: $CONF_DIR (удалить вручную или переустановить с purge)."
  fi
}

# Меню (как в XKeen-UI): баннер + выбор действия.
# Через curl|sh читаем выбор с /dev/tty; если tty нет — ставим без вопросов.

get_status() {
  if [ -x "$BIN" ] && [ -f "$INIT" ]; then
    VER=$("$BIN" version 2>/dev/null | grep -o 'v[0-9.]*' | head -1)
    if sh "$INIT" status 2>/dev/null | grep -q alive; then
      echo "статус: запущена ${VER:-}"
    else
      echo "статус: установлена ${VER:-}, но не запущена"
    fi
  else
    echo "статус: не установлена"
  fi
}

show_menu() {
  CLEAR=$(printf '\033[2J')
  HOME_C=$(printf '\033[H')
  printf "%s%s" "${CLEAR}" "${HOME_C}"
  cat <<'EOF'
  __  __ __                       __  __ ____
 | |/ / / //_/___   ___   ____      / / / //  _/
 |   / / ,<  / _ \ / _ \ / __ \    / / / / / /
 /   | / /| |/  __//  __// / / /   / /_/ /_/ /
/_/|_|/_/ |_|\___/ \___//_/ /_/    \____//___/
EOF
  printf "\n%s\n" "$(get_status)"
  printf "Архитектура: %s\n" "$(get_arch)"
  printf "\nДобро пожаловать! Выберите действие:\n"
  printf "  1. Установить/переустановить\n"
  printf "  2. Обновить\n"
  printf "  3. Удалить\n"
  printf "\n  0. Выйти\n\n"
}

if [ "$ACTION" = "install" ] && [ "$BETA" = false ] && [ "$LITE" != "true" ]; then
  if [ -t 0 ] || [ -e /dev/tty ]; then
    show_menu
    printf ">: "
    if [ -t 0 ]; then
      read -r response
    else
      read -r response < /dev/tty
    fi
    case "$response" in
      1|"") do_install ;;
      2) do_install ;;
      3) do_uninstall "" ;;
      0) exit 0 ;;
      *) msg "${RED} ❌ Неверный выбор.${NC}"; exit 1 ;;
    esac
  else
    do_install
  fi
else
  case "$ACTION" in
    uninstall) do_uninstall "$UNINSTALL_MODE" ;;
    *) do_install ;;
  esac
fi
