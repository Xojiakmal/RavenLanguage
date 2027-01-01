#!/bin/sh
# Raven'ni o'rnatadi: ./install.sh   (o'chirish: ./install.sh --remove)
# Joyi: ~/.local/bin/raven. Boshqa joy: PREFIX=/usr/local ./install.sh
# Boshqa VS Code: CODE=/yo'l/bin/code ./install.sh
# sudo ishlatmaydi: yetishmagan narsani aytadi va to'xtaydi.
set -eu
[ -n "${PREFIX:-}" ] || PREFIX=${HOME:?HOME berilmagan}/.local
case $PREFIX in /*) ;; *) PREFIX=$PWD/$PREFIX ;; esac
bin=$PREFIX/bin
root=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)

if [ "${1:-}" = --remove ]; then
    rm -f "$bin/raven"
    rm -rf "${XDG_CACHE_HOME:-$HOME/.cache}/raven"
    echo "O'chirildi: $bin/raven"
    exit
elif [ $# -gt 0 ]; then
    echo "noma'lum tanlov: $1 (faqat --remove bor)" >&2
    exit 2
fi
[ "$(uname -s)" = Linux ] || { echo "Hozircha faqat Linux qo'llanadi." >&2; exit 1; }

has() { command -v "$1" >/dev/null 2>&1; }

# Yetishmaganlarning hammasi birdaniga aytiladi.
ok=1
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
trap 'exit 1' HUP INT TERM
echo '#include <stdio.h>
int main(void) { return puts("") < 0; }' > "$tmp/a.c"
# Raven avval clang'ni, keyin gcc ni oladi; Rust esa `cc` nomli buyruqni chaqiradi.
cc=
if has clang; then cc=clang; elif has gcc; then cc=gcc; fi
nocc=
if [ -z "$cc" ] || ! has cc || ! "$cc" "$tmp/a.c" -o "$tmp/a" >/dev/null 2>&1; then nocc=1; fi
# rustup hozirgina o'rnatilgan bo'lsa, PATH hali yangilanmagan bo'ladi. Tizimdagi eski cargo'dan u afzal.
if [ -x "${CARGO_HOME:-$HOME/.cargo}/bin/cargo" ]; then
    PATH=${CARGO_HOME:-$HOME/.cargo}/bin:$PATH
    export PATH
fi
need=$(sed -n 's/^rust-version = "1\.\([0-9]*\)"/\1/p' "$root/compiler/Cargo.toml")
minor=
if has cargo && has rustc; then minor=$(rustc --version 2>/dev/null | sed -n 's/^rustc 1\.\([0-9]*\)\..*/\1/p'); fi
norust=
[ "${minor:-0}" -ge "$need" ] || norust=1
curl=
if [ -n "$norust" ] && ! has curl; then curl=" curl"; fi
if [ -n "$nocc$curl" ]; then
    ok=
    echo "Kerak:${nocc:+ C kompilyatori (gcc)}$curl. O'rnatish:"
    if has apt-get; then echo "  sudo apt update && sudo apt install -y${nocc:+ gcc libc6-dev}$curl"
    elif has dnf; then echo "  sudo dnf install -y${nocc:+ gcc}$curl"
    elif has pacman; then echo "  sudo pacman -S --needed${nocc:+ gcc}$curl"
    elif has apk; then echo "  apk add${nocc:+ gcc musl-dev}$curl   (root sifatida)"
    elif has zypper; then echo "  sudo zypper install${nocc:+ gcc}$curl"
    else echo "  tizimingizning paket menejeri orqali:${nocc:+ gcc}$curl"
    fi
fi
if [ -n "$norust" ]; then
    ok=
    echo "Kerak: Rust 1.$need yoki yangiroq${minor:+ (sizda 1.$minor)}. O'rnatish:"
    echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y"
fi
if [ -z "$ok" ]; then
    echo
    echo "Shularni o'rnatib, ./install.sh ni qayta ishga tushiring."
    exit 1
fi

