// SPDX-License-Identifier: Apache-2.0
//! Chrome'u bulma, ayrı Mimlet profiliyle başlatma ve yalnız programın açtığı sekmede çalışma (ADR 0010 madde 3).
//!
//! - Chrome standart kurulum yollarından bulunur (`--chrome` ile başka yol). Kullanıcının kendi Chrome profili,
//!   sekmeleri ve oturumları hiç açılmaz: profil `%LOCALAPPDATA%\Mimlet\bagdastirici\chrome-profili`'dir.
//! - `--remote-debugging-port=0`: Chrome boş bir port seçer ve `DevToolsActivePort` dosyasına yazar; program yalnız
//!   oraya, `127.0.0.1`'e bağlanır.
//! - Program yalnız kendi açtığı sekmeye bağlanır (düz CDP oturumu). Sekme ya da Chrome kapanırsa sonraki komutta
//!   yeniden açılır.
//! - Sayfa betikleri yalıtılmış dünyada (`Page.createIsolatedWorld`) çalışır: sayfanın JavaScript'i sonucu değiştiremez.
//! - Denetlenen sekmedeki her belge isteği (yönlendirmeler ve çerçeveler dahil) `Fetch` ile durdurulup `adres.rs`
//!   kuralıyla denetlenir; Chrome'un gerçekten bağlandığı adres (`remoteIPAddress`) de denetlenir.

use crate::adres;
use crate::cdp::{Cdp, CdpHata, Olay};
use crate::kayit;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, broadcast, watch};

/// Chrome'un `DevToolsActivePort` dosyasını yazmasının en uzun süresi.
const ACILIS_SURESI: Duration = Duration::from_secs(30);
/// Bir sayfanın yüklenmesinin en uzun süresi.
pub const YUKLEME_SURESI: Duration = Duration::from_secs(30);
/// Yalıtılmış dünyanın adı.
const DUNYA_ADI: &str = "mimlet-bagdastirici";

/// Chrome ayarları.
#[derive(Debug, Clone)]
pub struct ChromeAyari {
    /// `--chrome` ile verilen yol; yoksa standart yollar.
    pub yol: Option<PathBuf>,
    /// Mimlet profili (sınamada geçici klasör).
    pub profil: PathBuf,
    /// Pencere açmadan (yalnız sınama).
    pub basliksiz: bool,
    /// `127.0.0.1` sayfalarına izin (yalnız sınama).
    pub yerel_sayfa: bool,
}

/// Tarayıcı katmanının kapalı hata kodu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TarayiciHata {
    ChromeYok,
    ChromeAcilamadi,
    Kapandi,
    ZamanAsimi,
    Js,
}

impl TarayiciHata {
    pub fn kod(self) -> &'static str {
        match self {
            TarayiciHata::ChromeYok => "chrome_yok",
            TarayiciHata::ChromeAcilamadi => "chrome_acilamadi",
            TarayiciHata::Kapandi => "chrome_kapandi",
            TarayiciHata::ZamanAsimi => "zaman_asimi",
            TarayiciHata::Js => "sayfa_hatasi",
        }
    }
}

impl From<CdpHata> for TarayiciHata {
    fn from(h: CdpHata) -> Self {
        match h {
            CdpHata::Kapandi => TarayiciHata::Kapandi,
            CdpHata::ZamanAsimi => TarayiciHata::ZamanAsimi,
            CdpHata::Yanit => TarayiciHata::Js,
        }
    }
}

/// Programın denetlediği sekme.
#[derive(Debug, Clone)]
pub struct Sekme {
    pub hedef: String,
    pub oturum: String,
    gecerli: Arc<AtomicBool>,
}

impl Sekme {
    pub fn gecerli(&self) -> bool {
        self.gecerli.load(Ordering::SeqCst)
    }
}

struct Acik {
    cdp: Arc<Cdp>,
    cocuk: Option<Child>,
    sekme: Option<Sekme>,
    /// Açılışta Chrome'un kendi açtığı boş sekme benimsendi mi (yalnız bir kez).
    ilk_sekme_alindi: bool,
}

/// Chrome ve denetlenen sekme.
pub struct Tarayici {
    ayar: ChromeAyari,
    acik: Mutex<Option<Acik>>,
    koken: watch::Sender<Option<String>>,
    /// Belge isteğini engelleyen denetimin son kodu (`ac` bekler ve okur).
    engel: Arc<std::sync::Mutex<Option<&'static str>>>,
}

