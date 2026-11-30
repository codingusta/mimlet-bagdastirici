# Geliştirme

## Araç zinciri

- Rust `rust-toolchain.toml`'daki sürüm (rustfmt ve clippy ile). İlk sürüm Windows içindir.
- Windows GNU araç zinciri (`x86_64-pc-windows-gnu`):
  - C kodlu crate kullanılmaz (`ring`, `aws-lc-rs`, `openssl`; `deny.toml`'da yasak). Program TLS kullanmaz: Mimlet'e
    `ws://127.0.0.1`, Chrome'a `ws://127.0.0.1` ile bağlanır.
  - `raw-dylib` kullanan bağımlılıklar (`windows-sys` 0.61) `dlltool` ve bir assembler ister: MinGW-w64 (ör. WinLibs)
    kurulu olmalıdır. `scripts/denetim.sh` `dlltool`'u yolda bulamazsa önce `MINGW_BIN`'e, sonra winget'in
    WinLibs kurulumuna (`%LOCALAPPDATA%\Microsoft\WinGet\Packages\BrechtSanders.WinLibs.*\mingw64\bin`) bakar.
    `tokio` 1.54 ve sonrası kullanılır (RUSTSEC-2026-0386; 1.47 çizgisinde düzeltme yok).

## Derleme

```sh
cargo build --release                 # yayın derlemesi (sınama bayrakları yok)
cargo build --features sinama         # sınama derlemesi
```

## Çalıştırma

```sh
mimlet-bagdastirici --genel-anahtar <base64url>
```

Genel anahtar, Mimlet sunucusunun `BAGDASTIRICI_IMZA_ANAHTARI` özel anahtarının genel yarısıdır (32 bayt, dolgusuz
base64url). Sınama derlemesinin ek bayrakları: `--port <n>`, `--profil <klasör>`, `--basliksiz`, `--ek-koken <köken>`,
`--yerel-sayfa` (yalnız `127.0.0.1` sayfaları), `--stdin-izle` (standart girdi kapanınca Chrome'u kapatıp çık).

## Denetim

Bu depoda GitHub Actions yoktur; denetimler geliştiricinin bilgisayarında koşar:

```sh
CARGO_BUILD_JOBS=18 bash scripts/denetim.sh
```

Tümleşik sınamalar gerçek Chromium ister: `MIMLET_SINAMA_CHROME=<chrome.exe yolu>` ya da Playwright'in kurduğu Chromium
(`%LOCALAPPDATA%\ms-playwright\chromium-*`). `cargo deny` için `cargo-deny` kurulu olmalıdır; değilse denetim "EKSİK"
biter (yedek lisans denetimi yine koşar, güvenlik duyuruları denetlenmez).
