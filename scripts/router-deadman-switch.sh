#!/bin/sh
# Dead-Man's Switch для роутера Keenetic (BusyBox ash / Entware):
# Если за заданное время (по умолчанию 60 сек) не получен сигнал отмены (/tmp/xkeen_deadman.cancel),
# автоматически переключает панель XKeen Route обратно на предыдущий рабочий сервер по localhost.
#
# Использование:
#   AUTH_HEADER_FILE=/tmp/xkeen_deadman.auth sh /tmp/router-deadman-switch.sh "<PREV_SERVER_ID>" [TIMEOUT_SEC] [API_PORT]
#   (4-й аргумент [AUTH_HEADER] поддержан для обратной совместимости, но AUTH_HEADER_FILE предпочтителен, чтобы не светить токен в ps)

set -eu
umask 077

PREV_SERVER="${1:-}"
TIMEOUT_SEC="${2:-60}"
API_PORT="${3:-1001}"
AUTH_HEADER="${4:-}"
AUTH_HEADER_FILE="${AUTH_HEADER_FILE:-}"

PID_FILE="/tmp/xkeen_deadman.pid"
CANCEL_FILE="/tmp/xkeen_deadman.cancel"
LOG_FILE="/tmp/xkeen_deadman.log"
CURL_CFG=""

cleanup() {
    [ -n "$CURL_CFG" ] && rm -f "$CURL_CFG" 2>/dev/null || true
    if [ -n "$AUTH_HEADER_FILE" ] && [ ! -L "$AUTH_HEADER_FILE" ]; then
        rm -f "$AUTH_HEADER_FILE" 2>/dev/null || true
    fi
    if [ ! -L "$PID_FILE" ]; then
        rm -f "$PID_FILE" 2>/dev/null || true
    fi
    if [ ! -L "$CANCEL_FILE" ]; then
        rm -f "$CANCEL_FILE" 2>/dev/null || true
    fi
}
trap cleanup EXIT INT TERM

if [ -z "$PREV_SERVER" ]; then
    echo "Usage: $0 <PREV_SERVER_ID> [TIMEOUT_SEC] [API_PORT] [AUTH_HEADER]" >&2
    exit 2
fi

# Валидация числовых параметров
case "$TIMEOUT_SEC" in
    ''|*[!0-9]*)
        echo "Invalid TIMEOUT_SEC: $TIMEOUT_SEC" >&2
        exit 2
        ;;
esac
case "$API_PORT" in
    ''|*[!0-9]*)
        echo "Invalid API_PORT: $API_PORT" >&2
        exit 2
        ;;
esac
if [ "$API_PORT" -lt 1 ] || [ "$API_PORT" -gt 65535 ]; then
    echo "API_PORT out of range: $API_PORT" >&2
    exit 2
fi

# Запрет управляющих символов (\n, \r, \t) в PREV_SERVER, чтобы гарантировать валидный JSON
CLEAN_SERVER=$(printf '%s' "$PREV_SERVER" | tr -d '\n\r\t')
if [ "$CLEAN_SERVER" != "$PREV_SERVER" ]; then
    echo "Invalid control characters in PREV_SERVER" >&2
    exit 2
fi

# Защита от symlink-атак в /tmp
for f in "$PID_FILE" "$CANCEL_FILE" "$LOG_FILE"; do
    if [ -L "$f" ]; then
        echo "Refusing symlink path: $f" >&2
        exit 2
    fi
done

# Чтение AUTH_HEADER из защищённого файла (предпочтительно, без утечки в /proc/<pid>/cmdline)
if [ -z "$AUTH_HEADER" ] && [ -n "$AUTH_HEADER_FILE" ]; then
    if [ -L "$AUTH_HEADER_FILE" ]; then
        echo "Refusing symlink AUTH_HEADER_FILE: $AUTH_HEADER_FILE" >&2
        exit 2
    fi
    if [ -f "$AUTH_HEADER_FILE" ]; then
        AUTH_HEADER=$(tr -d '\r\n' < "$AUTH_HEADER_FILE")
    fi
fi

# Снимаем возможный предыдущий таймер
if [ -f "$PID_FILE" ]; then
    OLD_PID="$(cat "$PID_FILE" 2>/dev/null || true)"
    case "$OLD_PID" in
        ''|*[!0-9]*) OLD_PID="" ;;
    esac
    if [ -n "$OLD_PID" ] && [ "$OLD_PID" != "$$" ]; then
        kill "$OLD_PID" 2>/dev/null || true
    fi
fi

