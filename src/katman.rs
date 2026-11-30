// SPDX-License-Identifier: Apache-2.0
//! Chrome sekmesindeki katmanın durumu (ADR 0010 madde 5; W-071): kadro (ad, renk, hapın yazı rengi, lider), dil, kapsülün
//! görünümü ve imleçlerin son konumları. Katmanın kendisi `js/katman.js`'tir; durum ona `__mimletKatman.durum(...)` ile
//! sürümlü olarak verilir (eski sürüm yok sayılır).
//!
//! Hapın yazı rengi beyaz ya da koyudur: karakterin rengiyle karşıtlığı (WCAG 2.x) yüksek olan seçilir; ikisinden biri 4,5:1'i
//! geçiyorsa seçilen de geçer.

use crate::kapsul::Gorunum;
use crate::protokol::{Dil, KarakterOgesi};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Hapın koyu yazı rengi (neredeyse siyah: orta tonlu mavide bile 4,5:1).
pub const KOYU: &str = "#0a0b0d";
/// Hapın açık yazı rengi.
pub const BEYAZ: &str = "#ffffff";

const KATMAN_JS: &str = include_str!("js/katman.js");

/// Katmanın kadrodaki bir karakteri.
#[derive(Debug, Clone, PartialEq)]
pub struct KatmanKarakteri {
    pub id: String,
    pub ad: String,
    pub renk: String,
    /// Hapın yazı rengi (`BEYAZ` ya da `KOYU`).
    pub yazi: &'static str,
    pub lider: bool,
}

/// Katmanın durumu.
#[derive(Debug, Clone)]
pub struct KatmanDurumu {
    /// Mimlet bağlı mı (değilse katman kalkar).
    pub bagli: bool,
    pub dil: Dil,
    pub karakterler: Vec<KatmanKarakteri>,
    pub gorunum: Gorunum,
    /// İmleçlerin son konumu, görünür alanın oranı olarak (yeni belgede imleç orada başlar).
    pub konumlar: HashMap<String, (f64, f64)>,
    /// Her değişiklikte artar (katman eski sürümü yok sayar).
    pub surum: u64,
}

impl Default for KatmanDurumu {
    fn default() -> Self {
        Self {
            bagli: false,
            dil: Dil::Tr,
            karakterler: Vec::new(),
            gorunum: Gorunum {
                hal: "hazir",
                durdur_acik: false,
                baslat_acik: false,
            },
            konumlar: HashMap::new(),
            surum: 0,
        }
    }
}

impl KatmanDurumu {
    /// Kadroyu ayarlar (yazı renkleri burada seçilir); listede olmayan karakterlerin konumları düşer.
    pub fn kadro(&mut self, dil: Dil, liste: Vec<KarakterOgesi>) {
        self.dil = dil;
        self.karakterler = liste
            .into_iter()
            .map(|o| KatmanKarakteri {
                yazi: yazi_rengi(&o.renk),
                id: o.id,
                ad: o.ad,
                renk: o.renk,
                lider: o.lider,
            })
            .collect();
        let kimlikler: Vec<&str> = self.karakterler.iter().map(|k| k.id.as_str()).collect();
        self.konumlar.retain(|id, _| kimlikler.contains(&id.as_str()));
    }

    /// Karakter son kadroda mı (`komut`'un `karakter`'i).
    pub fn karakter_var(&self, id: &str) -> bool {
        self.karakterler.iter().any(|k| k.id == id)
    }

    /// Katmana giden durum (JSON). Adlar yalnız `textContent` ile yazılır.
    pub fn json(&self) -> Value {
        let konumlar: serde_json::Map<String, Value> = self
            .konumlar
            .iter()
            .map(|(id, (fx, fy))| (id.clone(), json!([fx, fy])))
            .collect();
        json!({
            "surum": self.surum,
            "bagli": self.bagli,
            "dil": self.dil.kod(),
            "hal": self.gorunum.hal,
            "durdur_acik": self.gorunum.durdur_acik,
            "baslat_acik": self.gorunum.baslat_acik,
            "karakterler": self.karakterler.iter().map(|k| json!({
                "id": k.id, "ad": k.ad, "renk": k.renk, "yazi": k.yazi, "lider": k.lider,
            })).collect::<Vec<_>>(),
            "konumlar": konumlar,
        })
    }
}

/// `#rrggbb` → doğrusal sRGB bileşenleriyle göreli parlaklık (WCAG 2.x).
pub fn parlaklik(renk: &str) -> Option<f64> {
    if renk.len() != 7 || !renk.starts_with('#') {
        return None;
    }
    let bilesen = |i: usize| -> Option<f64> {
        let v = u8::from_str_radix(renk.get(i..i + 2)?, 16).ok()? as f64 / 255.0;
        Some(if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        })
    };
    Some(0.2126 * bilesen(1)? + 0.7152 * bilesen(3)? + 0.0722 * bilesen(5)?)
}

