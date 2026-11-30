// SPDX-License-Identifier: Apache-2.0
//! Tek Başlat/Durdur kapsülünün durum makinesi (ADR 0010 madde 5; W-071; protokol v2 `gorev`, `dugme`, `duraklatildi`).
//!
//! - **Durdur** (yalnız gerçek kullanıcı tıklaması): program Mimlet'i beklemeden süren komutu keser ve **bekletmeye** geçer;
//!   bekletmede her komut `duraklatildi` alır. Mimlet'e `dugme: durdur` gider; Mimlet görevi durdurup `gorev` ile yanıtlayana
//!   dek (onay) eski `hal=calisiyor` bekletmeyi kaldırmaz (iletiler çaprazlaşabilir).
//! - Bekletme yalnız Mimlet `gorev hal=calisiyor` (yeni istek ya da sürdürme) ya da `hal=bos` gönderince kalkar. Mimlet'in
//!   kendi Durdur'u (`hal=durduruldu`) da bekletmeye geçirir ve süren komutu keser.
//! - **Başlat** yalnız `hal=durduruldu` iken, onay beklenmiyorken ve komut sürmüyorken açıktır; basılınca program yalnız
//!   `dugme: baslat` gönderir, bekletmeyi kendisi kaldırmaz. Bekletmede komut yürümediği için yapay zekâ Başlat'a basamaz.
//! - Basma oranı sınırlıdır: iki basma arası en az `ARALIK`, `PENCERE` içinde en çok `PENCERE_EN_COK` basma (fazlası yok
//!   sayılır).
//!
//! Durum bağlantılar arasında korunur (Mimlet sayfası yeniden bağlanabilir); onay beklenirken yeniden bağlanılırsa
//! `dugme: durdur` yeniden gönderilir. Hesap değişince sıfırlanır.

use crate::protokol::GorevHali;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// İki düğme basması arasındaki en kısa süre.
pub const ARALIK: Duration = Duration::from_millis(400);
/// Oran penceresi ve penceredeki en çok basma.
pub const PENCERE: Duration = Duration::from_secs(10);
pub const PENCERE_EN_COK: usize = 8;

/// Düğme basmasının sonucu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Karar {
    /// Mimlet'e `dugme` gönderilir (`durdur`: süren komut ayrıca kesilir).
    Gonder(&'static str),
    /// Yok sayıldı (kapalı neden kodu: `oran`, `gecersiz`).
    Yoksay(&'static str),
}

/// Kapsülün görünümü (katmana gider).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gorunum {
    /// `calisiyor`, `durduruldu` ya da `hazir`.
    pub hal: &'static str,
    pub durdur_acik: bool,
    pub baslat_acik: bool,
}

/// Kapsülün durumu.
#[derive(Debug)]
pub struct Kapsul {
    hal: GorevHali,
    bekletme: bool,
    onay_bekleniyor: bool,
    baslat_gonderildi: bool,
    basmalar: VecDeque<Instant>,
}

impl Default for Kapsul {
    fn default() -> Self {
        Self::yeni()
    }
}

impl Kapsul {
    pub fn yeni() -> Self {
        Self {
            hal: GorevHali::Bos,
            bekletme: false,
            onay_bekleniyor: false,
            baslat_gonderildi: false,
            basmalar: VecDeque::new(),
        }
    }

    /// Bekletmede mi (komutlar `duraklatildi` alır).
    pub fn bekletmede(&self) -> bool {
        self.bekletme
    }

    /// Kullanıcının Durdur'u Mimlet'e iletildi ama Mimlet henüz `gorev` ile yanıtlamadı.
    pub fn onay_bekleniyor(&self) -> bool {
        self.onay_bekleniyor
    }

    /// Mimlet'in bildirdiği hal.
    pub fn hal(&self) -> GorevHali {
        self.hal
    }

    fn oran(&mut self, simdi: Instant) -> bool {
        while self
            .basmalar
            .front()
            .is_some_and(|t| simdi.saturating_duration_since(*t) > PENCERE)
        {
            self.basmalar.pop_front();
        }
        let yakin = self
            .basmalar
            .back()
            .is_some_and(|t| simdi.saturating_duration_since(*t) < ARALIK);
        let dolu = self.basmalar.len() >= PENCERE_EN_COK;
        self.basmalar.push_back(simdi);
        if self.basmalar.len() > PENCERE_EN_COK * 2 {
            self.basmalar.pop_front();
        }
        !yakin && !dolu
    }

