// SPDX-License-Identifier: Apache-2.0
//! Mimlet ile program arasındaki ileti sözleşmesi, sürüm 2 (`docs/protokol.md`; mimlet-web'de aynı sürümle
//! `docs/protokol-bagdastirici.md`). Bütün iletiler UTF-8 JSON metin çerçevesidir; bilinmeyen alan kabul edilmez.
//!
//! İstemci → program: `merhaba` (yalnız ilk ileti), `komut`, `karakterler`, `gorev`.
//! Program → istemci: `hazir`, `sonuc`, `sayfa`, `dugme`.
//!
//! Sürüm 2 (W-071): karakterlerin imleçleri ve tek Başlat/Durdur kapsülü. Sürüm 1 istemcisi 4426 ile reddedilir.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Sözleşmenin sürümü.
pub const SURUM: u32 = 2;
/// İstemciden gelen bir iletinin en büyük boyu (bayt).
pub const ILETI_EN_COK: usize = 32 * 1024;
/// El sıkışmanın (geçerli `merhaba`) en uzun süresi (ms).
pub const EL_SIKISMA_MS: u64 = 5_000;
/// JavaScript'in güvenli tamsayı üst sınırı (`no` için).
pub const NO_EN_COK: u64 = (1 << 53) - 1;
/// Kadronun en çok öğesi.
pub const KADRO_EN_COK: usize = 32;
/// Karakter adının en çok uzunluğu (UTF-16 birimi).
pub const AD_EN_COK: usize = 40;

/// İlk ileti.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Merhaba {
    pub tur: String,
    pub surum: u32,
    pub belirtec: String,
}

/// Komut iletisi.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KomutIletisi {
    pub tur: String,
    pub no: u64,
    pub komut: String,
    pub argumanlar: Value,
    /// İsteğe bağlı: eylemi yapan karakterin kimliği (son `karakterler` listesinde olmalı; yoksa `arguman`).
    #[serde(default)]
    pub karakter: Option<String>,
}

/// `karakterler` iletisinin bir öğesi.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct KarakterOgesi {
    pub id: String,
    pub ad: String,
    pub renk: String,
    pub lider: bool,
}

/// `karakterler`: Mimlet'in kadrosu, lider ve arayüz dili (imleçler ve kapsül için).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KarakterlerIletisi {
    pub tur: String,
    pub dil: String,
    pub liste: Vec<KarakterOgesi>,
}

/// `gorev`: Mimlet'teki görevin hali.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GorevIletisi {
    pub tur: String,
    pub hal: String,
}

/// Mimlet'teki görevin hali (`gorev` iletisi).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GorevHali {
    /// Görev yok.
    Bos,
    /// Görev sürüyor (yeni istek ya da sürdürme).
    Calisiyor,
    /// Görev durduruldu ve sürdürülebilir.
    Durduruldu,
}

impl GorevHali {
    pub fn coz(s: &str) -> Option<Self> {
        match s {
            "bos" => Some(GorevHali::Bos),
            "calisiyor" => Some(GorevHali::Calisiyor),
            "durduruldu" => Some(GorevHali::Durduruldu),
            _ => None,
        }
    }

    pub fn kod(self) -> &'static str {
        match self {
            GorevHali::Bos => "bos",
            GorevHali::Calisiyor => "calisiyor",
            GorevHali::Durduruldu => "durduruldu",
        }
    }
}

/// Kapsülün dili (Mimlet'in dil ayarı).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dil {
    Tr,
    En,
}

impl Dil {
    pub fn kod(self) -> &'static str {
        match self {
            Dil::Tr => "tr",
            Dil::En => "en",
        }
    }
}