/// Chrome'un standart kurulum yolları.
fn standart_yollar() -> Vec<PathBuf> {
    let mut yollar = Vec::new();
    if cfg!(windows) {
        for degisken in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(kok) = std::env::var_os(degisken) {
                yollar.push(PathBuf::from(kok).join(r"Google\Chrome\Application\chrome.exe"));
            }
        }
    } else if cfg!(target_os = "macos") {
        yollar.push(PathBuf::from(
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        ));
    } else {
        yollar.push(PathBuf::from("/usr/bin/google-chrome"));
        yollar.push(PathBuf::from("/usr/bin/google-chrome-stable"));
    }
    yollar
}

/// Chrome'un yolunu bulur.
pub fn chrome_bul(ozel: Option<&Path>) -> Option<PathBuf> {
    match ozel {
        Some(y) => y.is_file().then(|| y.to_path_buf()),
        None => standart_yollar().into_iter().find(|y| y.is_file()),
    }
}

/// Varsayılan Mimlet profili: `%LOCALAPPDATA%\Mimlet\bagdastirici\chrome-profili`.
pub fn varsayilan_profil() -> Option<PathBuf> {
    let kok = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share"))
    }?;
    Some(kok.join("Mimlet").join("bagdastirici").join("chrome-profili"))
}

/// Profil kullanıcının kendi Chrome profili mi (Chrome'un `User Data` klasörü ya da içi). Böyle bir klasör hiç kullanılmaz.
pub fn kullanicinin_profili(profil: &Path) -> bool {
    let metin = profil.to_string_lossy().replace('/', "\\").to_lowercase();
    metin.contains(r"google\chrome\user data")
        || metin.contains(r"chromium\user data")
        || metin.contains("google-chrome")
        || metin.contains(r"library\application support\google\chrome")
}

/// `DevToolsActivePort`: ilk satır port, ikinci satır `/devtools/browser/<kimlik>`.
fn port_dosyasi_oku(dosya: &Path) -> Option<String> {
    let metin = std::fs::read_to_string(dosya).ok()?;
    let mut satirlar = metin.lines();
    let port: u16 = satirlar.next()?.trim().parse().ok()?;
    let yol = satirlar.next()?.trim();
    if port == 0
        || !yol.starts_with("/devtools/browser/")
        || !yol[1..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '/' || c == '-')
    {
        return None;
    }
    Some(format!("ws://127.0.0.1:{port}{yol}"))
}

/// Bir `remoteIPAddress` değerini çözer (`[::1]` ya da `::1`).
fn uzak_ip(metin: &str) -> Option<std::net::IpAddr> {
    metin.trim_start_matches('[').trim_end_matches(']').parse().ok()
}

impl Tarayici {
    pub fn yeni(ayar: ChromeAyari) -> Arc<Self> {
        let (koken, _) = watch::channel(None);
        Arc::new(Self {
            ayar,
            acik: Mutex::new(None),
            koken,
            engel: Arc::new(std::sync::Mutex::new(None)),
        })
    }

    /// `127.0.0.1` sayfalarına izin var mı (yalnız sınama derlemesi).
    pub fn yerel_sayfa(&self) -> bool {
        self.ayar.yerel_sayfa
    }

    /// Denetlenen sekmenin o anki kökeni.
    pub fn koken(&self) -> Option<String> {
        self.koken.borrow().clone()
    }

    /// Köken değişimlerini izler.
    pub fn koken_izle(&self) -> watch::Receiver<Option<String>> {
        self.koken.subscribe()
    }

    /// Chrome'un açık olduğunu ve denetlenen sekmenin bulunduğunu sağlar.
    pub async fn hazirla(&self) -> Result<(Arc<Cdp>, Sekme), TarayiciHata> {
        let mut kilit = self.acik.lock().await;
        if kilit.as_ref().is_some_and(|a| a.cdp.kapali()) {
            if let Some(mut eski) = kilit.take()
                && let Some(c) = eski.cocuk.as_mut()
            {
                let _ = c.start_kill();
            }
            self.koken.send_replace(None);
        }
        if kilit.is_none() {
            *kilit = Some(self.chrome_ac().await?);
        }
        let acik = kilit.as_mut().ok_or(TarayiciHata::ChromeAcilamadi)?;
        if let Some(s) = acik.sekme.as_ref()
            && s.gecerli()
        {
            return Ok((acik.cdp.clone(), s.clone()));
        }
        let sekme = self.sekme_ac(acik).await?;
        acik.sekme = Some(sekme.clone());
        Ok((acik.cdp.clone(), sekme))
    }