    /// Kullanıcı kapsülde Durdur'a bastı. `komut_suruyor`: programda bir komut yürüyor.
    pub fn durdur_basildi(&mut self, simdi: Instant, komut_suruyor: bool) -> Karar {
        if !self.oran(simdi) {
            return Karar::Yoksay("oran");
        }
        if self.bekletme || (self.hal != GorevHali::Calisiyor && !komut_suruyor) {
            return Karar::Yoksay("gecersiz");
        }
        self.bekletme = true;
        self.onay_bekleniyor = true;
        self.baslat_gonderildi = false;
        Karar::Gonder("durdur")
    }

    /// Kullanıcı kapsülde Başlat'a bastı.
    pub fn baslat_basildi(&mut self, simdi: Instant, komut_suruyor: bool) -> Karar {
        if !self.oran(simdi) {
            return Karar::Yoksay("oran");
        }
        if !self.baslat_acik() || komut_suruyor {
            return Karar::Yoksay("gecersiz");
        }
        self.baslat_gonderildi = true;
        Karar::Gonder("baslat")
    }

    fn baslat_acik(&self) -> bool {
        self.hal == GorevHali::Durduruldu && self.bekletme && !self.onay_bekleniyor && !self.baslat_gonderildi
    }

    /// Mimlet `gorev` gönderdi. Dönen değer doğruysa süren komut kesilmelidir (`hal=durduruldu`).
    pub fn gorev(&mut self, hal: GorevHali) -> bool {
        self.baslat_gonderildi = false;
        match hal {
            GorevHali::Calisiyor => {
                // Kullanıcının Durdur'u Mimlet'e iletildi ama işlenmedi: bu eski bir haldir, bekletme kalkmaz.
                if !self.onay_bekleniyor {
                    self.hal = GorevHali::Calisiyor;
                    self.bekletme = false;
                }
                false
            }
            GorevHali::Bos => {
                self.hal = GorevHali::Bos;
                self.bekletme = false;
                self.onay_bekleniyor = false;
                false
            }
            GorevHali::Durduruldu => {
                self.hal = GorevHali::Durduruldu;
                self.bekletme = true;
                self.onay_bekleniyor = false;
                true
            }
        }
    }

    /// Yeni bir Mimlet bağlantısı kuruldu: onay bekleniyorsa `dugme: durdur` yeniden gönderilmelidir.
    pub fn durdur_yinelenmeli(&self) -> bool {
        self.onay_bekleniyor
    }

    /// Hesap değişti: önceki hesabın görevi bu hesabı bağlamaz.
    pub fn sifirla(&mut self) {
        *self = Self::yeni();
    }

    pub fn gorunum(&self) -> Gorunum {
        let hal = if self.bekletme || self.hal == GorevHali::Durduruldu {
            "durduruldu"
        } else if self.hal == GorevHali::Calisiyor {
            "calisiyor"
        } else {
            "hazir"
        };
        Gorunum {
            hal,
            durdur_acik: self.hal == GorevHali::Calisiyor && !self.bekletme,
            baslat_acik: self.baslat_acik(),
        }
    }
}

#[cfg(test)]
mod sinama {
    use super::*;

    fn t0() -> Instant {
        Instant::now()
    }

    #[test]
    fn baslangic_hazir_ve_dugmeler_kapali() {
        let k = Kapsul::yeni();
        assert_eq!(
            k.gorunum(),
            Gorunum {
                hal: "hazir",
                durdur_acik: false,
                baslat_acik: false
            }
        );
        assert!(!k.bekletmede());
    }

    #[test]
    fn durdur_bekletir_onaydan_once_calisiyor_kaldirmaz() {
        let mut k = Kapsul::yeni();
        let t = t0();
        assert!(!k.gorev(GorevHali::Calisiyor));
        assert_eq!(k.gorunum().hal, "calisiyor");
        assert!(k.gorunum().durdur_acik);
        assert_eq!(k.durdur_basildi(t, true), Karar::Gonder("durdur"));
        assert!(k.bekletmede());
        assert_eq!(k.gorunum().hal, "durduruldu");
        assert!(!k.gorunum().durdur_acik);
        // Onay gelmeden Başlat kapalı; eski "calisiyor" bekletmeyi kaldırmaz.
        assert!(!k.gorunum().baslat_acik);
        k.gorev(GorevHali::Calisiyor);
        assert!(k.bekletmede());
        assert_eq!(k.baslat_basildi(t + ARALIK * 2, false), Karar::Yoksay("gecersiz"));
        // Mimlet durdurdu: Başlat açılır, bekletme sürer.
        assert!(k.gorev(GorevHali::Durduruldu));
        assert!(k.bekletmede());
        assert!(k.gorunum().baslat_acik);
        // Başlat yalnız olayı gönderir; bekletme Mimlet "calisiyor" diyene dek sürer; ikinci Başlat gitmez.
        assert_eq!(k.baslat_basildi(t + ARALIK * 4, false), Karar::Gonder("baslat"));
        assert!(k.bekletmede());
        assert!(!k.gorunum().baslat_acik);
        assert_eq!(k.baslat_basildi(t + ARALIK * 6, false), Karar::Yoksay("gecersiz"));
        k.gorev(GorevHali::Calisiyor);
        assert!(!k.bekletmede());
        assert_eq!(k.gorunum().hal, "calisiyor");
    }