rm -f "$CANCEL_FILE"
echo "$$" > "$PID_FILE"
echo "$(date '+%Y-%m-%d %H:%M:%S') [DEADMAN] Armed for ${TIMEOUT_SEC}s; fallback server: ${PREV_SERVER}" > "$LOG_FILE"

ELAPSED=0
while [ "$ELAPSED" -lt "$TIMEOUT_SEC" ]; do
    if [ -f "$CANCEL_FILE" ]; then
        echo "$(date '+%Y-%m-%d %H:%M:%S') [DEADMAN] Disarmed cleanly at ${ELAPSED}s" >> "$LOG_FILE"
        exit 0
    fi
    sleep 2
    ELAPSED=$((ELAPSED + 2))
done

if [ -f "$CANCEL_FILE" ]; then
    echo "$(date '+%Y-%m-%d %H:%M:%S') [DEADMAN] Disarmed at deadline" >> "$LOG_FILE"
    exit 0
fi

# Экранируем обратный слеш и кавычки в имени сервера для JSON
ESCAPED_SERVER=$(printf '%s' "$PREV_SERVER" | sed 's/\\/\\\\/g; s/"/\\"/g')
PAYLOAD="{\"server_id\":\"${ESCAPED_SERVER}\"}"
URL="http://127.0.0.1:${API_PORT}/api/servers/switch"

echo "$(date '+%Y-%m-%d %H:%M:%S') [DEADMAN] Timeout reached! Rolling back to ${PREV_SERVER}" >> "$LOG_FILE"

ROLLBACK_OK=0

if command -v curl >/dev/null 2>&1; then
    CURL_RC=0
    if [ -n "$AUTH_HEADER" ]; then
        CURL_CFG="/tmp/xkeen_deadman.curl.$$.cfg"
        rm -f "$CURL_CFG"
        ESCAPED_AUTH=$(printf '%s' "$AUTH_HEADER" | sed 's/\\/\\\\/g; s/"/\\"/g')
        printf 'header = "%s"\n' "$ESCAPED_AUTH" > "$CURL_CFG"
        chmod 600 "$CURL_CFG"
        HTTP_OUT=$(curl -sS -m 10 -w "\nHTTP_CODE:%{http_code}" -X POST "$URL" \
            -H "Content-Type: application/json" \
            -H "X-Requested-With: XMLHttpRequest" \
            -K "$CURL_CFG" \
            -d "$PAYLOAD" 2>&1) || CURL_RC=$?
    else
        HTTP_OUT=$(curl -sS -m 10 -w "\nHTTP_CODE:%{http_code}" -X POST "$URL" \
            -H "Content-Type: application/json" \
            -H "X-Requested-With: XMLHttpRequest" \
            -d "$PAYLOAD" 2>&1) || CURL_RC=$?
    fi
    HTTP_CODE=$(printf '%s\n' "$HTTP_OUT" | sed -n 's/^HTTP_CODE://p' | tail -n 1)
    echo "$(date '+%Y-%m-%d %H:%M:%S') [DEADMAN] curl rc=${CURL_RC} http_code=${HTTP_CODE:-unknown} resp=${HTTP_OUT}" >> "$LOG_FILE"
    if [ "$CURL_RC" -eq 0 ]; then
        case "${HTTP_CODE:-}" in
            2??) ROLLBACK_OK=1 ;;
        esac
    fi
elif command -v wget >/dev/null 2>&1; then
    WGET_RC=0
    if [ -n "$AUTH_HEADER" ]; then
        WGET_OUT=$(wget -S -T 10 -O - --post-data="$PAYLOAD" \
            --header="Content-Type: application/json" \
            --header="X-Requested-With: XMLHttpRequest" \
            --header="$AUTH_HEADER" \
            "$URL" 2>&1) || WGET_RC=$?
    else
        WGET_OUT=$(wget -S -T 10 -O - --post-data="$PAYLOAD" \
            --header="Content-Type: application/json" \
            --header="X-Requested-With: XMLHttpRequest" \
            "$URL" 2>&1) || WGET_RC=$?
    fi
    echo "$(date '+%Y-%m-%d %H:%M:%S') [DEADMAN] wget rc=${WGET_RC} resp=${WGET_OUT}" >> "$LOG_FILE"
    if [ "$WGET_RC" -eq 0 ]; then
        ROLLBACK_OK=1
    fi
else
    echo "$(date '+%Y-%m-%d %H:%M:%S') [DEADMAN] ERROR: neither curl nor wget found" >> "$LOG_FILE"
fi

if [ "$ROLLBACK_OK" -eq 1 ]; then
    exit 0
fi
exit 1
