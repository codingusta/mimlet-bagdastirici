// SPDX-License-Identifier: Apache-2.0
//! Mimlet'in bağlandığı WebSocket sunucusu (ADR 0010 madde 2 ve 5; protokol v2).
//!
//! - Yalnız `127.0.0.1`'de dinler. Yükseltmeden önce: yol `/`, `Host` bu programın adresi, `Origin` izin listesinde
//!   birebir; değilse HTTP 403 (yol yanlışsa 404) ve bağlantı kurulmaz (T-4). Aynı anda tek Mimlet bağlantısı (409).
//! - Gelen ileti en çok `ILETI_EN_COK` bayttır. İlk ileti 5 sn içinde geçerli belirteçli `merhaba` olmalıdır.
//! - Komutlar sırayla yürür; süren komut varken gelen komut `mesgul` alır, `durdur` süren komutu keser.
//! - W-071: `karakterler` kadroyu ve dili katmana verir; `gorev` ve kapsülün düğmeleri `kapsul.rs` durum makinesinden
//!   geçer. Bekletmede her komut `duraklatildi` alır. Mimlet koparsa katman kalkar.

use crate::belirtec::Dogrulayici;
use crate::chrome::{Dugme, Tarayici};
use crate::kapsul::{Kapsul, Karar};
use crate::kayit;
use crate::koken;
use crate::komutlar::{self, Iptal};
use crate::protokol::{
    BosArg, EL_SIKISMA_MS, Giden, GorevHali, GorevIletisi, ILETI_EN_COK, KarakterlerIletisi, KomutIletisi,
    Merhaba, NO_EN_COK, SURUM, kadro_coz, kapanis,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Semaphore, mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::protocol::frame::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

/// Aynı anda el sıkışmadaki ya da açık en çok TCP bağlantısı.
const EN_COK_BAGLANTI: usize = 16;

/// Sunucunun paylaşılan durumu.
pub struct Paylasilan {
    pub port: u16,
    pub kokenler: Vec<String>,
    pub dogrulayici: Mutex<Dogrulayici>,
    pub tarayici: Arc<Tarayici>,
    mesgul: Arc<AtomicBool>,
    /// Kapsülün durum makinesi (bağlantılar arasında korunur; hesap değişince sıfırlanır).
    kapsul: std::sync::Mutex<Kapsul>,
}

impl Paylasilan {
    pub fn yeni(
        port: u16,
        kokenler: Vec<String>,
        dogrulayici: Dogrulayici,
        tarayici: Arc<Tarayici>,
    ) -> Arc<Self> {
        Arc::new(Self {
            port,
            kokenler,
            dogrulayici: Mutex::new(dogrulayici),
            tarayici,
            mesgul: Arc::new(AtomicBool::new(false)),
            kapsul: std::sync::Mutex::new(Kapsul::yeni()),
        })
    }

    /// Kapsülün durumunu değiştirir ve görünümü katmana verir.
    fn kapsul<R>(&self, f: impl FnOnce(&mut Kapsul) -> R) -> Option<R> {
        let mut k = self.kapsul.lock().ok()?;
        let r = f(&mut k);
        self.tarayici.katman_gorunum(k.gorunum());
        Some(r)
    }
}

/// Tek bağlantı yuvası: bırakılınca yuva boşalır.
struct Yuva(Arc<AtomicBool>);

impl Drop for Yuva {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn simdi_sn() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn ret_yaniti(durum: StatusCode) -> ErrorResponse {
    let mut y = ErrorResponse::new(None);
    *y.status_mut() = durum;
    y
}

/// Bağlantıları kabul eder; `kapat` gelince durur.
pub async fn dinle(dinleyici: TcpListener, p: Arc<Paylasilan>, mut kapat: oneshot::Receiver<()>) {
    let sinir = Arc::new(Semaphore::new(EN_COK_BAGLANTI));
    loop {
        tokio::select! {
            _ = &mut kapat => break,
            r = dinleyici.accept() => {
                let Ok((akim, uzak)) = r else { continue };
                if !uzak.ip().is_loopback() {
                    continue;
                }
                let Ok(izin) = sinir.clone().try_acquire_owned() else {
                    kayit::olay("baglanti_reddedildi", "cok_baglanti");
                    continue;
                };
                let p = p.clone();
                tokio::spawn(async move {
                    let _izin = izin;
                    baglanti(akim, p).await;
                });
            }
        }
    }
}

// Geri çağrının hata türü (`ErrorResponse`) tungstenite'in `Callback` sözleşmesidir.
#[allow(clippy::result_large_err)]
async fn baglanti(akim: TcpStream, p: Arc<Paylasilan>) {
    let yuva_hucresi: Arc<std::sync::Mutex<Option<(Yuva, String)>>> = Arc::new(std::sync::Mutex::new(None));
    let hucre = yuva_hucresi.clone();
    let pp = p.clone();
    let geri_cagri = move |istek: &Request, yanit: Response| -> Result<Response, ErrorResponse> {
        if istek.uri().path() != "/" || istek.uri().query().is_some() {
            kayit::olay("baglanti_reddedildi", "yol");
            return Err(ret_yaniti(StatusCode::NOT_FOUND));
        }
        let host = istek
            .headers()
            .get("host")
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        if !koken::host_gecerli(host, pp.port) {
            kayit::olay("baglanti_reddedildi", "host");
            return Err(ret_yaniti(StatusCode::FORBIDDEN));
        }
        let origin_sayisi = istek.headers().get_all("origin").iter().count();
        let origin = istek
            .headers()
            .get("origin")
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        if origin_sayisi != 1 || !koken::koken_izinli(origin, &pp.kokenler) {
            kayit::olay("baglanti_reddedildi", "koken");
            return Err(ret_yaniti(StatusCode::FORBIDDEN));
        }
        if pp
            .mesgul
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            kayit::olay("baglanti_reddedildi", "mesgul");
            return Err(ret_yaniti(StatusCode::CONFLICT));
        }
        if let Ok(mut h) = hucre.lock() {
            *h = Some((Yuva(pp.mesgul.clone()), origin.to_string()));
        }
        Ok(yanit)
    };
    let ayar = WebSocketConfig::default()
        .max_message_size(Some(ILETI_EN_COK))
        .max_frame_size(Some(ILETI_EN_COK));
    let ws = tokio::time::timeout(
        Duration::from_millis(EL_SIKISMA_MS),
        tokio_tungstenite::accept_hdr_async_with_config(akim, geri_cagri, Some(ayar)),
    )
    .await;
    let alinan = yuva_hucresi.lock().ok().and_then(|mut h| h.take());
    let (Ok(Ok(ws)), Some((yuva, origin))) = (ws, alinan) else {
        return;
    };
    oturum(ws, origin, p).await;
    drop(yuva);
}

type Ws = tokio_tungstenite::WebSocketStream<TcpStream>;

/// Kapanış çerçevesini gönderir; karşı tarafın kapanış yanıtı en çok 1 sn beklenir (yanıt vermeyen istemci yuvayı tutamaz).
async fn kapat(ws: &mut Ws, kod: u16, neden: &'static str) {
    let _ = tokio::time::timeout(
        Duration::from_secs(1),
        ws.close(Some(CloseFrame {
            code: CloseCode::from(kod),
            reason: neden.into(),
        })),
    )
    .await;
}

/// El sıkışma: ilk ileti 5 sn içinde geçerli `merhaba`. Geçerse belirtecin hesap özeti.
async fn el_sikis(ws: &mut Ws, origin: &str, p: &Paylasilan) -> Option<String> {
    let ilk = tokio::time::timeout(Duration::from_millis(EL_SIKISMA_MS), ws.next()).await;
    let metin = match ilk {
        Err(_) => {
            kayit::olay("el_sikisma", "zaman_asimi");
            kapat(ws, kapanis::ZAMAN_ASIMI, "zaman_asimi").await;
            return None;
        }
        Ok(Some(Ok(Message::Text(m)))) => m,
        Ok(_) => {
            kayit::olay("el_sikisma", "ileti_gecersiz");
            kapat(ws, kapanis::ILETI_GECERSIZ, "ileti_gecersiz").await;
            return None;
        }
    };
    let Ok(m) = serde_json::from_str::<Merhaba>(metin.as_str()) else {
        kayit::olay("el_sikisma", "ileti_gecersiz");
        kapat(ws, kapanis::ILETI_GECERSIZ, "ileti_gecersiz").await;
        return None;
    };
    if m.tur != "merhaba" {
        kayit::olay("el_sikisma", "ileti_gecersiz");
        kapat(ws, kapanis::ILETI_GECERSIZ, "ileti_gecersiz").await;
        return None;
    }
    if m.surum != SURUM {
        kayit::olay("el_sikisma", "surum");
        kapat(ws, kapanis::SURUM, "surum").await;
        return None;
    }
    let sonuc = p
        .dogrulayici
        .lock()
        .await
        .dogrula(&m.belirtec, origin, simdi_sn());
    match sonuc {
        Ok(e) => Some(e.hesap),
        Err(_) => {
            kayit::olay("el_sikisma", "belirtec_gecersiz");
            kapat(ws, kapanis::BELIRTEC_GECERSIZ, "belirtec_gecersiz").await;
            None
        }
    }
}

/// Süren komut.
struct Suren {
    no: u64,
    iptal: watch::Sender<bool>,
}

async fn oturum(mut ws: Ws, origin: String, p: Arc<Paylasilan>) {
    let Some(hesap) = el_sikis(&mut ws, &origin, &p).await else {
        return;
    };
    if p.tarayici.hesabi_ayarla(&hesap).await {
        p.kapsul(Kapsul::sifirla);
    }
    let hazir = Giden::Hazir {
        surum: SURUM,
        program: crate::SURUM,
        koken: p.tarayici.koken(),
    };
    if ws.send(Message::text(hazir.json())).await.is_err() {
        return;
    }
    kayit::durum("Mimlet bağlandı.", "Mimlet connected.");
    let mut dugme_rx = p.tarayici.dugme_izle();
    p.tarayici.katman_bagli(true);
    let (mut yazici, mut okuyucu) = ws.split();
    let (giden_tx, mut giden_rx) = mpsc::unbounded_channel::<Giden>();
    let yazma = tokio::spawn(async move {
        while let Some(g) = giden_rx.recv().await {
            if yazici.send(Message::text(g.json())).await.is_err() {
                break;
            }
        }
        let _ = yazici.close().await;
    });
    let mut koken_rx = p.tarayici.koken_izle();
    koken_rx.mark_unchanged();
    let (bitti_tx, mut bitti_rx) = mpsc::unbounded_channel::<u64>();
    let mut suren: Option<Suren> = None;
    // Kullanıcının Durdur'u önceki bağlantıda Mimlet'e ulaşmamış olabilir: yeniden gönderilir (Mimlet `gorev` ile yanıtlar).
    if p.kapsul(|k| k.durdur_yinelenmeli()).unwrap_or(false) {
        let _ = giden_tx.send(Giden::Dugme { dugme: "durdur" });
    }
    loop {
        tokio::select! {
            biased;
            Some(no) = bitti_rx.recv() => {
                if suren.as_ref().is_some_and(|s| s.no == no) {
                    suren = None;
                }
            }
            Ok(d) = dugme_rx.recv() => {
                let simdi = Instant::now();
                let komut_suruyor = suren.is_some();
                let karar = match d {
                    Dugme::Durdur => p.kapsul(|k| k.durdur_basildi(simdi, komut_suruyor)),
                    Dugme::Baslat => p.kapsul(|k| k.baslat_basildi(simdi, komut_suruyor)),
                };
                match karar {
                    Some(Karar::Gonder(ad)) => {
                        // Durdur Mimlet'i beklemeden süren komutu keser (`durduruldu`); bekletme kapsülde başladı.
                        if ad == "durdur"
                            && let Some(s) = suren.as_ref()
                        {
                            let _ = s.iptal.send(true);
                        }
                        kayit::olay("dugme", ad);
                        let _ = giden_tx.send(Giden::Dugme { dugme: ad });
                    }
                    Some(Karar::Yoksay(neden)) => kayit::olay("dugme_yok_sayildi", neden),
                    None => {}
                }
            }
            ileti = okuyucu.next() => {
                let metin = match ileti {
                    Some(Ok(Message::Text(m))) => m,
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                    _ => break,
                };
                let Ok(v) = serde_json::from_str::<Value>(metin.as_str()) else {
                    kayit::olay("ileti", "ileti_gecersiz");
                    break;
                };
                match v.get("tur").and_then(Value::as_str) {
                    Some("komut") => {}
                    Some("karakterler") => {
                        let Some((dil, liste)) =
                            serde_json::from_value::<KarakterlerIletisi>(v).ok().and_then(kadro_coz)
                        else {
                            kayit::olay("karakterler", "ileti_gecersiz");
                            break;
                        };
                        p.tarayici.katman_kadro(dil, liste);
                        continue;
                    }
                    Some("gorev") => {
                        let hal = serde_json::from_value::<GorevIletisi>(v)
                            .ok()
                            .filter(|g| g.tur == "gorev")
                            .and_then(|g| GorevHali::coz(&g.hal));
                        let Some(hal) = hal else {
                            kayit::olay("gorev", "ileti_gecersiz");
                            break;
                        };
                        kayit::olay("gorev", hal.kod());
                        // Mimlet'in Durdur'u da süren komutu keser ve bekletmeye geçirir.
                        if p.kapsul(|k| k.gorev(hal)).unwrap_or(false)
                            && let Some(s) = suren.as_ref()
                        {
                            let _ = s.iptal.send(true);
                        }
                        continue;
                    }
                    _ => {
                        kayit::olay("ileti", "ileti_gecersiz");
                        break;
                    }
                }
                let Ok(k) = serde_json::from_value::<KomutIletisi>(v) else {
                    kayit::olay("komut", "ileti_gecersiz");
                    break;
                };
                if k.tur != "komut" || k.no == 0 || k.no > NO_EN_COK {
                    kayit::olay("komut", "ileti_gecersiz");
                    break;
                }
                if k.komut == "durdur" {
                    let gecerli = serde_json::from_value::<BosArg>(k.argumanlar).is_ok();
                    let g = if !gecerli {
                        Giden::hata(k.no, "arguman")
                    } else {
                        let durdurulan = suren.as_ref().map(|s| s.iptal.send(true).is_ok()).unwrap_or(false);
                        Giden::tamam(k.no, json!({ "durdurulan": durdurulan }))
                    };
                    let _ = giden_tx.send(g);
                    continue;
                }
                // Kullanıcı Durdur'a bastı: Mimlet görevi sürdürene (Başlat ya da yeni istek) dek hiçbir komut yürümez.
                if p.kapsul(|kp| kp.bekletmede()).unwrap_or(true) {
                    kayit::olay("komut", "duraklatildi");
                    let _ = giden_tx.send(Giden::hata(k.no, "duraklatildi"));
                    continue;
                }
                if suren.is_some() {
                    let _ = giden_tx.send(Giden::hata(k.no, "mesgul"));
                    continue;
                }
                if k.karakter.as_deref().is_some_and(|id| !p.tarayici.karakter_var(id)) {
                    let _ = giden_tx.send(Giden::hata(k.no, "arguman"));
                    continue;
                }
                let (iptal_tx, mut iptal) = Iptal::yeni();
                suren = Some(Suren { no: k.no, iptal: iptal_tx });
                let (tarayici, tx, bitti) = (p.tarayici.clone(), giden_tx.clone(), bitti_tx.clone());
                tokio::spawn(async move {
                    let karakter = k.karakter.as_deref();
                    let g = match komutlar::yurut(&tarayici, &k.komut, k.argumanlar, karakter, &mut iptal).await {
                        Ok(veri) => Giden::tamam(k.no, veri),
                        Err(kod) => {
                            kayit::olay("komut_hatasi", kod);
                            Giden::hata(k.no, kod)
                        }
                    };
                    // Önce "bitti": istemci sonucu alıp yeni komut gönderdiğinde yuva boşalmış olsun (`mesgul` yarışı yok).
                    let _ = bitti.send(k.no);
                    let _ = tx.send(g);
                });
            }
            Ok(()) = koken_rx.changed() => {
                let koken = koken_rx.borrow_and_update().clone();
                let _ = giden_tx.send(Giden::Sayfa { koken });
            }
        }
    }
    if let Some(s) = suren.take() {
        let _ = s.iptal.send(true);
    }
    // Mimlet koptu: imleçler ve kapsül kalkar.
    p.tarayici.katman_bagli(false);
    drop(giden_tx);
    // Süren komutun görevi `giden_tx`'in bir kopyasını tutar; onu beklemeden yazma görevi kapatılır ve yuva hemen boşalır
    // (güvenlik denetimi G1-16).
    yazma.abort();
    kayit::durum("Mimlet bağlantısı kapandı.", "Mimlet disconnected.");
}