    async fn chrome_ac(&self) -> Result<Acik, TarayiciHata> {
        let profil = &self.ayar.profil;
        if kullanicinin_profili(profil) {
            return Err(TarayiciHata::ChromeAcilamadi);
        }
        std::fs::create_dir_all(profil).map_err(|_| TarayiciHata::ChromeAcilamadi)?;
        let port_dosyasi = profil.join("DevToolsActivePort");
        // Önceki çalıştırmadan açık kalmış Mimlet Chrome'u varsa ona bağlan.
        if let Some(adres) = port_dosyasi_oku(&port_dosyasi)
            && let Ok(cdp) = Cdp::baglan(&adres).await
        {
            cdp.cagir("Target.setDiscoverTargets", json!({ "discover": true }), None)
                .await?;
            kayit::olay("chrome", "yeniden_baglandi");
            return Ok(Acik {
                cdp,
                cocuk: None,
                sekme: None,
                ilk_sekme_alindi: true,
            });
        }
        let _ = std::fs::remove_file(&port_dosyasi);
        let yol = chrome_bul(self.ayar.yol.as_deref()).ok_or(TarayiciHata::ChromeYok)?;
        let mut komut = Command::new(yol);
        komut
            .arg("--remote-debugging-port=0")
            .arg(format!("--user-data-dir={}", profil.display()))
            .arg("--no-first-run")
            .arg("--no-default-browser-check");
        if self.ayar.basliksiz {
            komut.arg("--headless=new");
        }
        komut
            .arg("about:blank")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        let mut cocuk = komut.spawn().map_err(|_| TarayiciHata::ChromeAcilamadi)?;
        let son = tokio::time::Instant::now() + ACILIS_SURESI;
        let adres = loop {
            if let Some(a) = port_dosyasi_oku(&port_dosyasi) {
                break a;
            }
            if matches!(cocuk.try_wait(), Ok(Some(_))) || tokio::time::Instant::now() > son {
                let _ = cocuk.start_kill();
                return Err(TarayiciHata::ChromeAcilamadi);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let cdp = Cdp::baglan(&adres)
            .await
            .map_err(|_| TarayiciHata::ChromeAcilamadi)?;
        cdp.cagir("Target.setDiscoverTargets", json!({ "discover": true }), None)
            .await?;
        kayit::olay("chrome", "acildi");
        Ok(Acik {
            cdp,
            cocuk: Some(cocuk),
            sekme: None,
            ilk_sekme_alindi: false,
        })
    }

    async fn sekme_ac(&self, acik: &mut Acik) -> Result<Sekme, TarayiciHata> {
        let cdp = acik.cdp.clone();
        // Programın başlattığı Chrome'un açılıştaki boş sekmesi programındır; yalnız bir kez benimsenir.
        let mut hedef = None;
        if !acik.ilk_sekme_alindi {
            acik.ilk_sekme_alindi = true;
            let r = cdp.cagir("Target.getTargets", json!({}), None).await?;
            let sayfalar: Vec<&Value> = r["targetInfos"]
                .as_array()
                .map(|d| d.iter().filter(|t| t["type"] == "page").collect())
                .unwrap_or_default();
            if let [tek] = sayfalar.as_slice()
                && tek["url"] == "about:blank"
            {
                hedef = tek["targetId"].as_str().map(str::to_string);
            }
        }
        let hedef = match hedef {
            Some(h) => h,
            None => cdp
                .cagir("Target.createTarget", json!({ "url": "about:blank" }), None)
                .await?["targetId"]
                .as_str()
                .ok_or(TarayiciHata::Js)?
                .to_string(),
        };
        let oturum = cdp
            .cagir(
                "Target.attachToTarget",
                json!({ "targetId": hedef, "flatten": true }),
                None,
            )
            .await?["sessionId"]
            .as_str()
            .ok_or(TarayiciHata::Js)?
            .to_string();
        let sekme = Sekme {
            hedef,
            oturum,
            gecerli: Arc::new(AtomicBool::new(true)),
        };
        // Olaylar komutlar etkinleşmeden önce dinlenir (ilk belge isteği kaçmasın).
        let olaylar = cdp.olaylar();
        tokio::spawn(sekme_bekcisi(
            cdp.clone(),
            sekme.clone(),
            olaylar,
            self.koken.clone(),
            self.engel.clone(),
            self.ayar.yerel_sayfa,
        ));
        let sid = Some(sekme.oturum.as_str());
        cdp.cagir("Page.enable", json!({}), sid).await?;
        cdp.cagir("Network.enable", json!({}), sid).await?;
        cdp.cagir(
            "Fetch.enable",
            json!({ "patterns": [{ "urlPattern": "*", "resourceType": "Document", "requestStage": "Request" }] }),
            sid,
        )
        .await?;
        let url = cdp.cagir("Page.getFrameTree", json!({}), sid).await?["frameTree"]["frame"]["url"]
            .as_str()
            .map(str::to_string);
        self.koken.send_replace(url.as_deref().and_then(adres::koken));
        kayit::olay("sekme", "acildi");
        Ok(sekme)
    }

    /// Yalıtılmış dünyada bir ifadeyi çalıştırır ve değerini döner (değer JSON'dur; sayfa nesnesi dönmez).
    pub async fn js(&self, cdp: &Cdp, sekme: &Sekme, ifade: &str) -> Result<Value, TarayiciHata> {
        let sid = Some(sekme.oturum.as_str());
        let agac = cdp.cagir("Page.getFrameTree", json!({}), sid).await?;
        let cerceve = agac["frameTree"]["frame"]["id"]
            .as_str()
            .ok_or(TarayiciHata::Js)?
            .to_string();
        let dunya = cdp
            .cagir(
                "Page.createIsolatedWorld",
                json!({ "frameId": cerceve, "worldName": DUNYA_ADI, "grantUniveralAccess": false }),
                sid,
            )
            .await?;
        let baglam = dunya["executionContextId"].as_i64().ok_or(TarayiciHata::Js)?;
        let r = cdp
            .cagir(
                "Runtime.evaluate",
                json!({
                    "expression": ifade,
                    "contextId": baglam,
                    "returnByValue": true,
                    "awaitPromise": false,
                    "userGesture": false,
                    "silent": true,
                }),
                sid,
            )
            .await?;
        if r.get("exceptionDetails").is_some() {
            return Err(TarayiciHata::Js);
        }
        Ok(r["result"]["value"].clone())
    }

    /// Denetlenen sekmeyi adrese götürür ve yüklenmesini bekler. Adres `adres::denetle`'den geçmiş olmalıdır.
    pub async fn git(
        &self,
        cdp: &Cdp,
        sekme: &Sekme,
        url: &str,
        iptal: &mut crate::komutlar::Iptal,
    ) -> Result<(), &'static str> {
        let sid = Some(sekme.oturum.as_str());
        let mut olaylar = cdp.olaylar();
        self.engel_al();
        let calis = async {
            let r = cdp
                .cagir("Page.navigate", json!({ "url": url }), sid)
                .await
                .map_err(|h| TarayiciHata::from(h).kod())?;
            if r.get("errorText")
                .and_then(Value::as_str)
                .is_some_and(|e| !e.is_empty())
            {
                return Err(self.engel_al().unwrap_or("acilamadi"));
            }
            if r.get("loaderId").is_none() {
                // Aynı belgede gezinme (yalnız `#` değişti): yükleme olayı yoktur.
                return Ok(());
            }
            let son = tokio::time::Instant::now() + YUKLEME_SURESI;
            loop {
                let olay = tokio::time::timeout_at(son, olaylar.recv())
                    .await
                    .map_err(|_| "zaman_asimi")?;
                match olay {
                    Ok(o) if o.method == "Page.loadEventFired" && o.oturum.as_deref() == sid => break,
                    Ok(o) if o.method == "Mimlet.kapandi" => return Err(TarayiciHata::Kapandi.kod()),
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return Err(TarayiciHata::Kapandi.kod()),
                }
            }
            Ok(())
        };
        let sonuc = tokio::select! {
            r = calis => r,
            _ = iptal.bekle() => {
                let _ = cdp.cagir("Page.stopLoading", json!({}), sid).await;
                Err("durduruldu")
            }
        };
        match (sonuc, self.engel_al()) {
            (_, Some(kod)) => Err(kod),
            (r, None) => r,
        }
    }

    fn engel_al(&self) -> Option<&'static str> {
        self.engel.lock().ok().and_then(|mut e| e.take())
    }

