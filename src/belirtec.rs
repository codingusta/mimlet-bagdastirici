// SPDX-License-Identifier: Apache-2.0
//! Eşleşme belirteci (ADR 0010 madde 2; protokol v1, `docs/protokol.md` "Eşleşme belirteci").
//!
//! Mimlet sunucusu oturumlu kullanıcıya kısa ömürlü bir belirteç verir; Mimlet sayfası bağlandıktan sonra onu **ilk
//! iletide** gönderir. Biçim: `base64url(yük) "." base64url(imza)` (dolgusuz). Yük birebir şu alanlarla JSON'dur:
//! `{"v":1,"koken":"…","hesap":"<16 onaltılık>","son":<unix saniye>,"nonce":"<22 base64url>"}`. İmza Ed25519'dur ve
//! `IMZA_BAGLAMI` ile yükün baytları üzerine atılır (başka bir amaçla imzalanmış veri belirteç sayılmaz).
//!
//! Denetim sırası: uzunluk → biçim → imza (yapılandırılan genel anahtarlardan biriyle, `verify_strict`) → yük şeması →
//! sürüm → köken (bağlantının `Origin`'i ile birebir) → süre (saat payı 30 sn; geleceğe en çok ömür + pay) → nonce
//! tekrarı. Hangi denetimin düştüğü dışarı söylenmez (tek kod: `belirtec_gecersiz`).

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;
use std::collections::HashMap;

/// İmzalanan baytların başındaki bağlam (sunucu aynı öneki kullanır).
pub const IMZA_BAGLAMI: &[u8] = b"mimlet-bagdastirici-belirtec-v1\n";
/// Belirtecin en uzun hâli (karakter).
pub const BELIRTEC_EN_COK: usize = 512;
/// Yükün en büyük boyu (bayt).
const YUK_EN_COK: usize = 384;
/// Saat payı (saniye): sunucunun ve bu bilgisayarın saati arasındaki fark.
pub const SAAT_PAYI_SN: i64 = 30;
/// Belirtecin en uzun ömrü (saniye; sunucu 120 sn verir).
pub const OMUR_EN_COK_SN: i64 = 120;
/// Akılda tutulan en çok nonce (süresi geçenler atılır; dolarsa yeni belirteç kabul edilmez).
const NONCE_EN_COK: usize = 1_024;

/// Belirtecin yükü (bilinmeyen alan kabul edilmez).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Yuk {
    v: u32,
    koken: String,
    hesap: String,
    son: i64,
    nonce: String,
}

/// Doğrulanmış belirteçten programın tuttuğu tek bilgi: hesabın kısa özeti (kayda yazılmaz).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Eslesme {
    pub hesap: String,
}

/// Belirteç reddedildi (neden dışarı söylenmez; sınamalar türü görür).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ret {
    Bicim,
    Imza,
    Surum,
    Koken,
    Sure,
    Tekrar,
    Dolu,
}

/// Genel anahtarı metinden çözer: 32 baytlık anahtarın dolgusuz base64url biçimi (JWK `x`).
pub fn genel_anahtar_coz(metin: &str) -> Option<VerifyingKey> {
    let baytlar = URL_SAFE_NO_PAD.decode(metin.trim()).ok()?;
    let dizi: [u8; 32] = baytlar.try_into().ok()?;
    VerifyingKey::from_bytes(&dizi).ok()
}