    #[test]
    fn baslat_yalniz_durduruldu_iken_ve_komut_surmuyorken() {
        let mut k = Kapsul::yeni();
        let t = t0();
        assert_eq!(k.baslat_basildi(t, false), Karar::Yoksay("gecersiz"));
        k.gorev(GorevHali::Calisiyor);
        assert_eq!(k.baslat_basildi(t + ARALIK * 2, false), Karar::Yoksay("gecersiz"));
        // Mimlet'in kendi Durdur'u: bekletme, süren komut kesilir.
        assert!(k.gorev(GorevHali::Durduruldu));
        assert!(k.bekletmede());
        assert_eq!(k.baslat_basildi(t + ARALIK * 4, true), Karar::Yoksay("gecersiz"));
        assert_eq!(k.baslat_basildi(t + ARALIK * 6, false), Karar::Gonder("baslat"));
        // Mimlet sürdüremedi (ör. dünya değişti): hal=bos bekletmeyi kaldırır.
        k.gorev(GorevHali::Bos);
        assert!(!k.bekletmede());
        assert_eq!(k.gorunum().hal, "hazir");
    }

    #[test]
    fn durdur_gecersizken_yok_sayilir() {
        let mut k = Kapsul::yeni();
        let t = t0();
        // Görev yok, komut yok.
        assert_eq!(k.durdur_basildi(t, false), Karar::Yoksay("gecersiz"));
        // Görev yok ama komut sürüyor: durdurmak her zaman güvenlidir.
        assert_eq!(k.durdur_basildi(t + ARALIK * 2, true), Karar::Gonder("durdur"));
        // Zaten bekletmede.
        assert_eq!(k.durdur_basildi(t + ARALIK * 4, true), Karar::Yoksay("gecersiz"));
        assert!(k.durdur_yinelenmeli());
        k.gorev(GorevHali::Bos);
        assert!(!k.durdur_yinelenmeli());
        assert!(!k.bekletmede());
    }

    #[test]
    fn basma_orani_sinirli() {
        let mut k = Kapsul::yeni();
        let t = t0();
        k.gorev(GorevHali::Calisiyor);
        assert_eq!(k.durdur_basildi(t, false), Karar::Gonder("durdur"));
        k.gorev(GorevHali::Durduruldu);
        // 400 ms içindeki ikinci basma.
        assert_eq!(
            k.baslat_basildi(t + Duration::from_millis(100), false),
            Karar::Yoksay("oran")
        );
        assert_eq!(
            k.baslat_basildi(t + Duration::from_millis(600), false),
            Karar::Gonder("baslat")
        );
        // Pencerede en çok 8 basma: aralıklı basmalar da sınırlanır.
        let mut k = Kapsul::yeni();
        let mut gecen = 0;
        for n in 0..20u64 {
            k.gorev(GorevHali::Calisiyor);
            if let Karar::Gonder(_) = k.durdur_basildi(t + Duration::from_millis(450 * n), false) {
                gecen += 1;
            }
            k.gorev(GorevHali::Bos);
        }
        assert_eq!(gecen, PENCERE_EN_COK);
        // Pencere geçince yeniden basılır.
        k.gorev(GorevHali::Calisiyor);
        assert_eq!(
            k.durdur_basildi(t + Duration::from_secs(60), false),
            Karar::Gonder("durdur")
        );
    }

    #[test]
    fn sifirla_temiz_baslangic() {
        let mut k = Kapsul::yeni();
        k.gorev(GorevHali::Durduruldu);
        assert!(k.bekletmede());
        k.sifirla();
        assert!(!k.bekletmede());
        assert_eq!(k.hal(), GorevHali::Bos);
    }
}
