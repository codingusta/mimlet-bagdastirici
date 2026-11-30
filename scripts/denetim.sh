#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Yerel denetim (bu depoda GitHub Actions yoktur; denetimler geliştiricinin bilgisayarında koşar).
# Windows'ta Git Bash ile: "C:\Program Files\Git\bin\bash.exe" scripts/denetim.sh
#
# Adımlar: cargo fmt --check, cargo clippy (yayın ve sınama derlemesi, -D warnings), cargo test (yayın kuralı birim
# sınamaları ve sınama derlemesinin tümleşik sınamaları; tümleşik sınamalar Chromium ister, bkz. tests/tumlesik.rs),
# cargo deny check (licenses, bans, sources, advisories), her .rs/.js/.sh dosyasında SPDX satırı, basit sır taraması.
# İşçi sayısı CARGO_BUILD_JOBS ile verilir (ör. CARGO_BUILD_JOBS=18).
set -u
cd "$(dirname "$0")/.."

# cargo'nun klasörü yolda değilse eklenir.
if [ -d "$HOME/.cargo/bin" ]; then PATH="$HOME/.cargo/bin:$PATH"; fi

# Windows GNU araç zinciri: raw-dylib (windows-sys 0.61) dlltool ve assembler ister. Yolda yoksa MinGW-w64 aranır:
# önce MINGW_BIN, sonra winget'in kurduğu WinLibs (bkz. docs/gelistirme.md).
if ! command -v dlltool >/dev/null 2>&1; then
  for d in "${MINGW_BIN:-}" "$(cygpath -u "${LOCALAPPDATA:-}" 2>/dev/null)"/Microsoft/WinGet/Packages/BrechtSanders.WinLibs.*/mingw64/bin; do
    if [ -n "$d" ] && [ -x "$d/dlltool.exe" ]; then PATH="$d:$PATH"; break; fi
  done
fi

hata=0
eksik=0
adim() { printf '\n== %s\n' "$1"; }
kaldi() { printf 'KALDI: %s\n' "$1"; hata=1; }

adim "cargo fmt --check"
cargo fmt --check || kaldi "biçim"

adim "cargo clippy (yayın)"
cargo clippy --all-targets -- -D warnings || kaldi "clippy yayın"

adim "cargo clippy (sınama derlemesi)"
cargo clippy --all-targets --features sinama -- -D warnings || kaldi "clippy sınama"

adim "cargo test (yayın kuralı)"
cargo test || kaldi "sınama yayın"

adim "cargo test --features sinama (gerçek Chromium)"
cargo test --features sinama || kaldi "sınama tümleşik"

adim "cargo deny check"
if cargo deny --version >/dev/null 2>&1; then
  cargo deny check licenses bans sources advisories || kaldi "cargo deny"
else
  printf 'EKSİK: cargo-deny kurulu değil (lisans, yasak crate, kaynak ve güvenlik duyurusu denetimi yapılamadı).\n'
  eksik=1
  # Geçici yedek: yalnız lisans ve kaynak, cargo metadata ile (güvenlik duyuruları yedekte yoktur).
  if command -v python3 >/dev/null 2>&1; then
    cargo metadata --format-version 1 --all-features --locked | PYTHONIOENCODING=utf-8 python3 -c '
import json, re, sys
izin = {"Apache-2.0", "Apache-2.0 WITH LLVM-exception", "MIT", "BSD-2-Clause", "BSD-3-Clause", "Unicode-3.0", "Zlib"}
yasak = {"ring", "aws-lc-rs", "aws-lc-sys", "openssl", "openssl-sys", "native-tls", "rustls", "cc"}
m = json.load(sys.stdin)
kotu = []
for p in m["packages"]:
    if p["source"] is None:
        continue
    if not p["source"].startswith("registry+https://github.com/rust-lang/crates.io-index"):
        kotu.append(p["name"] + ": kaynak")
    if p["name"] in yasak:
        kotu.append(p["name"] + ": yasak crate")
    lis = (p.get("license") or "").replace("/", " OR ")
    # "A OR B" içinde biri; "A AND B" içinde hepsi izinli olmalı.
    ok = any(all(t.strip(" ()") in izin for t in kol.split(" AND ")) for kol in re.split(r"\s+OR\s+", lis.replace("(", "").replace(")", "")))
    if not ok:
        kotu.append(p["name"] + ": lisans " + lis)
print("yedek lisans/kaynak denetimi:", "geçti" if not kotu else "KALDI")
for k in kotu:
    print("  " + k)
sys.exit(1 if kotu else 0)
' || kaldi "yedek lisans denetimi"
  fi
fi

adim "SPDX satırı"
spdx_eksik=$(git ls-files -co --exclude-standard -- '*.rs' '*.js' '*.sh' | while read -r f; do
  head -n 3 "$f" | grep -q 'SPDX-License-Identifier: Apache-2.0' || echo "$f"
done)
if [ -n "$spdx_eksik" ]; then printf '%s\n' "$spdx_eksik"; kaldi "SPDX satırı eksik"; else echo "tamam"; fi

adim "sır ve kişisel bilgi taraması"
desen='-----BEGIN [A-Z ]*PRIVATE KEY-----|BQYDK2VwBCIE[A-Za-z0-9+/]{40,}|AIza[0-9A-Za-z_-]{35}|(^|[^A-Za-z0-9])sk-[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{36,}|xox[abprs]-[A-Za-z0-9-]{10,}|BAGDASTIRICI_IMZA_ANAHTARI=[^[:space:]]+|[A-Za-z]:[\\/]+Users[\\/]|/home/[a-z]+/|[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}'
izinli='users\.noreply\.github\.com|@example\.(com|test)|@ornek\.example'
bulunan=""
tarama_hatasi=0
while read -r f; do
  cikti=$(grep -nIE -e "$desen" "$f")
  durum=$?
  # grep: 0 eşleşme var, 1 yok, 2 hata (okunamayan dosya ya da bozuk desen): hata taramayı geçersiz kılar.
  if [ "$durum" -gt 1 ]; then tarama_hatasi=1; continue; fi
  satirlar=$(printf '%s\n' "$cikti" | grep -vE "$izinli" | grep -v '^$' | sed "s|^|$f:|")
  if [ -n "$satirlar" ]; then bulunan="$bulunan
$satirlar"; fi
done < <(git ls-files -co --exclude-standard | grep -vE '^(Cargo.lock|scripts/denetim.sh)$')
if git ls-files -co --exclude-standard | grep -qE '(^|/)\.env(\.|$)'; then bulunan="$bulunan
.env dosyası depoda"; fi
if [ "$tarama_hatasi" -ne 0 ]; then kaldi "tarama hatası (grep)"; fi
if [ -n "$(printf '%s' "$bulunan" | tr -d '[:space:]')" ]; then printf '%s\n' "$bulunan"; kaldi "sır ya da kişisel bilgi"; else echo "tamam"; fi

printf '\n'
if [ "$hata" -ne 0 ]; then echo "DENETİM KALDI"; exit 1; fi
if [ "$eksik" -ne 0 ]; then echo "DENETİM EKSİK (cargo-deny yok)"; exit 3; fi
echo "DENETİM GEÇTİ"