fn onaltilik_kucuk(s: &str, uzunluk: usize) -> bool {
    s.len() == uzunluk
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn base64url_karakteri(s: &str, uzunluk: usize) -> bool {
    s.len() == uzunluk
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Belirteçleri doğrular ve kullanılmış nonce'ları süreleri boyunca hatırlar.
pub struct Dogrulayici {
    anahtarlar: Vec<VerifyingKey>,
    nonceler: HashMap<String, i64>,
}

impl Dogrulayici {
    pub fn yeni(anahtarlar: Vec<VerifyingKey>) -> Self {
        Self {
            anahtarlar,
            nonceler: HashMap::new(),
        }
    }

    /// Belirteci `origin` (bağlantının `Origin` başlığı) ve `simdi` (unix saniye) ile doğrular. Geçerse nonce
    /// kullanılmış sayılır: aynı belirteç ikinci kez kabul edilmez.
    pub fn dogrula(&mut self, belirtec: &str, origin: &str, simdi: i64) -> Result<Eslesme, Ret> {
        if belirtec.is_empty() || belirtec.len() > BELIRTEC_EN_COK {
            return Err(Ret::Bicim);
        }
        let mut parcalar = belirtec.split('.');
        let (Some(yuk_b64), Some(imza_b64), None) = (parcalar.next(), parcalar.next(), parcalar.next())
        else {
            return Err(Ret::Bicim);
        };
        let yuk = URL_SAFE_NO_PAD.decode(yuk_b64).map_err(|_| Ret::Bicim)?;
        if yuk.is_empty() || yuk.len() > YUK_EN_COK {
            return Err(Ret::Bicim);
        }
        let imza_baytlari: [u8; 64] = URL_SAFE_NO_PAD
            .decode(imza_b64)
            .map_err(|_| Ret::Bicim)?
            .try_into()
            .map_err(|_| Ret::Bicim)?;
        let imza = Signature::from_bytes(&imza_baytlari);
        let mut imzalanan = Vec::with_capacity(IMZA_BAGLAMI.len() + yuk.len());
        imzalanan.extend_from_slice(IMZA_BAGLAMI);
        imzalanan.extend_from_slice(&yuk);
        if !self
            .anahtarlar
            .iter()
            .any(|a| a.verify_strict(&imzalanan, &imza).is_ok())
        {
            return Err(Ret::Imza);
        }
        let y: Yuk = serde_json::from_slice(&yuk).map_err(|_| Ret::Bicim)?;
        if y.v != 1 {
            return Err(Ret::Surum);
        }
        if y.koken != origin {
            return Err(Ret::Koken);
        }
        if simdi > y.son.saturating_add(SAAT_PAYI_SN)
            || y.son > simdi.saturating_add(OMUR_EN_COK_SN + SAAT_PAYI_SN)
        {
            return Err(Ret::Sure);
        }
        if !onaltilik_kucuk(&y.hesap, 16) || !base64url_karakteri(&y.nonce, 22) {
            return Err(Ret::Bicim);
        }
        self.nonceler.retain(|_, son| *son + SAAT_PAYI_SN >= simdi);
        if self.nonceler.contains_key(&y.nonce) {
            return Err(Ret::Tekrar);
        }
        if self.nonceler.len() >= NONCE_EN_COK {
            return Err(Ret::Dolu);
        }
        self.nonceler.insert(y.nonce, y.son);
        Ok(Eslesme { hesap: y.hesap })
    }
}

#[cfg(test)]
pub(crate) mod sinama {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    pub(crate) const KOKEN: &str = "http://localhost:5173";

    pub(crate) fn anahtar(tohum: u8) -> SigningKey {
        SigningKey::from_bytes(&[tohum; 32])
    }

    pub(crate) fn yuk_metni(koken: &str, son: i64, nonce: &str) -> String {
        format!(r#"{{"v":1,"koken":"{koken}","hesap":"0123456789abcdef","son":{son},"nonce":"{nonce}"}}"#)
    }

    pub(crate) fn imzala(a: &SigningKey, yuk: &str) -> String {
        let mut m = IMZA_BAGLAMI.to_vec();
        m.extend_from_slice(yuk.as_bytes());
        let imza = a.sign(&m);
        format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(yuk.as_bytes()),
            URL_SAFE_NO_PAD.encode(imza.to_bytes())
        )
    }

    const NONCE: &str = "AAAAAAAAAAAAAAAAAAAAAA";
    const SIMDI: i64 = 1_800_000_000;

    fn dogrulayici() -> Dogrulayici {
        Dogrulayici::yeni(vec![anahtar(7).verifying_key()])
    }

    #[test]
    fn gecerli_belirtec() {
        let b = imzala(&anahtar(7), &yuk_metni(KOKEN, SIMDI + 120, NONCE));
        let e = dogrulayici().dogrula(&b, KOKEN, SIMDI).unwrap();
        assert_eq!(e.hesap, "0123456789abcdef");
    }

    #[test]
    fn genel_anahtar_metinden() {
        let a = anahtar(7).verifying_key();
        let metin = URL_SAFE_NO_PAD.encode(a.to_bytes());
        assert_eq!(genel_anahtar_coz(&metin), Some(a));
        assert_eq!(genel_anahtar_coz("kisa"), None);
        assert_eq!(genel_anahtar_coz(""), None);
    }

    #[test]
    fn suresi_dolmus() {
        let mut d = dogrulayici();
        // Saat payı içinde geçerli, dışında değil.
        let b = imzala(&anahtar(7), &yuk_metni(KOKEN, SIMDI - 30, NONCE));
        assert!(d.dogrula(&b, KOKEN, SIMDI).is_ok());
        let b = imzala(
            &anahtar(7),
            &yuk_metni(KOKEN, SIMDI - 31, "BBBBBBBBBBBBBBBBBBBBBB"),
        );
        assert_eq!(d.dogrula(&b, KOKEN, SIMDI), Err(Ret::Sure));
    }

    #[test]
    fn gelecege_cok_uzun() {
        let b = imzala(&anahtar(7), &yuk_metni(KOKEN, SIMDI + 151, NONCE));
        assert_eq!(dogrulayici().dogrula(&b, KOKEN, SIMDI), Err(Ret::Sure));
    }

    #[test]
    fn yanlis_koken() {
        let b = imzala(&anahtar(7), &yuk_metni(KOKEN, SIMDI + 60, NONCE));
        assert_eq!(
            dogrulayici().dogrula(&b, "http://localhost:4173", SIMDI),
            Err(Ret::Koken)
        );
        // Sondaki `/` ve büyük harf başka kökendir.
        assert_eq!(
            dogrulayici().dogrula(&b, "http://localhost:5173/", SIMDI),
            Err(Ret::Koken)
        );
        assert_eq!(
            dogrulayici().dogrula(&b, "http://LOCALHOST:5173", SIMDI),
            Err(Ret::Koken)
        );
    }

    #[test]
    fn yanlis_anahtar() {
        let b = imzala(&anahtar(9), &yuk_metni(KOKEN, SIMDI + 60, NONCE));
        assert_eq!(dogrulayici().dogrula(&b, KOKEN, SIMDI), Err(Ret::Imza));
    }

    #[test]
    fn birden_cok_anahtar() {
        let mut d = Dogrulayici::yeni(vec![anahtar(9).verifying_key(), anahtar(7).verifying_key()]);
        let b = imzala(&anahtar(7), &yuk_metni(KOKEN, SIMDI + 60, NONCE));
        assert!(d.dogrula(&b, KOKEN, SIMDI).is_ok());
    }

    #[test]
    fn tekrar() {
        let mut d = dogrulayici();
        let b = imzala(&anahtar(7), &yuk_metni(KOKEN, SIMDI + 60, NONCE));
        assert!(d.dogrula(&b, KOKEN, SIMDI).is_ok());
        assert_eq!(d.dogrula(&b, KOKEN, SIMDI + 1), Err(Ret::Tekrar));
        // Aynı nonce başka bir belirteçte de kabul edilmez.
        let b2 = imzala(&anahtar(7), &yuk_metni(KOKEN, SIMDI + 90, NONCE));
        assert_eq!(d.dogrula(&b2, KOKEN, SIMDI + 2), Err(Ret::Tekrar));
    }

    #[test]
    fn baglamsiz_imza_gecmez() {
        // İmza bağlamsız yük üzerine atılmışsa (başka amaçla imzalanmış veri) kabul edilmez.
        let yuk = yuk_metni(KOKEN, SIMDI + 60, NONCE);
        let imza = anahtar(7).sign(yuk.as_bytes());
        let b = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(yuk.as_bytes()),
            URL_SAFE_NO_PAD.encode(imza.to_bytes())
        );
        assert_eq!(dogrulayici().dogrula(&b, KOKEN, SIMDI), Err(Ret::Imza));
    }

    #[test]
    fn bozuk_bicimler() {
        let mut d = dogrulayici();
        assert_eq!(d.dogrula("", KOKEN, SIMDI), Err(Ret::Bicim));
        assert_eq!(d.dogrula("a.b.c", KOKEN, SIMDI), Err(Ret::Bicim));
        assert_eq!(d.dogrula("tekparca", KOKEN, SIMDI), Err(Ret::Bicim));
        assert_eq!(d.dogrula(&"a".repeat(600), KOKEN, SIMDI), Err(Ret::Bicim));
        let b = imzala(&anahtar(7), &yuk_metni(KOKEN, SIMDI + 60, NONCE));
        let (yuk, imza) = b.split_once('.').unwrap();
        assert_eq!(
            d.dogrula(&format!("{yuk}=.{imza}"), KOKEN, SIMDI),
            Err(Ret::Bicim)
        );
        assert_eq!(
            d.dogrula(&format!("{yuk}.{}", &imza[..imza.len() - 2]), KOKEN, SIMDI),
            Err(Ret::Bicim)
        );
        // Bilinmeyen alan, eksik alan, yanlış sürüm, yanlış hesap ve nonce biçimi.
        let ek = format!(
            r#"{{"v":1,"koken":"{KOKEN}","hesap":"0123456789abcdef","son":{},"nonce":"{NONCE}","ek":1}}"#,
            SIMDI + 60
        );
        assert_eq!(
            d.dogrula(&imzala(&anahtar(7), &ek), KOKEN, SIMDI),
            Err(Ret::Bicim)
        );
        let surum = format!(
            r#"{{"v":2,"koken":"{KOKEN}","hesap":"0123456789abcdef","son":{},"nonce":"{NONCE}"}}"#,
            SIMDI + 60
        );
        assert_eq!(
            d.dogrula(&imzala(&anahtar(7), &surum), KOKEN, SIMDI),
            Err(Ret::Surum)
        );
        let hesap = format!(
            r#"{{"v":1,"koken":"{KOKEN}","hesap":"XYZ","son":{},"nonce":"{NONCE}"}}"#,
            SIMDI + 60
        );
        assert_eq!(
            d.dogrula(&imzala(&anahtar(7), &hesap), KOKEN, SIMDI),
            Err(Ret::Bicim)
        );
        let nonce = yuk_metni(KOKEN, SIMDI + 60, "kisa");
        assert_eq!(
            d.dogrula(&imzala(&anahtar(7), &nonce), KOKEN, SIMDI),
            Err(Ret::Bicim)
        );
    }

    #[test]
    fn nonce_suresi_gecince_atilir() {
        let mut d = dogrulayici();
        for i in 0..NONCE_EN_COK {
            let n = format!("{i:0>22}");
            let b = imzala(&anahtar(7), &yuk_metni(KOKEN, SIMDI + 10, &n));
            assert!(d.dogrula(&b, KOKEN, SIMDI).is_ok());
        }
        let b = imzala(&anahtar(7), &yuk_metni(KOKEN, SIMDI + 10, NONCE));
        assert_eq!(d.dogrula(&b, KOKEN, SIMDI), Err(Ret::Dolu));
        // Süreleri geçince yer açılır.
        let b = imzala(&anahtar(7), &yuk_metni(KOKEN, SIMDI + 100, NONCE));
        assert!(d.dogrula(&b, KOKEN, SIMDI + 41).is_ok());
    }
}
