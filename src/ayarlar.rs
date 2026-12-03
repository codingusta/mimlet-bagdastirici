// SPDX-License-Identifier: Apache-2.0
//! Komut satırı ve ortam değişkenleri.
//!
//! Yayın derlemesi:
//! - Gömülü genel anahtar (`yayin/genel-anahtar.txt`, `include_str!`): Mimlet sunucusunun eşleşme belirtecini imzalayan
//!   Ed25519 anahtarının genel yarısı. Genel anahtar sır değildir; dosya depoda incelenebilir. Dosyada anahtar satırı
//!   varsa program argümansız (çift tıklamayla) açılır. Anahtar değişirse yeni sürüm gerekir.
//!   Dosyada tam bir 43 karakterlik base64url anahtar satırı olmazsa derleme durur (`anahtar_dosyasi_bicimi_gecerli`).
//! - `--chrome <yol>`: Chrome standart yolda değilse.
//!
//! Yalnız sınama derlemesi (`--features sinama`): `--genel-anahtar <base64url>` (birden çok kez verilebilir) ya da
//! `MIMLET_BAGDASTIRICI_GENEL_ANAHTAR` (virgülle ayrılmış) ile gömülü anahtara ek anahtar (sınama sunucusu kendi geçici
//! anahtarıyla imzalar); `--port`, `--profil`, `--basliksiz`, `--ek-koken`, `--yerel-sayfa`, `--stdin-izle` (standart girdi
//! kapanınca Chrome'u kapatıp çık; tarayıcı sınamasının temiz kapanışı). Yayın derlemesinde bu bayraklar yoktur (verilirse
//! program açılmaz) ve ortam değişkeni okunmaz: yayın derlemesi yalnız gömülü anahtara güvenir (güvenlik denetimi
//! 03.12.2026: ek anahtar uyarısız güvenilir olmasın).

use crate::belirtec::genel_anahtar_coz;
use crate::chrome::{self, ChromeAyari};
use crate::koken::VARSAYILAN_KOKENLER;
use crate::{Ayarlar, PORT};
use ed25519_dalek::VerifyingKey;
use std::path::PathBuf;

/// Ek genel anahtarın ortam değişkeni (yalnız sınama derlemesi).
#[cfg(feature = "sinama")]
pub const ANAHTAR_DEGISKENI: &str = "MIMLET_BAGDASTIRICI_GENEL_ANAHTAR";

/// Derlemeye giren genel anahtar dosyası (`yayin/genel-anahtar.txt`): anahtar satırları; `#` ile başlayan ve boş satırlar
/// okunmaz.
pub const GENEL_ANAHTAR_DOSYASI: &str = include_str!("../yayin/genel-anahtar.txt");

// Derleme anında: dosyada tam bir anahtar satırı var ve 43 karakterlik base64url (anahtarsız ya da bozuk dosyayla derleme
// olmaz; Ed25519 noktası çalışırken `gomulu_anahtarlar` ile ayrıca doğrulanır).
const _: () = assert!(
    anahtar_dosyasi_bicimi_gecerli(GENEL_ANAHTAR_DOSYASI),
    "yayin/genel-anahtar.txt: tam bir 43 karakterlik base64url anahtar satırı gerekir"
);

#[cfg(feature = "sinama")]
const KULLANIM: &str = "Kullanım / Usage: mimlet-bagdastirici [--genel-anahtar <base64url>] [--chrome <yol>]";
#[cfg(not(feature = "sinama"))]
const KULLANIM: &str = "Kullanım / Usage: mimlet-bagdastirici [--chrome <yol>]";

const fn bosluk(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\r'
}

/// Anahtar dosyası biçimi (derleme anında da çalışır): `#` ile başlamayan, boş olmayan (baş ve sondaki boşluk, sekme ve CR
/// atılarak) tam bir satır ve o satır 43 karakterlik dolgusuz base64url.
pub const fn anahtar_dosyasi_bicimi_gecerli(metin: &str) -> bool {
    let b = metin.as_bytes();
    let mut i = 0;
    let mut sayi = 0;
    while i < b.len() {
        let mut son = i;
        while son < b.len() && b[son] != b'\n' {
            son += 1;
        }
        let mut bas = i;
        let mut bit = son;
        while bas < bit && bosluk(b[bas]) {
            bas += 1;
        }
        while bit > bas && bosluk(b[bit - 1]) {
            bit -= 1;
        }
        if bit > bas && b[bas] != b'#' {
            if bit - bas != 43 {
                return false;
            }
            let mut j = bas;
            while j < bit {
                let c = b[j];
                if !(c.is_ascii_alphanumeric() || c == b'-' || c == b'_') {
                    return false;
                }
                j += 1;
            }
            sayi += 1;
        }
        i = son + 1;
    }
    sayi == 1
}