/// Karakter kimliği: Mimlet'in kimlik biçimi (`[A-Za-z0-9_-]{1,64}`; vekil sözleşmesiyle aynı).
pub fn kimlik_gecerli(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Ad: 1–40 UTF-16 birimi, yalnız boşluk değil; denetim karakteri (`Cc`), görünmez biçim karakteri (`Cf`), satır ve paragraf
/// ayırıcısı yok (ad başka bir ad gibi görünmesin, yönü çevrilmesin).
pub fn ad_gecerli(ad: &str) -> bool {
    let n = js_uzunlugu(ad);
    (1..=AD_EN_COK).contains(&n)
        && !ad.trim().is_empty()
        && !ad.chars().any(|c| c.is_control() || bicim_karakteri(c))
}

/// Unicode `Cf` (biçim), `Zl`/`Zp` ve `Default_Ignorable_Code_Point` karakterleri (Hangul dolgu harfleri, varyasyon
/// seçicileri dahil) ve görünmez Braille boşluğu: ad boş ya da başka bir ad gibi görünmesin (güvenlik denetimi G3-4).
fn bicim_karakteri(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x034F | 0x0600..=0x0605 | 0x061C | 0x06DD | 0x070F | 0x0890..=0x0891 | 0x08E2
        | 0x115F..=0x1160 | 0x17B4..=0x17B5 | 0x180B..=0x180F | 0x200B..=0x200F | 0x2028..=0x202E
        | 0x2060..=0x206F | 0x2800 | 0x3164 | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFFB
        | 0x110BD | 0x110CD | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A
        | 0xE0000..=0xE0FFF)
}

/// Renk: `#rrggbb` (küçük harf onaltılık).
pub fn renk_gecerli(r: &str) -> bool {
    r.len() == 7
        && r.starts_with('#')
        && r[1..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `karakterler` iletisini denetler: tür, dil, en çok 32 öğe, kimlik, ad ve renk biçimi, kimlik tekrarı yok, en çok bir lider.
/// Geçmezse `None` (sözleşme ihlali).
pub fn kadro_coz(k: KarakterlerIletisi) -> Option<(Dil, Vec<KarakterOgesi>)> {
    let dil = match k.dil.as_str() {
        "tr" => Dil::Tr,
        "en" => Dil::En,
        _ => return None,
    };
    if k.tur != "karakterler" || k.liste.len() > KADRO_EN_COK {
        return None;
    }
    let mut kimlikler = std::collections::HashSet::new();
    let mut lider = 0;
    for o in &k.liste {
        if !kimlik_gecerli(&o.id)
            || !ad_gecerli(&o.ad)
            || !renk_gecerli(&o.renk)
            || !kimlikler.insert(o.id.as_str())
        {
            return None;
        }
        lider += usize::from(o.lider);
    }
    if lider > 1 {
        return None;
    }
    Some((dil, k.liste))
}

/// `ac` argümanları.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcArg {
    pub adres: String,
}

/// `baglanti` argümanları (W-072): sayfada aranan bağlantının adresi.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BaglantiArg {
    pub adres: String,
}

/// `oku` ve `durdur` argümanları (boş nesne).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BosArg {}

/// `yaz` argümanları.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YazArg {
    pub hedef: String,
    pub metin: String,
    /// İsteğe bağlı: adımın izin verildiği köken; sayfanın o anki kökeni bu değilse hiçbir şey yazılmaz (`koken_degisti`).
    #[serde(default)]
    pub koken: Option<String>,
    /// W-072: hedef yalnız alanın görünen tanımıyla birebir eşleşir (`name`, `id`, içeren eşleşme ve CSS seçici yok).
    #[serde(default)]
    pub birebir: bool,
}

/// `tikla` argümanları.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TiklaArg {
    pub hedef: String,
    /// İsteğe bağlı: adımın izin verildiği köken (`yaz` ile aynı kural).
    #[serde(default)]
    pub koken: Option<String>,
    /// W-072: hedef yalnız öğenin görünen tanımıyla birebir eşleşir (`yaz` ile aynı kural).
    #[serde(default)]
    pub birebir: bool,
}

/// `kaydir` argümanları.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KaydirArg {
    pub yon: String,
    pub miktar: Option<u32>,
}

/// Bir dizgenin JavaScript uzunluğu (UTF-16 birimi; mimlet-web zod şemalarının `max`'ı bununla sayar).
pub fn js_uzunlugu(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Komutun hata kodu (kapalı liste; serbest metin istemciye gitmez).
pub type Kod = &'static str;

/// Program → istemci iletileri.
#[derive(Debug, Serialize)]
#[serde(tag = "tur", rename_all = "snake_case")]
pub enum Giden {
    /// El sıkışma tamam.
    Hazir {
        surum: u32,
        program: &'static str,
        /// Denetlenen sekmenin o anki kökeni (yoksa `null`).
        koken: Option<String>,
    },
    /// Komutun sonucu.
    Sonuc {
        no: u64,
        tamam: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        veri: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        kod: Option<Kod>,
    },
    /// Denetlenen sekmenin üst çerçevesinin kökeni değişti.
    Sayfa { koken: Option<String> },
    /// Kullanıcı Chrome'daki kapsülde bir düğmeye bastı (yalnız gerçek kullanıcı tıklaması): `durdur` ya da `baslat`.
    Dugme { dugme: &'static str },
}

impl Giden {
    pub fn tamam(no: u64, veri: Value) -> Self {
        Giden::Sonuc {
            no,
            tamam: true,
            veri: Some(veri),
            kod: None,
        }
    }

    pub fn hata(no: u64, kod: Kod) -> Self {
        Giden::Sonuc {
            no,
            tamam: false,
            veri: None,
            kod: Some(kod),
        }
    }

    pub fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| String::from("{}"))
    }
}

