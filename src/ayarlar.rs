// SPDX-License-Identifier: Apache-2.0
//! Komut satırı ve ortam değişkenleri.
//!
//! Yayın derlemesi:
//! - `--genel-anahtar <base64url>` (birden çok kez verilebilir) ya da `MIMLET_BAGDASTIRICI_GENEL_ANAHTAR` (virgülle
//!   ayrılmış): Mimlet sunucusunun eşleşme belirtecini imzalayan Ed25519 anahtarının genel yarısı. Genel anahtar sır
//!   değildir; yayın anahtarı ileride derlemeye girer.
//! - `--chrome <yol>`: Chrome standart yolda değilse.
//!
//! Yalnız sınama derlemesi (`--features sinama`): `--port`, `--profil`, `--basliksiz`, `--ek-koken`, `--yerel-sayfa`,
//! `--stdin-izle` (standart girdi kapanınca Chrome'u kapatıp çık; tarayıcı sınamasının temiz kapanışı).
//! Yayın derlemesinde bu bayraklar yoktur; verilirse program açılmaz.

use crate::belirtec::genel_anahtar_coz;
use crate::chrome::{self, ChromeAyari};
use crate::koken::VARSAYILAN_KOKENLER;
use crate::{Ayarlar, PORT};
use ed25519_dalek::VerifyingKey;
use std::path::PathBuf;

/// Genel anahtarın ortam değişkeni.
pub const ANAHTAR_DEGISKENI: &str = "MIMLET_BAGDASTIRICI_GENEL_ANAHTAR";

const KULLANIM: &str = "Kullanım / Usage: mimlet-bagdastirici --genel-anahtar <base64url> [--chrome <yol>]";

fn anahtar_ekle(liste: &mut Vec<VerifyingKey>, metin: &str) -> Result<(), String> {
    let a = genel_anahtar_coz(metin).ok_or_else(|| {
        String::from("Genel anahtar geçersiz (32 baytlık base64url bekleniyor). / Invalid public key.")
    })?;
    liste.push(a);
    Ok(())
}

/// Bayrakları ve ortamı ayarlara çevirir. Hata iletisi değer içermez.
pub fn coz(argumanlar: Vec<String>, ortam_anahtari: Option<String>) -> Result<Ayarlar, String> {
    let mut anahtarlar: Vec<VerifyingKey> = Vec::new();
    let mut chrome_yolu: Option<PathBuf> = None;
    #[allow(unused_mut)]
    let mut port = PORT;
    #[allow(unused_mut)]
    let mut profil: Option<PathBuf> = None;
    #[allow(unused_mut)]
    let mut basliksiz = false;
    #[allow(unused_mut)]
    let mut yerel_sayfa = false;
    #[allow(unused_mut)]
    let mut stdin_izle = false;
    #[allow(unused_mut)]
    let mut kokenler: Vec<String> = VARSAYILAN_KOKENLER.iter().map(|s| s.to_string()).collect();
    let mut i = argumanlar.into_iter();
    while let Some(a) = i.next() {
        let mut deger = |ad: &str| {
            i.next()
                .ok_or_else(|| format!("{ad} bir değer ister. / {ad} needs a value."))
        };
        match a.as_str() {
            "--genel-anahtar" => anahtar_ekle(&mut anahtarlar, &deger("--genel-anahtar")?)?,
            "--chrome" => chrome_yolu = Some(PathBuf::from(deger("--chrome")?)),
            #[cfg(feature = "sinama")]
            "--port" => {
                port = deger("--port")?
                    .parse()
                    .map_err(|_| String::from("--port geçersiz. / Invalid --port."))?;
            }
            #[cfg(feature = "sinama")]
            "--profil" => profil = Some(PathBuf::from(deger("--profil")?)),
            #[cfg(feature = "sinama")]
            "--basliksiz" => basliksiz = true,
            #[cfg(feature = "sinama")]
            "--yerel-sayfa" => yerel_sayfa = true,
            #[cfg(feature = "sinama")]
            "--stdin-izle" => stdin_izle = true,
            #[cfg(feature = "sinama")]
            "--ek-koken" => {
                let k = deger("--ek-koken")?;
                if !crate::koken::koken_bicimi_gecerli(&k) {
                    return Err(String::from("--ek-koken geçersiz. / Invalid --ek-koken."));
                }
                kokenler.push(k);
            }
            "-h" | "--help" | "--yardim" => return Err(KULLANIM.to_string()),
            _ => return Err(format!("Bilinmeyen bayrak. / Unknown flag.\n{KULLANIM}")),
        }
    }
    if let Some(ortam) = ortam_anahtari {
        for parca in ortam.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            anahtar_ekle(&mut anahtarlar, parca)?;
        }
    }
    if anahtarlar.is_empty() {
        return Err(format!(
            "Genel anahtar verilmedi (--genel-anahtar ya da {ANAHTAR_DEGISKENI}). / No public key given.\n{KULLANIM}"
        ));
    }
    let profil = match profil {
        Some(p) => p,
        None => chrome::varsayilan_profil().ok_or_else(|| {
            String::from("Profil klasörü bulunamadı (LOCALAPPDATA). / Profile folder not found.")
        })?,
    };
    if chrome::kullanicinin_profili(&profil) {
        return Err(String::from(
            "Kullanıcının kendi Chrome profili kullanılamaz. / The user's own Chrome profile cannot be used.",
        ));
    }
    Ok(Ayarlar {
        port,
        stdin_izle,
        anahtarlar,
        kokenler,
        chrome: ChromeAyari {
            yol: chrome_yolu,
            profil,
            basliksiz,
            yerel_sayfa,
        },
    })
}

