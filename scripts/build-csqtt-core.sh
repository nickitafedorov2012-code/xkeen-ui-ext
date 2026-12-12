#!/usr/bin/env bash
# Сборка ядра VK-туннеля — клиента csqtt для роутеров Keenetic с процессором ARM64.
# По умолчанию собирает из локального пропатченного форка `csqttr/rust-client`
# (включает LuaJIT sandbox для Gooby, защиту DNS-релея, очищенный domains.txt,
# --bootstrap-dns, --device-id, --allow-hash-redistribution, WAN_MARKS, SCALE_WORKERS
# и --server-cert-fingerprint).
# При явном CSQTT_UPSTREAM=focsq — резервная сборка из luminescq/focsq + focsq-router.patch.
#
# Результат: csqtt-client-linux-arm64, SHA256SUMS и LICENSE-csqttr.md в <рабочий каталог>/out.
# Хеш из SHA256SUMS вписывается в backend/src/vkturn/mod.rs (CORE_SHA256).
# Использование: scripts/build-csqtt-core.sh <рабочий каталог>
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$HERE/../.." && pwd)"
LOCAL_CSQTTR_CLIENT="${CSQTT_SOURCE_DIR:-$REPO_ROOT/csqttr/rust-client}"
CSQTT_REPO="${CSQTT_REPO:-https://github.com/nickitafedorov2012-code/csqttr.git}"
CSQTT_REF="${CSQTT_REF:-main}"
UPSTREAM_MODE="${CSQTT_UPSTREAM:-csqttr}"
RUST_TOOLCHAIN="${RUST_TOOLCHAIN:-stable}"

WORK="${1:?укажите рабочий каталог}"
OUT_DIR="$WORK/out"

rustup target add aarch64-unknown-linux-musl >/dev/null
mkdir -p "$OUT_DIR"

if [ "$UPSTREAM_MODE" = "csqttr" ]; then
  CLIENT_DIR="$LOCAL_CSQTTR_CLIENT"
  if [ ! -d "$CLIENT_DIR" ]; then
    SRC="$WORK/csqttr"
    if [ ! -d "$SRC/.git" ]; then
      git clone --quiet --depth 1 --branch "$CSQTT_REF" "$CSQTT_REPO" "$SRC" \
        || git clone --quiet "$CSQTT_REPO" "$SRC"
    else
      git -C "$SRC" fetch --quiet origin "$CSQTT_REF" 2>/dev/null || true
    fi
    git -C "$SRC" checkout --quiet --force "$CSQTT_REF" 2>/dev/null || git -C "$SRC" checkout --quiet --force FETCH_HEAD
    CLIENT_DIR="$SRC/rust-client"
  fi
  (
    cd "$CLIENT_DIR"
    TARGET_LDFLAGS="${TARGET_LDFLAGS:--lunwind}" TARGET_STRIP="${TARGET_STRIP:-true}" cargo zigbuild --release --target aarch64-unknown-linux-musl --bin client
  )
  cp "$CLIENT_DIR/target/aarch64-unknown-linux-musl/release/client" "$OUT_DIR/csqtt-client-linux-arm64"
  cat > "$OUT_DIR/LICENSE-csqttr.md" <<'EOF'
# License — CSQTTR (XKeen Route fork)

Built from `csqttr/rust-client` (CSQTT-WIRE-3, 2.5.3+).
Includes Gooby LuaJIT sandbox, DNS spoofing protection, --bootstrap-dns,
--device-id, --allow-hash-redistribution, WAN_MARKS, SCALE_WORKERS, and
--server-cert-fingerprint support.
EOF
else
  FOCSQ_REPO="https://github.com/luminescq/focsq.git"
  FOCSQ_COMMIT="30bcdcbfd20d26e1436b029d0604c3901fb2eea2"
  SRC="$WORK/src"
  if [ ! -d "$SRC/.git" ]; then
    git clone --quiet "$FOCSQ_REPO" "$SRC"
  fi
  git -C "$SRC" fetch --quiet origin "$FOCSQ_COMMIT" 2>/dev/null || true
  git -C "$SRC" checkout --quiet --force "$FOCSQ_COMMIT"
  git -C "$SRC" clean -fdq mobile/rust-client
  git -C "$SRC" apply --whitespace=nowarn "$HERE/csqtt-router-patch/focsq-router.patch"
  (
    cd "$SRC/mobile/rust-client"
    cargo zigbuild --release --target aarch64-unknown-linux-musl --bin client
  )
  cp "$SRC/mobile/rust-client/target/aarch64-unknown-linux-musl/release/client" "$OUT_DIR/csqtt-client-linux-arm64"
  if [ -f "$SRC/LICENSE" ]; then
    cp "$SRC/LICENSE" "$OUT_DIR/LICENSE-focsq.md"
  fi
fi

(
  cd "$OUT_DIR"
  gzip -9 -n -c csqtt-client-linux-arm64 > csqtt-client-linux-arm64.gz
  sha256sum csqtt-client-linux-arm64 > SHA256SUMS
  cat SHA256SUMS
)