/// WebSocket kapanış kodları (4000–4999 uygulamaya ayrılmıştır).
pub mod kapanis {
    /// İlk ileti bozuk ya da `merhaba` değil; ya da sonraki ileti bozuk.
    pub const ILETI_GECERSIZ: u16 = 4400;
    /// Belirteç geçersiz (neden söylenmez).
    pub const BELIRTEC_GECERSIZ: u16 = 4401;
    /// 5 sn içinde geçerli `merhaba` gelmedi.
    pub const ZAMAN_ASIMI: u16 = 4408;
    /// Desteklenmeyen sözleşme sürümü.
    pub const SURUM: u16 = 4426;
}

#[cfg(test)]
mod sinama {
    use super::*;
    use serde_json::json;

    #[test]
    fn giden_bicimi() {
        assert_eq!(
            Giden::tamam(3, json!({"a": 1})).json(),
            r#"{"tur":"sonuc","no":3,"tamam":true,"veri":{"a":1}}"#
        );
        assert_eq!(
            Giden::hata(4, "ozel_adres").json(),
            r#"{"tur":"sonuc","no":4,"tamam":false,"kod":"ozel_adres"}"#
        );
        assert_eq!(
            Giden::Sayfa { koken: None }.json(),
            r#"{"tur":"sayfa","koken":null}"#
        );
        assert_eq!(
            Giden::Dugme { dugme: "durdur" }.json(),
            r#"{"tur":"dugme","dugme":"durdur"}"#
        );
    }

