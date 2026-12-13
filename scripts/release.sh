#!/usr/bin/env bash
# 发布 bs-ftshare 插件归档：版本预检 → 测试 → release 构建 → 打包 → 校验和 → annotated tag。
# 签名必须离线人工完成；本脚本不接触私钥。
set -euo pipefail

cd "$(dirname "$0")/.."

VERSION=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
TAG="v${VERSION}"
NAME="bs-ftshare-source-${VERSION}"
STAGE="dist/${NAME}"
NO_TAG=0
ALLOW_DIRTY=0

for arg in "$@"; do
  case "$arg" in
    --no-tag) NO_TAG=1 ;;
    --allow-dirty) ALLOW_DIRTY=1 ;;
    *)
      echo "未知参数：$arg" >&2
      exit 2
      ;;
  esac
done

if [ -z "$VERSION" ]; then
  echo "无法从 Cargo.toml 读取版本" >&2
  exit 1
fi
if [ "$ALLOW_DIRTY" -eq 0 ] && [ -n "$(git status --porcelain)" ]; then
  echo "工作区不干净：先提交，或加 --allow-dirty 仅打包" >&2
  exit 1
fi
if [ "$NO_TAG" -eq 0 ] && git rev-parse -q --verify "refs/tags/${TAG}" >/dev/null; then
  echo "tag ${TAG} 已存在" >&2
  exit 1
fi

cargo test --offline
cargo build --release --offline

rm -rf "$STAGE" "dist/${NAME}.zip" dist/SHA256SUMS
mkdir -p "${STAGE}/bin"
cp manifest.proposed.json "${STAGE}/manifest.json"
cp config.schema.json "${STAGE}/config.schema.json"
cp target/release/bs-ftshare-engine "${STAGE}/bin/bs-ftshare-engine"
(cd dist && zip -qr "${NAME}.zip" "$NAME")
(cd dist && sha256sum "${NAME}.zip" > SHA256SUMS)

if [ "$NO_TAG" -eq 0 ]; then
  git tag -a "$TAG" -m "bs-ftshare ${VERSION}"
fi

cat <<EOF
已生成：
  dist/${NAME}.zip
  dist/SHA256SUMS

提醒：
  1. zip 内 manifest.json 的 public_key/signature 仍是占位符，必须离线签名后替换。
  2. 铂书 compiled 泳道落地前，该 zip 不可安装，只作待签名归档件。
  3. 发布：git push origin ${TAG}
EOF
