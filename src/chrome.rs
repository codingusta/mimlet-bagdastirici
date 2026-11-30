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
//! - W-071: sekmeye karakterlerin imleçleri ve kapsül katmanı (`katman.rs`, `js/katman.js`) her yeni belgede aynı yalıtılmış
//!   dünyada kurulur (`Page.addScriptToEvaluateOnNewDocument`, iki oturumdan). Basılan düğme programa iki yoldan gelir ve
//!   kimlikle tekilleştirilir: ayrı katman bağlantısındaki bağlama (`Runtime.addBinding` + `executionContextName`, rastgele ad;
//!   anında, bekleyen bir gezinme sırasında da: Chrome o sırada sekmeye komut iletmez ama olay gönderir) ve ana bağlantıdan
//!   yoklama (katman bağlantısı koparsa da çalışır; durum da yoklamayla verilir). `Runtime.enable` yalnız katman bağlantısındadır:
//!   sayfanın konsol seli denetimi (Fetch, komutlar) etkilemez (güvenlik denetimi G3-2, G4-2).

use crate::adres;
use crate::cdp::{Cdp, CdpHata, Olay};
use crate::kapsul::Gorunum;
use crate::katman::{self, KatmanDurumu};
use crate::kayit;
use crate::protokol::{Dil, KarakterOgesi};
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
/// Yalıtılmış dünyanın adı (komut betikleri ve katman aynı dünyadadır).
pub const DUNYA_ADI: &str = "mimlet-bagdastirici";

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

/// Kapsülden gelen düğme (yalnız gerçek kullanıcı tıklaması; yalıtılmış dünyadaki bağlamadan).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dugme {
    Durdur,
    Baslat,
}

impl Sekme {
    pub fn gecerli(&self) -> bool {
        self.gecerli.load(Ordering::SeqCst)
    }
}

