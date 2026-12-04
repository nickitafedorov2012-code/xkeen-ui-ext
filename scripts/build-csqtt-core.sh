#!/usr/bin/env bash
# Сборка ядра VK-туннеля — клиента csqtt из luminescq/focsq (релиз v2.0.0, mobile/rust-client v2.5.0)
# для роутеров Keenetic с процессором ARM64.
# Результат: csqtt-client-linux-arm64, SHA256SUMS и LICENSE-focsq.md в <рабочий каталог>/out.
#
# Хеш из SHA256SUMS вписывается в backend/src/vkturn/mod.rs (CORE_SHA256), бинарник публикуется
# в релизе xkeen-ui-ext с тегом focsq-core-<короткий коммит> (см. CORE_TAG) вместе с LICENSE-focsq.md.
#
# Нужны: git, rustup (тулчейн 1.97.1), zig и cargo-zigbuild.
# Использование: scripts/build-csqtt-core.sh <рабочий каталог>
set -euo pipefail

FOCSQ_REPO="https://github.com/luminescq/focsq.git"
FOCSQ_COMMIT="30bcdcbfd20d26e1436b029d0604c3901fb2eea2"   # v2.0.0 (mobile/rust-client v2.5.0)
RUST_TOOLCHAIN="1.97.1"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

WORK="${1:?укажите рабочий каталог}"
SRC="$WORK/src"
OUT_DIR="$WORK/out"

if [ ! -d "$SRC/.git" ]; then
  git clone --quiet "$FOCSQ_REPO" "$SRC"
fi
git -C "$SRC" fetch --quiet origin "$FOCSQ_COMMIT" 2>/dev/null || true
git -C "$SRC" checkout --quiet --force "$FOCSQ_COMMIT"
git -C "$SRC" clean -fdq mobile/rust-client

# Патч роутера: Multi-WAN (SO_MARK, локальный SOCKS5-форвардер когорт, WAN_MARKS/SCALE_WORKERS)
# + флаги --device-id и --allow-hash-redistribution из focsq/backend
git -C "$SRC" apply --whitespace=nowarn "$HERE/csqtt-router-patch/focsq-router.patch"

rustup toolchain install "$RUST_TOOLCHAIN" --profile minimal >/dev/null
rustup target add aarch64-unknown-linux-musl --toolchain "$RUST_TOOLCHAIN" >/dev/null

mkdir -p "$OUT_DIR"
(
  cd "$SRC/mobile/rust-client"
  cargo +"$RUST_TOOLCHAIN" zigbuild --release --target aarch64-unknown-linux-musl --bin client
)
cp "$SRC/mobile/rust-client/target/aarch64-unknown-linux-musl/release/client" "$OUT_DIR/csqtt-client-linux-arm64"
if [ -f "$SRC/LICENSE" ]; then
  cp "$SRC/LICENSE" "$OUT_DIR/LICENSE-focsq.md"
else
  cat > "$OUT_DIR/LICENSE-focsq.md" <<'EOF'
# License — luminescq/focsq (mobile/rust-client v2.5.0)

Upstream repository: https://github.com/luminescq/focsq
Commit: 30bcdcbfd20d26e1436b029d0604c3901fb2eea2 (tag v2.0.0)
Package mobile/rust-client: Unlicense / PolyForm Noncommercial 1.0.0 (see upstream source headers).
EOF
fi
(cd "$OUT_DIR" && sha256sum csqtt-client-linux-arm64 > SHA256SUMS && cat SHA256SUMS)