/// Gömülü anahtar dosyasının anahtar satırları. Bozuk satır varsa program açılmaz (yanlış derleme sessizce çalışmaz).
pub fn gomulu_anahtarlar(metin: &str) -> Result<Vec<VerifyingKey>, String> {
    metin
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
        .map(|s| {
            genel_anahtar_coz(s).ok_or_else(|| {
                String::from(
                    "Programa gömülü genel anahtar bozuk; programı yeniden indir. / The built-in public key is corrupt; download the program again.",
                )
            })
        })
        .collect()
}

#[cfg(feature = "sinama")]
fn anahtar_ekle(liste: &mut Vec<VerifyingKey>, metin: &str) -> Result<(), String> {
    let a = genel_anahtar_coz(metin).ok_or_else(|| {
        String::from("Genel anahtar geçersiz (32 baytlık base64url bekleniyor). / Invalid public key.")
    })?;
    liste.push(a);
    Ok(())
}

/// Bayrakları, gömülü anahtar dosyasını (`gomulu`; programda `GENEL_ANAHTAR_DOSYASI`) ve yalnız sınama derlemesinde ortamdaki
/// ek anahtarı ayarlara çevirir. Hata iletisi değer içermez.
pub fn coz(argumanlar: Vec<String>, ortam_anahtari: Option<String>, gomulu: &str) -> Result<Ayarlar, String> {
    #[allow(unused_mut)]
    let mut anahtarlar: Vec<VerifyingKey> = gomulu_anahtarlar(gomulu)?;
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
            #[cfg(feature = "sinama")]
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
    #[cfg(feature = "sinama")]
    if let Some(ortam) = ortam_anahtari {
        for parca in ortam.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            anahtar_ekle(&mut anahtarlar, parca)?;
        }
    }
    // Yayın derlemesi ortamdaki ek anahtarı okumaz (main de okumaz; burada ikinci kez kapalı).
    #[cfg(not(feature = "sinama"))]
    let _ = ortam_anahtari;
    if anahtarlar.is_empty() {
        #[cfg(feature = "sinama")]
        return Err(format!(
            "Genel anahtar yok; --genel-anahtar ya da {ANAHTAR_DEGISKENI} ver. / No public key; give --genel-anahtar or {ANAHTAR_DEGISKENI}.\n{KULLANIM}"
        ));
        #[cfg(not(feature = "sinama"))]
        return Err(String::from(
            "Bu derlemede genel anahtar yok; programı yeniden indir. / This build has no public key; download the program again.",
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

    /// Gömülü anahtar dosyası biçiminde metin (yorum, boş satır, CRLF, boşluk).
    fn dosya(anahtarlar: &[String]) -> String {
        let mut m = String::from("# yorum\r\n\r\n");
        for a in anahtarlar {
            m.push_str(&format!("  {a}  \r\n"));
        }
        m
    }

    #[test]
    fn anahtar_zorunlu() {
        assert!(coz(v(&[]), None, "").is_err());
        assert!(coz(v(&[]), None, &dosya(&[])).is_err());
        assert!(coz(v(&["--profil-yok-bayrak"]), None, &dosya(&[anahtar()])).is_err());
        let a = coz(v(&[]), None, &dosya(&[anahtar()])).unwrap();
        assert_eq!(a.port, PORT);
        assert_eq!(a.anahtarlar.len(), 1);
        assert_eq!(
            a.kokenler,
            VARSAYILAN_KOKENLER
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn gomulu_anahtarla_argumansiz_acilir() {
        // Çift tıklama: argüman ve ortam yok, anahtar derlemede.
        let a = coz(v(&[]), None, &dosya(&[anahtar()])).unwrap();
        assert_eq!(a.anahtarlar.len(), 1);
        assert_eq!(a.port, PORT);
        // Bozuk gömülü satır: program açılmaz (ortamdaki anahtar da kurtarmaz).
        let kesik = anahtar()[1..].to_string();
        for bozuk in ["bozuk", "AAAA", kesik.as_str()] {
            let m = dosya(&[anahtar(), bozuk.to_string()]);
            assert!(coz(v(&[]), None, &m).is_err(), "{bozuk}");
            assert!(coz(v(&[]), Some(anahtar()), &m).is_err(), "{bozuk}");
        }
    }

    #[cfg(not(feature = "sinama"))]
    #[test]
    fn yayinda_ek_anahtar_yok() {
        // Yayın derlemesi yalnız gömülü anahtara güvenir: `--genel-anahtar` bilinmeyen bayraktır, ortam okunmaz.
        let ek = URL_SAFE_NO_PAD.encode(
            ed25519_dalek::SigningKey::from_bytes(&[9; 32])
                .verifying_key()
                .to_bytes(),
        );
        assert!(coz(v(&["--genel-anahtar", &ek]), None, &dosya(&[anahtar()])).is_err());
        let a = coz(v(&[]), Some(ek.clone()), &dosya(&[anahtar()])).unwrap();
        assert_eq!(a.anahtarlar.len(), 1);
        assert_eq!(a.anahtarlar[0].to_bytes().to_vec(), {
            let mut b = [0u8; 32];
            b.copy_from_slice(&URL_SAFE_NO_PAD.decode(anahtar()).unwrap());
            b.to_vec()
        });
        assert!(coz(v(&[]), Some(ek), "").is_err());
    }

    #[cfg(feature = "sinama")]
    #[test]
    fn sinamada_ek_anahtar() {
        // `--genel-anahtar` ve ortam (virgülle) gömülü anahtara eklenir; gömülü dosya boşken de açılır.
        let a = coz(
            v(&["--genel-anahtar", &anahtar()]),
            Some(format!("{}, {}", anahtar(), anahtar())),
            &dosya(&[anahtar()]),
        )
        .unwrap();
        assert_eq!(a.anahtarlar.len(), 4);
        assert_eq!(
            coz(v(&["--genel-anahtar", &anahtar()]), None, "")
                .unwrap()
                .anahtarlar
                .len(),
            1
        );
        assert!(coz(v(&["--genel-anahtar", "bozuk"]), None, "").is_err());
        assert!(coz(v(&[]), Some(String::from("bozuk")), "").is_err());
    }

    #[test]
    fn anahtar_dosyasi_bicimi() {
        let k = anahtar();
        assert!(anahtar_dosyasi_bicimi_gecerli(&dosya(std::slice::from_ref(&k))));
        assert!(anahtar_dosyasi_bicimi_gecerli(&format!("\t{k}")));
        assert!(!anahtar_dosyasi_bicimi_gecerli(""));
        assert!(!anahtar_dosyasi_bicimi_gecerli("# yalnız yorum\n\n"));
        assert!(!anahtar_dosyasi_bicimi_gecerli(&dosya(&[k.clone(), k.clone()])));
        assert!(!anahtar_dosyasi_bicimi_gecerli(&k[1..]));
        assert!(!anahtar_dosyasi_bicimi_gecerli(&format!("{k}=")));
        assert!(!anahtar_dosyasi_bicimi_gecerli(&format!("{}+", &k[1..])));
        assert!(!anahtar_dosyasi_bicimi_gecerli(&format!("\u{feff}{k}")));
        assert!(!anahtar_dosyasi_bicimi_gecerli(&format!("{k} # yorum")));
    }

    #[test]
    fn depodaki_anahtar_dosyasi_gecerli() {
        // Derlemeye giren dosyada tam bir yayın anahtarı vardır ve geçerli Ed25519 genel anahtarıdır: yayın derlemesi
        // argümansız (çift tıklamayla) açılır.
        assert!(anahtar_dosyasi_bicimi_gecerli(GENEL_ANAHTAR_DOSYASI));
        let a = gomulu_anahtarlar(GENEL_ANAHTAR_DOSYASI).unwrap();
        assert_eq!(a.len(), 1, "tek yayın anahtarı beklenir");
        // Gömülü anahtarla, argümansız ve ortamsız ayar kurulur.
        assert_eq!(
            coz(v(&[]), None, GENEL_ANAHTAR_DOSYASI).unwrap().anahtarlar.len(),
            1
        );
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
            assert!(coz(v(&[b, "1"]), None, &dosya(&[anahtar()])).is_err(), "{b}");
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
            "",
        )
        .unwrap();
        assert_eq!(a.port, 0);
        assert!(a.chrome.basliksiz && a.chrome.yerel_sayfa);
        assert!(a.kokenler.contains(&String::from("http://localhost:4300")));
        assert!(
            coz(
                v(&["--genel-anahtar", &anahtar(), "--ek-koken", "http://x/"]),
                None,
                ""
            )
            .is_err()
        );
    }
}
