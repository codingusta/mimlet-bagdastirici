#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Yayımlanacak exe: `cargo build --release --locked`, ayrı hedef klasöründe (target/yayin), yollar yeniden adlandırılarak.
# Bağımlılıkların panik yolları (ör. ev klasöründeki .cargo\registry\...) exe'ye girer; --remap-path-prefix ev klasörünü `~`'ye,
# depo kökünü `mimlet-bagdastirici`'ye çevirir (Cargo'nun trim-paths'i bu sürümde kararlı değil). Sonunda exe'de ev klasörü
# ve kullanıcı adı aranır; bulunursa betik başarısız olur. Kullanım: bash scripts/yayin-derle.sh
set -euo pipefail
cd "$(dirname "$0")/.."

yerel() { if command -v cygpath > /dev/null 2>&1; then cygpath -w "$1"; else printf '%s' "$1"; fi; }
EV="$(yerel "$HOME")"
KOK="$(yerel "$(pwd)")"
AD="$(basename "$HOME")"

# Boşluklu yollar için CARGO_ENCODED_RUSTFLAGS (ayraç 0x1f). Son eşleşen kural geçerlidir: depo kökü ev klasöründen sonra.
CARGO_ENCODED_RUSTFLAGS="$(printf '%s\x1f%s' "--remap-path-prefix=${EV}=~" "--remap-path-prefix=${KOK}=mimlet-bagdastirici")"
export CARGO_ENCODED_RUSTFLAGS
unset RUSTFLAGS

cargo build --release --locked --target-dir target/yayin

EXE=target/yayin/release/mimlet-bagdastirici.exe
[ -f "$EXE" ] || EXE=target/yayin/release/mimlet-bagdastirici
kaldi=0
for aranan in "$EV" "$KOK" "Users\\${AD}\\" "Users/${AD}/" "/home/${AD}/"; do
  if grep -a -q -F -- "$aranan" "$EXE"; then
    echo "KALDI: exe'de yerel yol var ($aranan)"
    kaldi=1
  fi
done
[ "$kaldi" -eq 0 ] || exit 1
echo "tamam: $EXE"
if command -v sha256sum > /dev/null 2>&1; then sha256sum "$EXE"; fi
