#!/bin/sh
# Kengaytmani haqiqiy VS Code'da oynasiz sinaydi: ./test.sh VSCODE_PAPKASI
# (`code` ikkilik fayli turgan papka; `bin/code` skripti sinov xatosini yutib, doim 0 qaytaradi).
# Shaxsiy sozlamalarga tegmaydi: hammasi vaqtinchalik papkada.
set -eu
dir=$(realpath "$1")
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/user/User" "$tmp/work" "$tmp/home"
# `--user-data-dir` yetmaydi: VS Code `~/.vscode/argv.json` ni ham yozadi.
export HOME="$tmp/home"
raven=$(realpath ../../compiler/target/release/raven)
ln -s "$raven" "$HOME/raven"
mkdir -p "$HOME/.local/bin"
ln -s "$raven" "$HOME/.local/bin/raven"
echo "{\"raven.serverPath\": \"$raven\", \"telemetry.telemetryLevel\": \"off\", \"update.mode\": \"none\"}" > "$tmp/user/User/settings.json"
python3 build.py
set -- --user-data-dir "$tmp/user" --extensions-dir "$tmp/ext"
"$dir/bin/code" "$@" --install-extension raven.vsix
# Sinov paketdan o'rnatilgan nusxani ishlatadi, `probe` esa faqat sinov kodini yuklash uchun.
mkdir "$tmp/probe"
echo '{"name": "probe", "publisher": "raven-lang", "version": "0.0.1", "engines": {"vscode": "*"}}' > "$tmp/probe/package.json"
RAVEN_TEST_DIR="$tmp/work" "$dir/code" "$@" --ozone-platform=headless --disable-gpu --disable-workspace-trust --skip-welcome \
    --extensionDevelopmentPath="$tmp/probe" --extensionTestsPath="$PWD/test.js" "$tmp/work"
echo "kengaytma: hammasi joyida"
