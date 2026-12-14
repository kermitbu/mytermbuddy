#!/usr/bin/env bash
# 构建 MyTerm Windows 发布包：先执行 tauri build 生成安装版，再组装绿色免安装压缩包。
# 用法：在仓库根目录（或任意目录）用 Git Bash 执行 `bash build-windows.sh`。
set -euo pipefail

# 始终以脚本所在目录为工程根，避免从其它目录调用时产物路径错位。
ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT_DIR"

# 版本与产品名直接读 tauri.conf.json，避免脚本里的版本号与发布包脱节。
VERSION="$(node -p "JSON.parse(require('fs').readFileSync('tauri.conf.json','utf8')).version")"
PRODUCT="$(node -p "JSON.parse(require('fs').readFileSync('tauri.conf.json','utf8')).productName")"
ARCH="x64"

RELEASE_DIR="target/release"
BUNDLE_DIR="$RELEASE_DIR/bundle"
PORTABLE_DIR="$BUNDLE_DIR/portable"
STAGE_DIR="$PORTABLE_DIR/${PRODUCT}_${VERSION}"
ZIP_NAME="${PRODUCT}_${VERSION}_${ARCH}_portable.zip"
ZIP_PATH="$PORTABLE_DIR/$ZIP_NAME"

echo "==> 工程目录：$ROOT_DIR"
echo "==> 目标版本：$PRODUCT $VERSION ($ARCH)"

# ---------- 1. 构建安装版 ----------
echo "==> 执行 npm run tauri build ..."
npm run tauri build

MAIN_EXE="$RELEASE_DIR/myterm.exe"
if [[ ! -f "$MAIN_EXE" ]]; then
  echo "错误：构建完成但未找到 $MAIN_EXE" >&2
  exit 1
fi

echo "==> 安装版产物："
for installer in \
  "$BUNDLE_DIR/nsis/${PRODUCT}_${VERSION}_${ARCH}-setup.exe" \
  "$BUNDLE_DIR/msi/${PRODUCT}_${VERSION}_${ARCH}_en-US.msi"; do
  if [[ -f "$installer" ]]; then
    printf '    %s  (%s)\n' "$installer" "$(du -h "$installer" | cut -f1)"
  else
    echo "    警告：未找到 $installer（tauri.conf.json 的 bundle.targets 可能未包含该格式）" >&2
  fi
done

# ---------- 2. 组装绿色版目录 ----------
# 便携模式判定：exe 同级存在 .config 目录即启用，数据全部写入该目录。
# 空 .keep 用于保证空目录能被压缩/解压后保留。
echo "==> 组装绿色免安装目录：$STAGE_DIR"
rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR/.config" "$STAGE_DIR/resources"
: > "$STAGE_DIR/.config/.keep"
cp "$MAIN_EXE" "$STAGE_DIR/"

# 运行时资源：与安装版一致，把 resources/blesh 放在 exe 同级的 resources/ 下，
# 否则 Shell 增强（ble.sh）在绿色版里找不到内置脚本。
if [[ -d "resources/blesh" ]]; then
  cp -R "resources/blesh" "$STAGE_DIR/resources/"
else
  echo "错误：未找到 resources/blesh，绿色版缺少 Shell 增强资源" >&2
  exit 1
fi

# ---------- 3. 压缩为 zip ----------
# Git for Windows 自带 unzip 但通常不带 zip，因此优先用 Python 标准库打包。
echo "==> 生成压缩包：$ZIP_PATH"
rm -f "$ZIP_PATH"
if command -v python >/dev/null 2>&1; then
  PY=python
elif command -v python3 >/dev/null 2>&1; then
  PY=python3
else
  PY=""
fi

if [[ -n "$PY" ]]; then
  (cd "$STAGE_DIR" && "$PY" -m zipfile -c "$ROOT_DIR/$ZIP_PATH" .config myterm.exe resources)
elif command -v zip >/dev/null 2>&1; then
  (cd "$STAGE_DIR" && zip -q -r "$ROOT_DIR/$ZIP_PATH" .config myterm.exe resources)
else
  echo "错误：未找到 python 或 zip，无法生成压缩包" >&2
  exit 1
fi

# ---------- 4. 汇总 ----------
echo
echo "==> 完成："
echo "    安装版目录：$BUNDLE_DIR/nsis/ 与 $BUNDLE_DIR/msi/"
echo "    绿色版目录：$STAGE_DIR/"
echo "    绿色版压缩包：$ZIP_PATH"