    #[test]
    fn bilinmeyen_alan_reddedilir() {
        assert!(serde_json::from_str::<YazArg>(r#"{"hedef":"a","metin":"b","x":1}"#).is_err());
        assert!(serde_json::from_str::<BosArg>(r#"{"x":1}"#).is_err());
        assert!(serde_json::from_str::<BosArg>("{}").is_ok());
        assert!(
            serde_json::from_str::<KomutIletisi>(
                r#"{"tur":"komut","no":1,"komut":"oku","argumanlar":{},"ek":0}"#
            )
            .is_err()
        );
    }

    #[test]
    fn js_uzunlugu_utf16() {
        assert_eq!(js_uzunlugu("abc"), 3);
        assert_eq!(js_uzunlugu("ş"), 1);
        assert_eq!(js_uzunlugu("😀"), 2);
    }

    fn liste(l: Vec<Value>) -> Option<(Dil, Vec<KarakterOgesi>)> {
        let v = json!({"tur": "karakterler", "dil": "tr", "liste": l});
        serde_json::from_value::<KarakterlerIletisi>(v)
            .ok()
            .and_then(kadro_coz)
    }

    fn oge(id: &str, ad: &str, renk: &str, lider: bool) -> Value {
        json!({"id": id, "ad": ad, "renk": renk, "lider": lider})
    }

    #[test]
    fn v2_karakterler_semasi() {
        let (dil, l) = liste(vec![
            oge("a-1", "Ember", "#ff7a1a", true),
            oge("b_2", "Moss", "#2fa36b", false),
        ])
        .unwrap();
        assert_eq!(dil, Dil::Tr);
        assert_eq!(l.len(), 2);
        let coz = |v: Value| {
            serde_json::from_value::<KarakterlerIletisi>(v)
                .ok()
                .and_then(kadro_coz)
        };
        assert_eq!(
            coz(json!({"tur": "karakterler", "dil": "en", "liste": []})).map(|k| k.0),
            Some(Dil::En)
        );
        // Dil, tür, bilinmeyen alan.
        assert!(coz(json!({"tur": "karakterler", "dil": "de", "liste": []})).is_none());
        assert!(coz(json!({"tur": "x", "dil": "tr", "liste": []})).is_none());
        assert!(coz(json!({"tur": "karakterler", "dil": "tr", "liste": [], "ek": 1})).is_none());
        assert!(
            coz(json!({"tur": "karakterler", "dil": "tr", "liste": [
                {"id": "a", "ad": "A", "renk": "#000000", "lider": false, "x": 1}
            ]}))
            .is_none()
        );
        // Kimlik biçimi.
        assert!(liste(vec![oge("", "A", "#000000", false)]).is_none());
        assert!(liste(vec![oge("a b", "A", "#000000", false)]).is_none());
        assert!(liste(vec![oge("a/b", "A", "#000000", false)]).is_none());
        assert!(liste(vec![oge(&"a".repeat(65), "A", "#000000", false)]).is_none());
        assert!(liste(vec![oge(&"a".repeat(64), "A", "#000000", false)]).is_some());
        // Ad: 1–40 UTF-16 birimi; denetim ve biçim karakteri yok.
        assert!(liste(vec![oge("a", "", "#000000", false)]).is_none());
        assert!(liste(vec![oge("a", "   ", "#000000", false)]).is_none());
        assert!(liste(vec![oge("a", &"ş".repeat(40), "#000000", false)]).is_some());
        assert!(liste(vec![oge("a", &"ş".repeat(41), "#000000", false)]).is_none());
        assert!(liste(vec![oge("a", &"😀".repeat(20), "#000000", false)]).is_some());
        assert!(liste(vec![oge("a", &"😀".repeat(21), "#000000", false)]).is_none());
        for kotu in [
            "A\nB",
            "A\tB",
            "A\u{7}B",
            "A\u{202e}B",
            "A\u{200b}B",
            "A\u{2028}B",
            "\u{feff}A",
            "\u{3164}",
            "A\u{3164}",
            "\u{115f}\u{1160}",
            "\u{ffa0}",
            "\u{2800}",
            "A\u{34f}",
            "A\u{fe0f}",
            "A\u{e0100}",
            "A\u{180b}",
        ] {
            assert!(
                liste(vec![oge("a", kotu, "#000000", false)]).is_none(),
                "{kotu:?}"
            );
        }
        assert!(liste(vec![oge("a", "Çağrı Ş.", "#000000", false)]).is_some());
        // Renk: yalnız küçük harf #rrggbb.
        for r in ["#FF7A1A", "ff7a1a", "#ff7a1", "#ff7a1a0", "#gg0000", "red", ""] {
            assert!(liste(vec![oge("a", "A", r, false)]).is_none(), "{r}");
        }
        // En çok bir lider, kimlik tekrarı yok, en çok 32 öğe.
        assert!(
            liste(vec![
                oge("a", "A", "#000000", true),
                oge("b", "B", "#000000", true)
            ])
            .is_none()
        );
        assert!(
            liste(vec![
                oge("a", "A", "#000000", false),
                oge("a", "B", "#000000", false)
            ])
            .is_none()
        );
        let otuz_iki: Vec<_> = (0..32)
            .map(|i| oge(&format!("k{i}"), "A", "#000000", false))
            .collect();
        assert!(liste(otuz_iki.clone()).is_some());
        let mut otuz_uc = otuz_iki;
        otuz_uc.push(oge("son", "A", "#000000", false));
        assert!(liste(otuz_uc).is_none());
    }

    #[test]
    fn v2_gorev_ve_komut() {
        let g: GorevIletisi = serde_json::from_str(r#"{"tur":"gorev","hal":"durduruldu"}"#).unwrap();
        assert_eq!(GorevHali::coz(&g.hal), Some(GorevHali::Durduruldu));
        assert_eq!(GorevHali::coz("bekle"), None);
        assert!(serde_json::from_str::<GorevIletisi>(r#"{"tur":"gorev","hal":"bos","x":1}"#).is_err());
        let k: KomutIletisi =
            serde_json::from_str(r#"{"tur":"komut","no":1,"komut":"oku","argumanlar":{},"karakter":"a-1"}"#)
                .unwrap();
        assert_eq!(k.karakter.as_deref(), Some("a-1"));
        let k: KomutIletisi =
            serde_json::from_str(r#"{"tur":"komut","no":1,"komut":"oku","argumanlar":{}}"#).unwrap();
        assert_eq!(k.karakter, None);
    }
}