    /// Denetlenen sekmenin adresi (Chrome'dan; sayfanın JS'i değiştiremez).
    pub async fn adres(&self, cdp: &Cdp, sekme: &Sekme) -> Result<String, TarayiciHata> {
        let agac = cdp
            .cagir("Page.getFrameTree", json!({}), Some(sekme.oturum.as_str()))
            .await?;
        Ok(agac["frameTree"]["frame"]["url"]
            .as_str()
            .unwrap_or("about:blank")
            .to_string())
    }

    /// Programın açtığı Chrome'u kapatır (programdan çıkarken).
    pub async fn kapat(&self) {
        let mut kilit = self.acik.lock().await;
        if let Some(mut a) = kilit.take()
            && let Some(c) = a.cocuk.as_mut()
        {
            let _ = a
                .cdp
                .cagir_sureli("Browser.close", json!({}), None, Duration::from_secs(3))
                .await;
            if tokio::time::timeout(Duration::from_secs(3), c.wait())
                .await
                .is_err()
            {
                let _ = c.start_kill();
            }
        }
    }
}

/// Sekmenin olaylarını izler: belge isteklerini denetler, bağlanılan adresi denetler, kökeni bildirir, sekmenin
/// kapanışını işaretler.
async fn sekme_bekcisi(
    cdp: Arc<Cdp>,
    sekme: Sekme,
    mut olaylar: broadcast::Receiver<Olay>,
    koken: watch::Sender<Option<String>>,
    engel: Arc<std::sync::Mutex<Option<&'static str>>>,
    yerel_sayfa: bool,
) {
    let sid = sekme.oturum.clone();
    let engelle = |kod: &'static str| {
        if let Ok(mut e) = engel.lock() {
            *e = Some(kod);
        }
    };
    loop {
        let olay = match olaylar.recv().await {
            Ok(o) => o,
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => break,
        };
        match olay.method.as_str() {
            "Mimlet.kapandi" => break,
            "Target.detachedFromTarget" if olay.params["sessionId"] == sid.as_str() => break,
            "Target.targetDestroyed" if olay.params["targetId"] == sekme.hedef.as_str() => break,
            "Fetch.requestPaused" if olay.oturum.as_deref() == Some(sid.as_str()) => {
                let istek = olay.params["requestId"].as_str().unwrap_or_default().to_string();
                let url = olay.params["request"]["url"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                let (cdp, sid) = (cdp.clone(), sid.clone());
                let engel = engel.clone();
                // Her istek ayrı görevde: ad çözümlemesi öteki olayları bekletmez.
                tokio::spawn(async move {
                    let karar = belge_istegi_karari(&url, yerel_sayfa).await;
                    let s = Some(sid.as_str());
                    match karar {
                        Ok(()) => {
                            let _ = cdp
                                .cagir("Fetch.continueRequest", json!({ "requestId": istek }), s)
                                .await;
                        }
                        Err(kod) => {
                            if let Ok(mut e) = engel.lock() {
                                *e = Some(kod);
                            }
                            kayit::olay("belge_istegi_engellendi", kod);
                            let _ = cdp
                                .cagir(
                                    "Fetch.failRequest",
                                    json!({ "requestId": istek, "errorReason": "BlockedByClient" }),
                                    s,
                                )
                                .await;
                        }
                    }
                });
            }
            "Network.responseReceived" if olay.oturum.as_deref() == Some(sid.as_str()) => {
                if olay.params["type"] != "Document" {
                    continue;
                }
                let ip = olay.params["response"]["remoteIPAddress"]
                    .as_str()
                    .and_then(uzak_ip);
                if ip.is_some_and(|ip| adres::ozel_ip(ip, yerel_sayfa)) {
                    // Ad, açmadan önce herkese açık bir adrese çözülmüştü ama Chrome özel bir adrese bağlandı.
                    engelle("ozel_adres");
                    kayit::olay("belge_istegi_engellendi", "ozel_adres_baglanti");
                    let (cdp, sid) = (cdp.clone(), sid.clone());
                    tokio::spawn(async move {
                        let s = Some(sid.as_str());
                        let _ = cdp.cagir("Page.stopLoading", json!({}), s).await;
                        let _ = cdp
                            .cagir("Page.navigate", json!({ "url": "about:blank" }), s)
                            .await;
                    });
                }
            }
            "Page.frameNavigated" if olay.oturum.as_deref() == Some(sid.as_str()) => {
                let cerceve = &olay.params["frame"];
                if cerceve.get("parentId").is_none() {
                    let yeni = cerceve["url"].as_str().and_then(adres::koken);
                    koken.send_if_modified(|k| {
                        if *k == yeni {
                            false
                        } else {
                            *k = yeni;
                            true
                        }
                    });
                }
            }
            _ => {}
        }
    }
    sekme.gecerli.store(false, Ordering::SeqCst);
    koken.send_replace(None);
    kayit::olay("sekme", "kapandi");
}