struct Acik {
    cdp: Arc<Cdp>,
    /// Chrome'un tarayıcı düzeyi CDP adresi (`DevToolsActivePort`'tan; katmanın ayrı bağlantısı için).
    adres: String,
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
    /// Son eşleşen Mimlet hesabının kısa özeti (belirteçten): her hesabın Chrome profili ayrıdır (güvenlik denetimi G2-1).
    hesap: std::sync::Mutex<Option<String>>,
    /// Katmanın durumu (W-071) ve her değişiklikte artan sürümü (sekme bekçisi katmana yeni durumu verir).
    katman: Arc<std::sync::Mutex<KatmanDurumu>>,
    katman_surumu: watch::Sender<u64>,
    /// Kapsülün düğmeleri (sunucu dinler).
    dugme: broadcast::Sender<Dugme>,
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
        let (katman_surumu, _) = watch::channel(0);
        let (dugme, _) = broadcast::channel(16);
        Arc::new(Self {
            ayar,
            acik: Mutex::new(None),
            koken,
            engel: Arc::new(std::sync::Mutex::new(None)),
            hesap: std::sync::Mutex::new(None),
            katman: Arc::new(std::sync::Mutex::new(KatmanDurumu::default())),
            katman_surumu,
            dugme,
        })
    }

    /// El sıkışmada doğrulanan hesap. Hesap değişince önceki hesabın Chrome'u kapatılır; sonraki komut o hesabın kendi
    /// profiliyle (`<profil>\<hesap>`) açılır: bir hesabın çerezleri, oturumları ve açık sayfası öteki hesaba geçmez. Hesap
    /// değiştiyse `true`.
    pub async fn hesabi_ayarla(&self, hesap: &str) -> bool {
        let onceki = self.hesap.lock().ok().and_then(|h| h.clone());
        if onceki.as_deref() == Some(hesap) {
            return false;
        }
        let degisti = onceki.is_some();
        if degisti {
            self.kapat().await;
            self.koken.send_replace(None);
            if let Ok(mut k) = self.katman.lock() {
                k.konumlar.clear();
            }
            kayit::olay("hesap", "degisti");
        }
        if let Ok(mut h) = self.hesap.lock() {
            *h = Some(hesap.to_string());
        }
        degisti
    }

    /// Kapsülün düğmelerini dinler.
    pub fn dugme_izle(&self) -> broadcast::Receiver<Dugme> {
        self.dugme.subscribe()
    }

    /// Katmanın durumunu değiştirir; değiştiyse sürüm artar ve açık sekmedeki katman yeni durumu alır.
    fn katman_degistir(&self, f: impl FnOnce(&mut KatmanDurumu) -> bool) {
        let surum = match self.katman.lock() {
            Ok(mut k) => {
                if !f(&mut k) {
                    return;
                }
                k.surum += 1;
                k.surum
            }
            Err(_) => return,
        };
        self.katman_surumu.send_replace(surum);
    }

    /// Mimlet bağlandı ya da koptu. Kopunca imleçler ve kapsül kalkar; kadro düşer (yeni bağlantı kendi kadrosunu gönderir).
    pub fn katman_bagli(&self, bagli: bool) {
        self.katman_degistir(|k| {
            if !bagli {
                k.karakterler.clear();
            }
            let degisti = k.bagli != bagli || !bagli;
            k.bagli = bagli;
            degisti
        });
    }

    /// Mimlet'in `karakterler` iletisi (denetlenmiş).
    pub fn katman_kadro(&self, dil: Dil, liste: Vec<KarakterOgesi>) {
        self.katman_degistir(|k| {
            k.kadro(dil, liste);
            true
        });
    }

    /// Kapsülün görünümü (durum makinesinden).
    pub fn katman_gorunum(&self, g: Gorunum) {
        self.katman_degistir(|k| {
            let degisti = k.gorunum != g;
            k.gorunum = g;
            degisti
        });
    }

    /// Katmanın bir işlevini çağıran ifade (katmanın durumu eskiyse önce yeni durum verilir).
    pub fn katman_cagri_ifadesi(&self, cagri: &str) -> String {
        match self.katman.lock() {
            Ok(k) => katman::cagri_ifadesi(&k, cagri),
            Err(_) => String::from("null"),
        }
    }

    /// Karakter son kadroda mı.
    pub fn karakter_var(&self, id: &str) -> bool {
        self.katman.lock().is_ok_and(|k| k.karakter_var(id))
    }

    /// İmlecin son konumu (görünür alanın oranı): yeni belgede imleç orada başlar. Sürüm artmaz (imleç zaten oradadır).
    pub fn katman_konum(&self, id: &str, fx: f64, fy: f64) {
        if !(fx.is_finite() && fy.is_finite()) {
            return;
        }
        if let Ok(mut k) = self.katman.lock()
            && k.karakter_var(id)
        {
            k.konumlar
                .insert(id.to_string(), (fx.clamp(0.0, 1.0), fy.clamp(0.0, 1.0)));
        }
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
        // Hesabın özeti belirteçte doğrulanmış 16 onaltılık karakterdir (yol bileşeni olarak güvenli).
        let hesap = self.hesap.lock().ok().and_then(|h| h.clone());
        let profil = &match hesap {
            Some(h) => self.ayar.profil.join(h),
            None => self.ayar.profil.clone(),
        };
        if kullanicinin_profili(profil) {
            return Err(TarayiciHata::ChromeAcilamadi);
        }
        std::fs::create_dir_all(profil).map_err(|_| TarayiciHata::ChromeAcilamadi)?;
        let port_dosyasi = profil.join("DevToolsActivePort");
        // Önceki çalıştırmadan açık kalmış Mimlet Chrome'u varsa ona bağlan.
        if let Some(adres) = port_dosyasi_oku(&port_dosyasi)
            && let Ok(cdp) = Cdp::baglan(&adres).await
        {
            tarayici_ayarla(&cdp).await?;
            kayit::olay("chrome", "yeniden_baglandi");
            return Ok(Acik {
                cdp,
                adres,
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
        tarayici_ayarla(&cdp).await?;
        kayit::olay("chrome", "acildi");
        Ok(Acik {
            cdp,
            adres,
            cocuk: Some(cocuk),
            sekme: None,
            ilk_sekme_alindi: false,
        })
    }

    async fn sekme_ac(&self, acik: &mut Acik) -> Result<Sekme, TarayiciHata> {
        let cdp = acik.cdp.clone();
        // Program her zaman kendi sekmesini açar (Chrome hazır olduktan sonra). Programın başlattığı Chrome'un açılıştaki boş
        // sekmesi benimsenmez, kapatılır: açılış sürerken benimsenen sekmede ilk gezinmenin yükleme olayı kaybolabiliyordu
        // (soğuk açılışta `zaman_asimi`).
        let mut acilistaki = Vec::new();
        if !acik.ilk_sekme_alindi {
            acik.ilk_sekme_alindi = true;
            let r = cdp.cagir("Target.getTargets", json!({}), None).await?;
            acilistaki = r["targetInfos"]
                .as_array()
                .map(|d| {
                    d.iter()
                        .filter(|t| t["type"] == "page" && t["url"] == "about:blank")
                        .filter_map(|t| t["targetId"].as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
        }
        let hedef = cdp
            .cagir("Target.createTarget", json!({ "url": "about:blank" }), None)
            .await?["targetId"]
            .as_str()
            .ok_or(TarayiciHata::Js)?
            .to_string();
        for eski in acilistaki {
            let _ = cdp
                .cagir("Target.closeTarget", json!({ "targetId": eski }), None)
                .await;
        }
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
            Bekci {
                koken: self.koken.clone(),
                engel: self.engel.clone(),
                yerel_sayfa: self.ayar.yerel_sayfa,
            },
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
        // Pencere arkadayken de sayfa odakta sayılır: `focus` olayları gelir, `yaz`'ın odaktaki öğeyi yeniden denetlemesi
        // sayfanın odak işleyicisinden (ör. alanı parolaya çeviren) sonra yapılır (güvenlik denetimi G1-1).
        cdp.cagir(
            "Emulation.setFocusEmulationEnabled",
            json!({ "enabled": true }),
            sid,
        )
        .await?;
        // W-071: katman her yeni belgede (mevcut belgede de hemen) programın yalıtılmış dünyasında kurulur: ana oturumdan (katman
        // bağlantısı koparsa da yeni belgede katman olsun) ve katman bağlantısından (bağlama). Yoklayıcı ve katman bekçisi başlar.
        let baglama = baglama_adi();
        cdp.cagir(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": katman::betik(&baglama), "worldName": DUNYA_ADI, "runImmediately": true }),
            sid,
        )
        .await?;
        let basmalar = Basmalar {
            gorulen: Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new())),
            dugme: self.dugme.clone(),
        };
        let ilk = tokio::time::timeout(
            Duration::from_secs(5),
            katman_baglan(&acik.adres, &sekme.hedef, &baglama),
        )
        .await
        .ok()
        .and_then(Result::ok);
        if ilk.is_none() {
            kayit::olay("katman", "kurulamadi");
        }
        tokio::spawn(katman_bekcisi(
            acik.adres.clone(),
            sekme.clone(),
            baglama,
            ilk,
            basmalar.clone(),
        ));
        tokio::spawn(katman_yoklayici(
            cdp.clone(),
            sekme.clone(),
            Yoklama {
                katman: self.katman.clone(),
                katman_surumu: self.katman_surumu.subscribe(),
                basmalar,
            },
        ));
        let url = cdp.cagir("Page.getFrameTree", json!({}), sid).await?["frameTree"]["frame"]["url"]
            .as_str()
            .map(str::to_string);
        self.koken.send_replace(url.as_deref().and_then(adres::koken));
        kayit::olay("sekme", "acildi");
        Ok(sekme)
    }

    /// Yalıtılmış dünyada bir ifadeyi çalıştırır ve değerini döner (değer JSON'dur; sayfa nesnesi dönmez).
    pub async fn js(&self, cdp: &Cdp, sekme: &Sekme, ifade: &str) -> Result<Value, TarayiciHata> {
        let baglam = self.dunya(cdp, sekme).await?;
        self.degerlendir(cdp, sekme, baglam, ifade, false).await
    }

    /// Üst çerçevedeki programın yalıtılmış dünyasının yürütme bağlamı (aynı dünyada birden çok ifade için). Aynı adlı dünya
    /// belge başına birdir: katman ve komut betikleri onu paylaşır.
    pub async fn dunya(&self, cdp: &Cdp, sekme: &Sekme) -> Result<i64, TarayiciHata> {
        dunya_baglami(cdp, &sekme.oturum).await
    }

    /// Verilen yalıtılmış dünyada bir ifadeyi çalıştırır; `soz` doğruysa dönen sözün çözülmesini bekler.
    pub async fn degerlendir(
        &self,
        cdp: &Cdp,
        sekme: &Sekme,
        baglam: i64,
        ifade: &str,
        soz: bool,
    ) -> Result<Value, TarayiciHata> {
        let sid = Some(sekme.oturum.as_str());
        let r = cdp
            .cagir(
                "Runtime.evaluate",
                json!({
                    "expression": ifade,
                    "contextId": baglam,
                    "returnByValue": true,
                    "awaitPromise": soz,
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
                    // Yükleme olayı kaçarsa üst çerçevenin yüklemesinin bitişi de yeterlidir.
                    Ok(o)
                        if o.method == "Page.frameStoppedLoading"
                            && o.oturum.as_deref() == sid
                            && o.params["frameId"] == sekme.hedef.as_str() =>
                    {
                        break;
                    }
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

    /// Mimlet Chrome'unu kapatır (programdan çıkarken ya da hesap değişince); yeniden bağlanılan Chrome da kapatılır.
    pub async fn kapat(&self) {
        let mut kilit = self.acik.lock().await;
        if let Some(mut a) = kilit.take() {
            let _ = a
                .cdp
                .cagir_sureli("Browser.close", json!({}), None, Duration::from_secs(3))
                .await;
            if let Some(c) = a.cocuk.as_mut()
                && tokio::time::timeout(Duration::from_secs(3), c.wait())
                    .await
                    .is_err()
            {
                let _ = c.start_kill();
            }
        }
    }
}

/// Üst çerçevedeki programın yalıtılmış dünyasının yürütme bağlamı.
async fn dunya_baglami(cdp: &Cdp, sid: &str) -> Result<i64, TarayiciHata> {
    let sid = Some(sid);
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
    dunya["executionContextId"].as_i64().ok_or(TarayiciHata::Js)
}

/// Tarayıcı düzeyinde ayarlar: hedef olayları (sekmenin kapanışı, açılır pencereler) ve indirme yasağı (ADR 0010 madde 6:
/// dosya indirmek dış etkili bir adımdır; program hiçbir dosya indirmez, güvenlik denetimi G1-4).
async fn tarayici_ayarla(cdp: &Cdp) -> Result<(), TarayiciHata> {
    cdp.cagir("Target.setDiscoverTargets", json!({ "discover": true }), None)
        .await?;
    cdp.cagir("Browser.setDownloadBehavior", json!({ "behavior": "deny" }), None)
        .await?;
    Ok(())
}

/// Katman yoklamasının aralığı: Mimlet bağlıyken (düğme gecikmesi, bağlama koptuysa, en çok bu kadar) ve değilken.
const YOKLAMA: Duration = Duration::from_millis(150);
const YOKLAMA_BOSTA: Duration = Duration::from_secs(1);
/// Bir yoklamanın en uzun süresi (bekleyen bir gezinme sırasında Chrome sekmeye komut iletmez; sayfa donmuş olabilir).
const YOKLAMA_SURESI: Duration = Duration::from_secs(1);
/// Bir yoklamada en çok işlenen düğme basması.
const YOKLAMA_BASMA_EN_COK: usize = 16;
/// Tekilleştirme için hatırlanan son basma kimlikleri.
const GORULEN_EN_COK: usize = 128;

/// Her sekmede rastgele bağlama adı (sır değildir; derinlemesine savunma: adı bilmeyen kod onu çağıramaz).
fn baglama_adi() -> String {
    use std::hash::{BuildHasher, Hasher};
    static SAYAC: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(SAYAC.fetch_add(1, Ordering::SeqCst));
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    format!("__mimletDugme_{:016x}", h.finish())
}

/// İki yoldan (bağlama ve yoklama) gelen basmaların tekilleştirilmesi: `ad:kimlik`, kimlik `[a-z0-9-]{1,40}`. Yeni ve geçerli
/// basma düğmeye çevrilir.
#[derive(Clone)]
struct Basmalar {
    gorulen: Arc<std::sync::Mutex<std::collections::VecDeque<String>>>,
    dugme: broadcast::Sender<Dugme>,
}

impl Basmalar {
    fn ilet(&self, yuk: &str) {
        let Some((ad, kimlik)) = yuk.split_once(':') else {
            kayit::olay("katman", "bilinmeyen_bildirim");
            return;
        };
        let d = match ad {
            "durdur" => Dugme::Durdur,
            "baslat" => Dugme::Baslat,
            _ => {
                kayit::olay("katman", "bilinmeyen_bildirim");
                return;
            }
        };
        if !(1..=40).contains(&kimlik.len())
            || !kimlik
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            kayit::olay("katman", "bilinmeyen_bildirim");
            return;
        }
        let Ok(mut g) = self.gorulen.lock() else {
            return;
        };
        if g.iter().any(|k| k == kimlik) {
            return;
        }
        g.push_back(kimlik.to_string());
        if g.len() > GORULEN_EN_COK {
            g.pop_front();
        }
        drop(g);
        let _ = self.dugme.send(d);
    }
}

/// Katmanın ayrı CDP bağlantısı: aynı sekmeye bağlanır, `Runtime.enable` (önce biriken konsol iletileri atılır), bağlama (yalnız
/// programın yalıtılmış dünyasına) ve her yeni belgede (mevcut belgede de hemen) katman betiği.
async fn katman_baglan(adres: &str, hedef: &str, baglama: &str) -> Result<(Arc<Cdp>, String), TarayiciHata> {
    let k = Cdp::baglan(adres).await.map_err(|_| TarayiciHata::Kapandi)?;
    let ksid = k
        .cagir(
            "Target.attachToTarget",
            json!({ "targetId": hedef, "flatten": true }),
            None,
        )
        .await?["sessionId"]
        .as_str()
        .ok_or(TarayiciHata::Js)?
        .to_string();
    let s = Some(ksid.as_str());
    k.cagir("Page.enable", json!({}), s).await?;
    // `Runtime.enable` sayfanın biriken konsol iletilerini yeniden gönderir: bağlantıyı koparan dev ileti yeniden bağlanmayı da
    // koparmasın diye önce atılır.
    k.cagir("Runtime.discardConsoleEntries", json!({}), s).await?;
    k.cagir("Runtime.enable", json!({}), s).await?;
    k.cagir(
        "Runtime.addBinding",
        json!({ "name": baglama, "executionContextName": DUNYA_ADI }),
        s,
    )
    .await?;
    k.cagir(
        "Page.addScriptToEvaluateOnNewDocument",
        json!({ "source": katman::betik(baglama), "worldName": DUNYA_ADI, "runImmediately": true }),
        s,
    )
    .await?;
    Ok((k, ksid))
}

/// Katman bağlantısını izler: bağlamanın bildirimlerini (yalnız bu oturumdan, bu adla) tekilleştirip düğmeye çevirir; bağlantı
/// koparsa (ör. sayfanın dev konsol iletisi, G3-2) sekme durdukça artan aralıkla yeniden kurar (yeni betik kurulu katmana yeni
/// bağlamayı verir). Bağlantı koptuğu sürece basmalar yoklamayla gider (G4-2).
async fn katman_bekcisi(
    adres: String,
    sekme: Sekme,
    baglama: String,
    mut baglanti: Option<(Arc<Cdp>, String)>,
    basmalar: Basmalar,
) {
    let mut bekleme = Duration::from_secs(1);
    while sekme.gecerli() {
        let (k, ksid) = match baglanti.take() {
            Some(x) => x,
            None => {
                tokio::time::sleep(bekleme).await;
                bekleme = (bekleme * 2).min(Duration::from_secs(30));
                if !sekme.gecerli() {
                    break;
                }
                match tokio::time::timeout(
                    Duration::from_secs(5),
                    katman_baglan(&adres, &sekme.hedef, &baglama),
                )
                .await
                {
                    Ok(Ok(x)) => {
                        kayit::olay("katman", "yeniden_baglandi");
                        x
                    }
                    _ => continue,
                }
            }
        };
        let baslangic = tokio::time::Instant::now();
        let mut olaylar = k.olaylar();
        loop {
            let olay = match olaylar.recv().await {
                Ok(o) => o,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            };
            match olay.method.as_str() {
                "Mimlet.kapandi" => break,
                "Target.detachedFromTarget" if olay.params["sessionId"] == ksid.as_str() => break,
                "Runtime.bindingCalled"
                    if olay.oturum.as_deref() == Some(ksid.as_str())
                        && olay.params["name"] == baglama.as_str() =>
                {
                    basmalar.ilet(olay.params["payload"].as_str().unwrap_or_default());
                }
                _ => {}
            }
        }
        if baslangic.elapsed() > Duration::from_secs(60) {
            bekleme = Duration::from_secs(1);
        }
        if sekme.gecerli() {
            kayit::olay("katman", "koptu");
        }
    }
}

/// Katman yoklayıcısının paylaşılan durumu.
struct Yoklama {
    katman: Arc<std::sync::Mutex<KatmanDurumu>>,
    katman_surumu: watch::Receiver<u64>,
    basmalar: Basmalar,
}

/// Katmanı ana (denetim) bağlantısından yoklar (W-071; güvenlik denetimi G4-2): programın yalıtılmış dünyasında
/// `__mimletKatman.al()` basılan düğmeleri, katmanın durum sürümünü ve sorununu verir. Sürüm eskiyse (yeni belge ya da durum
/// değişti) katmana yeni durum verilir. Bu yol `Runtime.enable` ve bağlama istemez: katman bağlantısı koparsa da basmalar gider;
/// katman yoklanmazsa kendini kullanılamaz sayar. Sekme kapanınca biter.
async fn katman_yoklayici(cdp: Arc<Cdp>, sekme: Sekme, y: Yoklama) {
    let Yoklama {
        katman,
        mut katman_surumu,
        basmalar,
    } = y;
    let sid = Some(sekme.oturum.as_str());
    let mut baglam: Option<i64> = None;
    let mut son_sorun: Option<String> = None;
    const AL: &str = "(() => { const k = globalThis.__mimletKatman; return k ? k.al() : null; })()";
    while sekme.gecerli() && !cdp.kapali() {
        let bagli = katman.lock().is_ok_and(|k| k.bagli);
        tokio::select! {
            _ = tokio::time::sleep(if bagli { YOKLAMA } else { YOKLAMA_BOSTA }) => {}
            Ok(()) = katman_surumu.changed() => {}
        }
        if baglam.is_none() {
            baglam = tokio::time::timeout(YOKLAMA_SURESI, dunya_baglami(&cdp, &sekme.oturum))
                .await
                .ok()
                .and_then(Result::ok);
        }
        let Some(b) = baglam else { continue };
        let r = cdp
            .cagir_sureli(
                "Runtime.evaluate",
                json!({ "expression": AL, "contextId": b, "returnByValue": true, "silent": true }),
                sid,
                YOKLAMA_SURESI,
            )
            .await;
        let v = match r {
            Ok(r) if r.get("exceptionDetails").is_none() => r["result"]["value"].clone(),
            // Bağlam gitti (gezinme) ya da sekme yanıt vermiyor: bir sonraki yoklamada yeniden bulunur.
            Ok(_) | Err(CdpHata::Yanit) | Err(CdpHata::ZamanAsimi) => {
                baglam = None;
                continue;
            }
            Err(CdpHata::Kapandi) => break,
        };
        if v.is_null() {
            continue;
        }
        if let Some(l) = v["basmalar"].as_array() {
            for basma in l.iter().take(YOKLAMA_BASMA_EN_COK) {
                basmalar.ilet(basma.as_str().unwrap_or_default());
            }
        }
        let sorun = v["sorun"].as_str().map(str::to_string);
        if sorun != son_sorun {
            kayit::olay(
                "katman",
                if sorun.is_some() {
                    "kullanilamiyor"
                } else {
                    "kullanilabilir"
                },
            );
            son_sorun = sorun;
        }
        let (surum, ifade) = match katman.lock() {
            Ok(k) => (k.surum, katman::durum_ifadesi(&k)),
            Err(_) => continue,
        };
        if v["surum"].as_i64().is_none_or(|s| s < surum as i64) {
            let _ = cdp
                .cagir_sureli(
                    "Runtime.evaluate",
                    json!({ "expression": ifade, "contextId": b, "returnByValue": true, "silent": true }),
                    sid,
                    YOKLAMA_SURESI,
                )
                .await;
        }
    }
}

/// Sekme bekçisinin paylaşılan durumu.
struct Bekci {
    koken: watch::Sender<Option<String>>,
    engel: Arc<std::sync::Mutex<Option<&'static str>>>,
    yerel_sayfa: bool,
}

/// Sekmenin olaylarını izler: belge isteklerini denetler, bağlanılan adresi denetler, kökeni bildirir, sekmenin
/// kapanışını işaretler.
async fn sekme_bekcisi(cdp: Arc<Cdp>, sekme: Sekme, mut olaylar: broadcast::Receiver<Olay>, b: Bekci) {
    let Bekci {
        koken,
        engel,
        yerel_sayfa,
    } = b;
    let sid = sekme.oturum.clone();
    let engelle = |kod: &'static str| {
        if let Ok(mut e) = engel.lock() {
            *e = Some(kod);
        }
    };
    loop {
        let olay = match olaylar.recv().await {
            Ok(o) => o,
            Err(broadcast::error::RecvError::Lagged(_)) => {
                // Olay kaçtı: bir belge isteğinin ya da bağlanılan adresin denetimi atlanmış olabilir. Kapalı başarısız: sayfa
                // kapatılır, köken bilinmez sayılır (güvenlik denetimi G1-6).
                engelle("sayfa_hatasi");
                koken.send_replace(None);
                kayit::olay("sekme", "olay_kacti");
                let (cdp, sid) = (cdp.clone(), sid.clone());
                tokio::spawn(async move {
                    let s = Some(sid.as_str());
                    let _ = cdp
                        .cagir("Page.navigate", json!({ "url": "about:blank" }), s)
                        .await;
                });
                continue;
            }
            Err(broadcast::error::RecvError::Closed) => break,
        };
        match olay.method.as_str() {
            "Mimlet.kapandi" => break,
            "Target.detachedFromTarget" if olay.params["sessionId"] == sid.as_str() => break,
            "Target.targetDestroyed" if olay.params["targetId"] == sekme.hedef.as_str() => break,
            // Sekmemizin açtığı açılır pencere programın denetiminin dışındadır: hemen kapatılır (güvenlik denetimi G1-7).
            "Target.targetCreated" if olay.params["targetInfo"]["openerId"] == sekme.hedef.as_str() => {
                if let Some(yeni) = olay.params["targetInfo"]["targetId"].as_str() {
                    kayit::olay("acilir_pencere", "kapatildi");
                    let (cdp, yeni) = (cdp.clone(), yeni.to_string());
                    tokio::spawn(async move {
                        let _ = cdp
                            .cagir("Target.closeTarget", json!({ "targetId": yeni }), None)
                            .await;
                    });
                }
            }
            "Fetch.requestPaused" if olay.oturum.as_deref() == Some(sid.as_str()) => {
                let istek = olay.params["requestId"].as_str().unwrap_or_default().to_string();
                // Yalnız üst çerçevenin engeli `ac`'ın sonucudur; alt çerçevenin engellenen isteği sayfayı kapatmaz (G1-16).
                let ust_cerceve = olay.params["frameId"] == sekme.hedef.as_str();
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
                            if ust_cerceve && let Ok(mut e) = engel.lock() {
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
