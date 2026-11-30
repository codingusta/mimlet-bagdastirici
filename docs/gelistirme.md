# Geliştirme

## Araç zinciri

- Rust `rust-toolchain.toml`'daki sürüm (rustfmt ve clippy ile). İlk sürüm Windows içindir.
- Windows GNU araç zinciri (`x86_64-pc-windows-gnu`) C derleyicisi ve assembler olmadan da çalışır; bu yüzden:
  - C kodlu crate kullanılmaz (`ring`, `aws-lc-rs`, `openssl`; `deny.toml`'da yasak). Program TLS kullanmaz: Mimlet'e
    `ws://127.0.0.1`, Chrome'a `ws://127.0.0.1` ile bağlanır.
  - `raw-dylib` kullanan sürümler derlenmez (`windows-sys` 0.61, `getrandom` 0.3.2 ve sonrası; `dlltool` bir assembler
    ister). `tokio` 1.47 LTS çizgisi kullanılır ve `Cargo.lock`'ta `mio` 1.0.4, `socket2` 0.6.2, `getrandom` 0.3.1
    sabittir (`windows-sys` 0.59/0.60, hazır içe aktarma kitaplıkları). Bilgisayarda MinGW-w64 ya da MSVC araç zinciri
    kurulunca bu sabitleme kaldırılabilir (`cargo update`).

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