/// Denetlenen sekmedeki bir belge isteğinin kararı: `http`/`https` tam denetim; `about:`, `data:` ve `blob:` yerel
/// içeriktir; başka şema (ör. `file:`) engellenir.
async fn belge_istegi_karari(url: &str, yerel_sayfa: bool) -> Result<(), &'static str> {
    let sema = url.split(':').next().unwrap_or_default().to_ascii_lowercase();
    match sema.as_str() {
        "http" | "https" => adres::denetle(url, yerel_sayfa)
            .await
            .map(|_| ())
            .map_err(|r| r.kod()),
        "about" | "data" | "blob" => Ok(()),
        _ => Err("adres_gecersiz"),
    }
}

#[cfg(test)]
mod sinama {
    use super::*;

    #[test]
    fn kullanicinin_profili_reddedilir() {
        assert!(kullanicinin_profili(Path::new(
            r"C:\Kullanici\AppData\Local\Google\Chrome\User Data"
        )));
        assert!(kullanicinin_profili(Path::new(
            r"C:\Kullanici\AppData\Local\Google\Chrome\User Data\Default"
        )));
        assert!(!kullanicinin_profili(Path::new(
            r"C:\Kullanici\AppData\Local\Mimlet\bagdastirici\chrome-profili"
        )));
    }