echo "Raven yig'ilyapti..."
(cd "$root/compiler" && cargo build --release --locked --quiet --target-dir "$root/compiler/target")
echo 'fn main() { print("ishlayapti") }' > "$tmp/a.rv"
new=$root/compiler/target/release/raven
[ "$("$new" "$tmp/a.rv")" = ishlayapti ] || { echo "Xato: raven sinov dasturini bajarmadi, o'rnatilmadi." >&2; exit 1; }
mkdir -p "$bin"
# Ishlab turgan nusxa (masalan, til serveri) buzilmasligi uchun almashtirish bir zumda bo'ladi.
cp "$new" "$bin/.raven.$$"
mv -f "$bin/.raven.$$" "$bin/raven"
echo "O'rnatildi: $bin/raven ($("$bin/raven" --version))"

# VS Code bo'lsa, kengaytma ham o'rnatiladi. Bu ixtiyoriy qism, xatosi o'rnatishni to'xtatmaydi.
code=${CODE:-}
[ -n "$code" ] || for c in code codium code-insiders; do
    if has "$c"; then code=$c; break; fi
done
if [ -z "$code" ]; then
    echo "VS Code topilmadi, kengaytma o'rnatilmadi (keyin: CODE=/yo'l/bin/code ./install.sh)."
elif ! has python3; then
    echo "python3 yo'q, VS Code kengaytmasi o'rnatilmadi."
elif python3 "$root/editors/vscode/build.py" >/dev/null && "$code" --install-extension "$root/editors/vscode/raven.vsix" --force >"$tmp/log" 2>&1; then
    echo "VS Code kengaytmasi o'rnatildi. VS Code ochiq bo'lsa: Ctrl+Shift+P, \"Developer: Reload Window\"."
else
    echo "VS Code kengaytmasi o'rnatilmadi:" >&2
    cat "$tmp/log" >&2 2>/dev/null || :
fi

libs=$( (ldconfig -p || /sbin/ldconfig -p || ls /usr/lib /usr/lib64) 2>/dev/null || :)
nocurl=
nosql=
case $libs in *libcurl.so*) ;; *) nocurl=1 ;; esac
case $libs in *libsqlite3.so*) ;; *) nosql=1 ;; esac
if [ -n "$nocurl$nosql" ]; then
    echo "Ixtiyoriy kutubxonalar yo'q:${nocurl:+ libcurl (http.get va botlar uchun)}${nosql:+ libsqlite3 (sqlite va web.auth uchun)}. Kerak bo'lsa:"
    if has apt-get; then echo "  sudo apt install -y${nocurl:+ libcurl4}${nosql:+ libsqlite3-0}"
    elif has dnf; then echo "  sudo dnf install -y${nocurl:+ libcurl}${nosql:+ sqlite-libs}"
    elif has pacman; then echo "  sudo pacman -S --needed${nocurl:+ curl}${nosql:+ sqlite}"
    elif has apk; then echo "  apk add${nocurl:+ libcurl}${nosql:+ sqlite-libs}   (root sifatida)"
    else echo "  tizimingizning paket menejeri orqali o'rnating"
    fi
fi

echo
case :$PATH: in
*":$bin:"*)
    found=$(command -v raven)
    [ "$found" = "$bin/raven" ] || echo "Diqqat: PATH da boshqa raven oldinda turibdi: $found"
    ;;
*)
    echo "Oxirgi qadam: $bin PATH da yo'q. Bir marta bajaring va terminalni qayta oching:"
    case ${SHELL:-} in
    */fish) echo "  fish_add_path \"$bin\"" ;;
    */zsh) echo "  echo 'export PATH=\"$bin:\$PATH\"' >> ~/.zshrc" ;;
    */bash) echo "  echo 'export PATH=\"$bin:\$PATH\"' >> ~/.bashrc" ;;
    *) echo "  echo 'export PATH=\"$bin:\$PATH\"' >> ~/.profile" ;;
    esac
    ;;
esac
echo "Ishlatish: raven fayl.rv"