#[cfg(test)]
mod sinama {
    use super::*;
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    fn anahtar() -> String {
        URL_SAFE_NO_PAD.encode(
            ed25519_dalek::SigningKey::from_bytes(&[7; 32])
                .verifying_key()
                .to_bytes(),
        )
    }

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn anahtar_zorunlu() {
        assert!(coz(v(&[]), None).is_err());
        let a = coz(v(&["--genel-anahtar", &anahtar(), "--profil-yok-bayrak"]), None);
        assert!(a.is_err());
        let a = coz(v(&["--genel-anahtar", &anahtar()]), None).unwrap();
        assert_eq!(a.port, PORT);
        assert_eq!(a.anahtarlar.len(), 1);
        assert_eq!(
            a.kokenler,
            VARSAYILAN_KOKENLER
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
        let a = coz(v(&[]), Some(format!("{}, {}", anahtar(), anahtar()))).unwrap();
        assert_eq!(a.anahtarlar.len(), 2);
        assert!(coz(v(&["--genel-anahtar", "bozuk"]), None).is_err());
    }

    #[cfg(not(feature = "sinama"))]
    #[test]
    fn sinama_bayraklari_yayinda_yok() {
        for b in [
            "--port",
            "--profil",
            "--basliksiz",
            "--yerel-sayfa",
            "--ek-koken",
            "--stdin-izle",
        ] {
            assert!(
                coz(v(&["--genel-anahtar", &anahtar(), b, "1"]), None).is_err(),
                "{b}"
            );
        }
    }

    #[cfg(feature = "sinama")]
    #[test]
    fn sinama_bayraklari() {
        let a = coz(
            v(&[
                "--genel-anahtar",
                &anahtar(),
                "--port",
                "0",
                "--basliksiz",
                "--yerel-sayfa",
                "--ek-koken",
                "http://localhost:4300",
                "--profil",
                "gecici",
            ]),
            None,
        )
        .unwrap();
        assert_eq!(a.port, 0);
        assert!(a.chrome.basliksiz && a.chrome.yerel_sayfa);
        assert!(a.kokenler.contains(&String::from("http://localhost:4300")));
        assert!(
            coz(
                v(&["--genel-anahtar", &anahtar(), "--ek-koken", "http://x/"]),
                None
            )
            .is_err()
        );
    }
}
