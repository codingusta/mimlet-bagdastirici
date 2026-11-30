// SPDX-License-Identifier: Apache-2.0
//! Mimlet ile program arasındaki ileti sözleşmesi, sürüm 1 (`docs/protokol.md`; mimlet-web'de aynı sürümle
//! `docs/protokol-bagdastirici.md`). Bütün iletiler UTF-8 JSON metin çerçevesidir; bilinmeyen alan kabul edilmez.
//!
//! İstemci → program: `merhaba` (yalnız ilk ileti), `komut`.
//! Program → istemci: `hazir`, `sonuc`, `sayfa`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Sözleşmenin sürümü.
pub const SURUM: u32 = 1;
/// İstemciden gelen bir iletinin en büyük boyu (bayt).
pub const ILETI_EN_COK: usize = 32 * 1024;
/// El sıkışmanın (geçerli `merhaba`) en uzun süresi (ms).
pub const EL_SIKISMA_MS: u64 = 5_000;
/// JavaScript'in güvenli tamsayı üst sınırı (`no` için).
pub const NO_EN_COK: u64 = (1 << 53) - 1;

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
}

/// `ac` argümanları.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcArg {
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
}

/// `tikla` argümanları.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TiklaArg {
    pub hedef: String,
    /// İsteğe bağlı: adımın izin verildiği köken (`yaz` ile aynı kural).
    #[serde(default)]
    pub koken: Option<String>,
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

    #[test]
    fn giden_bicimi() {
        assert_eq!(
            Giden::tamam(3, serde_json::json!({"a": 1})).json(),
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
}
