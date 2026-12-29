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
REPO_ROOT="$(cd "$HERE/.." && pwd)"
EXPLICIT_REMOTE=0
if [ -n "${CSQTT_REPO:-}" ] || [ -n "${CSQTT_REF:-}" ]; then
  EXPLICIT_REMOTE=1
fi
LOCAL_CSQTTR_CLIENT="${CSQTT_SOURCE_DIR:-$REPO_ROOT/csqttr/rust-client}"
CSQTT_REPO="${CSQTT_REPO:-https://github.com/nickitafedorov2012-code/csqttr.git}"
CSQTT_REF="${CSQTT_REF:-main}"
UPSTREAM_MODE="${CSQTT_UPSTREAM:-csqttr}"
RUST_TOOLCHAIN="${RUST_TOOLCHAIN:-stable}"

WORK="${1:?укажите рабочий каталог}"
OUT_DIR="$WORK/out"

rustup target add --toolchain "$RUST_TOOLCHAIN" aarch64-unknown-linux-musl >/dev/null
mkdir -p "$OUT_DIR"

if [ "$UPSTREAM_MODE" = "csqttr" ]; then
  USE_LOCAL=0
  if [ -n "${CSQTT_SOURCE_DIR:-}" ]; then
    if [ ! -d "$LOCAL_CSQTTR_CLIENT" ]; then
      echo "ERROR: CSQTT_SOURCE_DIR not found: $LOCAL_CSQTTR_CLIENT" >&2
      exit 1
    fi
    USE_LOCAL=1
  elif [ "$EXPLICIT_REMOTE" -eq 0 ] && [ -d "$LOCAL_CSQTTR_CLIENT" ]; then
    USE_LOCAL=1
  fi

  if [ "$USE_LOCAL" -eq 1 ]; then
    CLIENT_DIR="$LOCAL_CSQTTR_CLIENT"
  else
    SRC="$WORK/csqttr"
    if [ ! -d "$SRC/.git" ]; then
      git clone --quiet "$CSQTT_REPO" "$SRC"
    else
      git -C "$SRC" fetch --quiet --tags origin
    fi
    git -C "$SRC" fetch --quiet origin "$CSQTT_REF" 2>/dev/null || true
    if git -C "$SRC" rev-parse --verify --quiet "refs/remotes/origin/$CSQTT_REF^{commit}" >/dev/null; then
      git -C "$SRC" checkout --quiet --force "refs/remotes/origin/$CSQTT_REF"
    elif git -C "$SRC" rev-parse --verify --quiet "$CSQTT_REF^{commit}" >/dev/null; then
      git -C "$SRC" checkout --quiet --force "$CSQTT_REF"
    else
      echo "ERROR: ref '$CSQTT_REF' not found in $CSQTT_REPO" >&2
      exit 1
    fi
    CLIENT_DIR="$SRC/rust-client"
  fi
  (
    cd "$CLIENT_DIR"
    TARGET_LDFLAGS="${TARGET_LDFLAGS:--lunwind}" TARGET_STRIP="${TARGET_STRIP:-true}" cargo "+$RUST_TOOLCHAIN" zigbuild --release --target aarch64-unknown-linux-musl --bin client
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
    cargo "+$RUST_TOOLCHAIN" zigbuild --release --target aarch64-unknown-linux-musl --bin client
  )
  cp "$SRC/mobile/rust-client/target/aarch64-unknown-linux-musl/release/client" "$OUT_DIR/csqtt-client-linux-arm64"
  if [ -f "$SRC/LICENSE" ]; then
    cp "$SRC/LICENSE" "$OUT_DIR/LICENSE-focsq.md"
  else
    cat > "$OUT_DIR/LICENSE-focsq.md" <<EOF
# License — focsq (XKeen Route fallback build)

Built from \`$FOCSQ_REPO\` at commit \`$FOCSQ_COMMIT\` with \`scripts/csqtt-router-patch/focsq-router.patch\`.
Upstream repository did not include a top-level \`LICENSE\` file at this revision.
EOF
  fi
fi

(
  cd "$OUT_DIR"
  gzip -9 -n -c csqtt-client-linux-arm64 > csqtt-client-linux-arm64.gz
  sha256sum csqtt-client-linux-arm64 > SHA256SUMS
  cat SHA256SUMS
)