    #[test]
    fn port_dosyasi() {
        let klasor = std::env::temp_dir().join(format!("mimlet-port-{}", std::process::id()));
        std::fs::create_dir_all(&klasor).unwrap();
        let dosya = klasor.join("DevToolsActivePort");
        std::fs::write(&dosya, "9222\n/devtools/browser/abc-123\n").unwrap();
        assert_eq!(
            port_dosyasi_oku(&dosya).as_deref(),
            Some("ws://127.0.0.1:9222/devtools/browser/abc-123")
        );
        std::fs::write(&dosya, "9222\n/baska/yol\n").unwrap();
        assert_eq!(port_dosyasi_oku(&dosya), None);
        std::fs::write(&dosya, "0\n/devtools/browser/abc\n").unwrap();
        assert_eq!(port_dosyasi_oku(&dosya), None);
        std::fs::write(&dosya, "9222\n/devtools/browser/a?b\n").unwrap();
        assert_eq!(port_dosyasi_oku(&dosya), None);
        let _ = std::fs::remove_dir_all(&klasor);
    }

    #[test]
    fn uzak_ip_cozumu() {
        assert_eq!(uzak_ip("[::1]"), Some("::1".parse().unwrap()));
        assert_eq!(uzak_ip("10.0.0.1"), Some("10.0.0.1".parse().unwrap()));
        assert_eq!(uzak_ip(""), None);
    }

    #[tokio::test]
    async fn belge_istegi_semalari() {
        assert_eq!(belge_istegi_karari("about:blank", false).await, Ok(()));
        assert_eq!(
            belge_istegi_karari("file:///C:/x", false).await,
            Err("adres_gecersiz")
        );
        assert_eq!(
            belge_istegi_karari("http://192.168.1.1/", false).await,
            Err("ozel_adres")
        );
        assert_eq!(belge_istegi_karari("http://127.0.0.1:9/", true).await, Ok(()));
    }
}