/// İki rengin karşıtlık oranı (1–21).
pub fn karsitlik(a: &str, b: &str) -> f64 {
    match (parlaklik(a), parlaklik(b)) {
        (Some(x), Some(y)) => (x.max(y) + 0.05) / (x.min(y) + 0.05),
        _ => 1.0,
    }
}

/// Hapın yazı rengi: beyaz ya da koyu, karakterin rengiyle karşıtlığı yüksek olan.
pub fn yazi_rengi(renk: &str) -> &'static str {
    if karsitlik(renk, BEYAZ) >= karsitlik(renk, KOYU) {
        BEYAZ
    } else {
        KOYU
    }
}

/// Her yeni belgede yalıtılmış dünyada çalışacak katman betiği (bağlamanın adı gömülü).
pub fn betik(baglama: &str) -> String {
    let betik = KATMAN_JS.trim_end().trim_end_matches(';');
    format!("{betik}({});", Value::String(baglama.to_string()))
}

/// Katmanın bir işlevini çağıran ifade; katmanın durum sürümü eskiyse önce durumu verir (yeni belgede yoklamayı beklemeden
/// imleç hareket etsin). Katman yoksa `null`.
pub fn cagri_ifadesi(d: &KatmanDurumu, cagri: &str) -> String {
    format!(
        "(() => {{ const k = globalThis.__mimletKatman; if (!k) return null; if (k.surumu() < {}) k.durum({}); return k.{cagri}; }})()",
        d.surum,
        d.json()
    )
}

/// Katmana durumu veren ifade.
pub fn durum_ifadesi(d: &KatmanDurumu) -> String {
    format!(
        "(() => {{ const k = globalThis.__mimletKatman; if (k) k.durum({}); return k !== undefined; }})()",
        d.json()
    )
}

#[cfg(test)]
mod sinama {
    use super::*;

    #[test]
    fn karsitlik_secimi() {
        // WCAG örnekleri: siyah/beyaz 21, aynı renk 1.
        assert!((karsitlik("#000000", "#ffffff") - 21.0).abs() < 1e-9);
        assert!((karsitlik("#777777", "#777777") - 1.0).abs() < 1e-9);
        // Mimlet'in beş standart rengi (küçük harf) ve seçilen yazının karşıtlığı en az 4,5.
        for renk in ["#ff7a1a", "#2fa36b", "#3a7bd5", "#7b4bb7", "#e0a800", "#f6c531"] {
            let yazi = yazi_rengi(renk);
            let oran = karsitlik(renk, yazi);
            assert!(oran >= 4.5, "{renk} → {yazi}: {oran:.2}");
        }
        assert_eq!(yazi_rengi("#ff7a1a"), KOYU);
        assert_eq!(yazi_rengi("#7b4bb7"), BEYAZ);
        assert_eq!(yazi_rengi("#000000"), BEYAZ);
        assert_eq!(yazi_rengi("#ffffff"), KOYU);
        // Bozuk renk: oran 1, beyaz seçilir (renk zaten şemada denetlenir).
        assert_eq!(parlaklik("#12345"), None);
        assert_eq!(parlaklik("#gg0000"), None);
    }

    #[test]
    fn kadro_ve_json() {
        let mut d = KatmanDurumu::default();
        d.konumlar.insert(String::from("eski"), (0.1, 0.2));
        d.konumlar.insert(String::from("a"), (0.5, 0.5));
        d.kadro(
            Dil::En,
            vec![KarakterOgesi {
                id: String::from("a"),
                ad: String::from("<b>Ember</b>"),
                renk: String::from("#ff7a1a"),
                lider: true,
            }],
        );
        assert!(d.karakter_var("a"));
        assert!(!d.karakter_var("eski"));
        assert!(!d.konumlar.contains_key("eski"));
        let j = d.json();
        assert_eq!(j["dil"], "en");
        assert_eq!(j["karakterler"][0]["yazi"], KOYU);
        assert_eq!(j["karakterler"][0]["ad"], "<b>Ember</b>");
        assert_eq!(j["konumlar"]["a"], json!([0.5, 0.5]));
        // İfadede ad JSON dizgesi olarak durur (betik olarak çalışmaz).
        let ifade = durum_ifadesi(&d);
        assert!(ifade.contains(r#""ad":"<b>Ember</b>""#));
    }

    #[test]
    fn betik_bicimi() {
        let b = betik("__mimletDugme_x");
        assert!(b.ends_with(r#"})("__mimletDugme_x");"#), "{}", &b[b.len() - 30..]);
        assert!(b.contains("SPDX-License-Identifier"));
        let d = KatmanDurumu::default();
        assert!(cagri_ifadesi(&d, "git(\"a\")").contains("k.surumu() < 0"));
    }
}
