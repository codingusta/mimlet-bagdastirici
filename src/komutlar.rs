// SPDX-License-Identifier: Apache-2.0
//! Protokol komutları: `ac`, `oku`, `yaz`, `tikla`, `kaydir`, `baglanti` (W-072) (`durdur` sunucudadır). Argümanlar mimlet-web'in
//! `tarayici_*` şemalarıyla aynı sınırlardadır (`apps/web/src/vekil/araclar.ts`); bilinmeyen alan kabul edilmez.
//! Sonuçlar ve hata kodları kapalıdır; sayfa içeriği, adres ve yazılan metin kayda girmez.
//!
//! W-071: komut `karakter` taşıyorsa o karakterin imleci eylemden önce hedefe süzülür (`tikla` hedefin merkezine, `yaz`
//! alana, `kaydir` sağ ortaya, `ac` üst ortaya; `oku` görünen içerikte aşağı tarar). İmleç işi hiçbir zaman komutu düşürmez
//! (katman yoksa ya da hata verirse yok sayılır); süzülme beklemesi `durdur` ile kesilir.

use crate::adres;
use crate::chrome::{Sekme, Tarayici, TarayiciHata};
use crate::hassas;
use crate::protokol::{AcArg, BaglantiArg, BosArg, KaydirArg, Kod, TiklaArg, YazArg, js_uzunlugu};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::watch;

/// `oku` metninin en çok uzunluğu (Unicode karakteri).
pub const METIN_EN_COK: usize = 50_000;
/// Başlığın en çok uzunluğu.
pub const BASLIK_EN_COK: usize = 500;
/// `hedef` ve `metin` sınırları (mimlet-web `tarayici_tikla`, `tarayici_yaz`).
pub const HEDEF_EN_COK: usize = 500;
pub const YAZI_EN_COK: usize = 2_000;

const ORTAK_JS: &str = include_str!("js/ortak.js");
const OKU_JS: &str = include_str!("js/oku.js");
const YAZ_JS: &str = include_str!("js/yaz.js");
const TIKLA_JS: &str = include_str!("js/tikla.js");
const KAYDIR_JS: &str = include_str!("js/kaydir.js");
const BAGLANTI_JS: &str = include_str!("js/baglanti.js");
/// `baglanti`'da taranan en çok bağlantı öğesi (çok büyük sayfada komut uzamasın).
pub const BAGLANTI_TARAMA_EN_COK: usize = 20_000;

/// Süren komutu kesen `durdur`'un alıcısı.
pub struct Iptal(watch::Receiver<bool>);

impl Iptal {
    pub fn yeni() -> (watch::Sender<bool>, Iptal) {
        let (tx, rx) = watch::channel(false);
        (tx, Iptal(rx))
    }

    /// `durdur` gelene dek bekler (gönderen düşerse sonsuza dek bekler).
    pub async fn bekle(&mut self) {
        if self.0.wait_for(|k| *k).await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

fn arguman<T: DeserializeOwned>(v: Value) -> Result<T, Kod> {
    serde_json::from_value(v).map_err(|_| "arguman")
}

fn kisa(s: &str, en_cok: usize) -> bool {
    let n = js_uzunlugu(s);
    (1..=en_cok).contains(&n)
}

/// Komut betiğini ortak yardımcılarla birlikte çalışacak ifadeye çevirir.
fn ifade(betik: &str, argumanlar: &[Value]) -> String {
    let betik = betik.trim_end().trim_end_matches(';');
    let args: Vec<String> = argumanlar.iter().map(Value::to_string).collect();
    format!(
        "(() => {{\n{ORTAK_JS}\nreturn ({betik})(M{}{});\n}})()",
        if args.is_empty() { "" } else { ", " },
        args.join(", ")
    )
}

/// Betiğin `{kod}` dönüşü: `null` başarı, dize kapalı hata kodu (listede olmayan kod `sayfa_hatasi` olur).
fn betik_kodu(v: &Value) -> Result<(), Kod> {
    match v.get("kod") {
        Some(Value::Null) => Ok(()),
        Some(Value::String(k)) => Err(match k.as_str() {
            "parola_alani" => "parola_alani",
            "captcha" => "captcha",
            "hedef_yok" => "hedef_yok",
            "hedef_belirsiz" => "hedef_belirsiz",
            "hedef_ortulu" => "hedef_ortulu",
            "odak_yok" => "odak_yok",
            "koken_degisti" => "koken_degisti",
            "tiklanmadi" => "tiklanmadi",
            _ => "sayfa_hatasi",
        }),
        _ => Err("sayfa_hatasi"),
    }
}

/// Bir komutu yürütür; `durdur` gelirse `durduruldu`. `karakter` son kadrodaki bir kimliktir (sunucu denetler) ya da yoktur.
pub async fn yurut(
    t: &Tarayici,
    komut: &str,
    argumanlar: Value,
    karakter: Option<&str>,
    iptal: &mut Iptal,
) -> Result<Value, Kod> {
    match komut {
        "ac" => {
            let a: AcArg = arguman(argumanlar)?;
            if !kisa(&a.adres, adres::ADRES_EN_COK) {
                return Err("arguman");
            }
            ac(t, &a.adres, karakter, iptal).await
        }
        "oku" => {
            let _: BosArg = arguman(argumanlar)?;
            kesilebilir(oku(t, karakter), iptal).await
        }
        "yaz" => {
            let a: YazArg = arguman(argumanlar)?;
            if !kisa(&a.hedef, HEDEF_EN_COK)
                || js_uzunlugu(&a.metin) > YAZI_EN_COK
                || !koken_gecerli(&a.koken)
            {
                return Err("arguman");
            }
            kesilebilir(
                yaz(t, &a.hedef, &a.metin, a.koken.as_deref(), a.birebir, karakter),
                iptal,
            )
            .await
        }
        "tikla" => {
            let a: TiklaArg = arguman(argumanlar)?;
            if !kisa(&a.hedef, HEDEF_EN_COK) || !koken_gecerli(&a.koken) {
                return Err("arguman");
            }
            kesilebilir(tikla(t, &a.hedef, a.koken.as_deref(), a.birebir, karakter), iptal).await
        }
        "kaydir" => {
            let a: KaydirArg = arguman(argumanlar)?;
            let miktar = a.miktar.unwrap_or(1);
            if (a.yon != "asagi" && a.yon != "yukari") || !(1..=10).contains(&miktar) {
                return Err("arguman");
            }
            kesilebilir(kaydir(t, &a.yon, miktar, karakter), iptal).await
        }
        "baglanti" => {
            let a: BaglantiArg = arguman(argumanlar)?;
            if !kisa(&a.adres, adres::ADRES_EN_COK) {
                return Err("arguman");
            }
            kesilebilir(baglanti(t, &a.adres), iptal).await
        }
        _ => Err("komut_yok"),
    }
}

async fn kesilebilir<F>(is: F, iptal: &mut Iptal) -> Result<Value, Kod>
where
    F: std::future::Future<Output = Result<Value, Kod>>,
{
    tokio::select! {
        r = is => r,
        _ = iptal.bekle() => Err("durduruldu"),
    }
}

/// İsteğe bağlı `koken` argümanı verilmişse bir kökenin biçiminde olmalıdır (`https://site.com`).
fn koken_gecerli(k: &Option<String>) -> bool {
    k.as_deref()
        .is_none_or(|k| k.len() <= 2_100 && adres::koken(k).as_deref() == Some(k))
}

fn hata(h: TarayiciHata) -> Kod {
    h.kod()
}

async fn sayfa_bilgisi(
    t: &Tarayici,
    cdp: &crate::cdp::Cdp,
    sekme: &Sekme,
) -> Result<(String, Option<String>), Kod> {
    let adres = t.adres(cdp, sekme).await.map_err(hata)?;
    let koken = adres::koken(&adres);
    Ok((adres, koken))
}

/// İmleç süzülmesinin en uzun beklemesi.
const SUZULME_EN_COK: Duration = Duration::from_millis(400);
/// `yaz`'da hapta yazma noktalarının süresi (ms).
const YAZMA_NOKTASI_MS: u64 = 900;

/// Katmanın bir işlevini programın yalıtılmış dünyasında çağırır; katman yoksa `null`. Hata yok sayılır.
async fn katman_cagir(
    t: &Tarayici,
    cdp: &crate::cdp::Cdp,
    sekme: &Sekme,
    baglam: Option<i64>,
    cagri: &str,
) -> Value {
    let baglam = match baglam {
        Some(b) => b,
        None => match t.dunya(cdp, sekme).await {
            Ok(b) => b,
            Err(_) => return Value::Null,
        },
    };
    let ifade = t.katman_cagri_ifadesi(cagri);
    t.degerlendir(cdp, sekme, baglam, &ifade, false)
        .await
        .unwrap_or(Value::Null)
}

/// Karakterin imlecini hedefe süzer ve süzülme kadar bekler (karakter yoksa hiçbir şey yapmaz). `tur`: `tikla` ve `yaz`
/// `xy`'ye, `ac` üst ortaya, `kaydir` sağ ortaya. `aninda`: süzülmeden (son düzeltme).
#[allow(clippy::too_many_arguments)]
async fn imlec_git(
    t: &Tarayici,
    cdp: &crate::cdp::Cdp,
    sekme: &Sekme,
    baglam: Option<i64>,
    karakter: Option<&str>,
    tur: &str,
    xy: Option<(f64, f64)>,
    aninda: bool,
) {
    let Some(id) = karakter else { return };
    let (x, y) = xy.map_or((Value::Null, Value::Null), |(x, y)| (json!(x), json!(y)));
    let cagri = format!("git({}, {}, {x}, {y}, {aninda})", json!(id), json!(tur));
    let v = katman_cagir(t, cdp, sekme, baglam, &cagri).await;
    if let (Some(fx), Some(fy)) = (v["fx"].as_f64(), v["fy"].as_f64()) {
        t.katman_konum(id, fx, fy);
    }
    let sure = Duration::from_millis(v["sure"].as_u64().unwrap_or(0)).min(SUZULME_EN_COK);
    if !sure.is_zero() {
        tokio::time::sleep(sure).await;
    }
}

async fn ac(t: &Tarayici, hedef: &str, karakter: Option<&str>, iptal: &mut Iptal) -> Result<Value, Kod> {
    let url = tokio::select! {
        r = adres::denetle(hedef, t_yerel(t)) => r.map_err(|r| r.kod())?,
        _ = iptal.bekle() => return Err("durduruldu"),
    };
    let (cdp, sekme) = kesilebilir_hazirla(t, iptal).await?;
    tokio::select! {
        _ = imlec_git(t, &cdp, &sekme, None, karakter, "ac", None, false) => {}
        _ = iptal.bekle() => return Err("durduruldu"),
    }
    t.git(&cdp, &sekme, url.as_str(), iptal).await?;
    let (adres, koken) = sayfa_bilgisi(t, &cdp, &sekme).await?;
    let bilgi = t
        .js(&cdp, &sekme, &ifade(OKU_JS, &[json!(0), json!(BASLIK_EN_COK)]))
        .await
        .map_err(hata)?;
    Ok(json!({ "adres": adres, "koken": koken, "baslik": bilgi["baslik"] }))
}

fn t_yerel(t: &Tarayici) -> bool {
    t.yerel_sayfa()
}

async fn kesilebilir_hazirla(
    t: &Tarayici,
    iptal: &mut Iptal,
) -> Result<(std::sync::Arc<crate::cdp::Cdp>, Sekme), Kod> {
    tokio::select! {
        r = t.hazirla() => r.map_err(hata),
        _ = iptal.bekle() => Err("durduruldu"),
    }
}

async fn oku(t: &Tarayici, karakter: Option<&str>) -> Result<Value, Kod> {
    let (cdp, sekme) = t.hazirla().await.map_err(hata)?;
    if let Some(id) = karakter {
        // İmleç görünen içerikte aşağı tarar (beklenmez; okuma hemen yapılır).
        let v = katman_cagir(t, &cdp, &sekme, None, &format!("tara({})", json!(id))).await;
        if let (Some(fx), Some(fy)) = (v["fx"].as_f64(), v["fy"].as_f64()) {
            t.katman_konum(id, fx, fy);
        }
    }
    let (adres, koken) = sayfa_bilgisi(t, &cdp, &sekme).await?;
    let v = t
        .js(
            &cdp,
            &sekme,
            &ifade(OKU_JS, &[json!(METIN_EN_COK), json!(BASLIK_EN_COK)]),
        )
        .await
        .map_err(hata)?;
    let metin = v["metin"].as_str().ok_or("sayfa_hatasi")?;
    let baslik = v["baslik"].as_str().ok_or("sayfa_hatasi")?;
    // Uzunluk betikten bağımsız olarak burada da sınırlanır.
    let (metin, kesildi) = if metin.chars().count() > METIN_EN_COK {
        (metin.chars().take(METIN_EN_COK).collect::<String>(), true)
    } else {
        (metin.to_string(), v["kesildi"] == true)
    };
    let baslik: String = baslik.chars().take(BASLIK_EN_COK).collect();
    Ok(json!({ "adres": adres, "koken": koken, "baslik": baslik, "metin": metin, "kesildi": kesildi }))
}

async fn yaz(
    t: &Tarayici,
    hedef: &str,
    metin: &str,
    koken: Option<&str>,
    birebir: bool,
    karakter: Option<&str>,
) -> Result<Value, Kod> {
    // Kart numarası, TC kimlik numarası ve hassas alan tanımı Chrome'a hiç gitmeden reddedilir.
    if hassas::hassas_alan(hedef) {
        return Err("parola_alani");
    }
    if hassas::hassas_rakam_var(metin) {
        return Err("hassas_veri");
    }
    let (cdp, sekme) = t.hazirla().await.map_err(hata)?;
    if let Some(id) = karakter {
        // Önce alan bulunur ve denetlenir (metin bu adıma gitmez); imleç alana süzülür, hapta yazma noktaları çıkar. Yazma
        // ayrı ve bütün denetimleri yeniden yapan tek eşzamanlı betiktedir.
        let v = t
            .js(
                &cdp,
                &sekme,
                &ifade(
                    YAZ_JS,
                    &[
                        json!(hedef),
                        json!(""),
                        json!(hassas::HASSAS_SOZCUK),
                        json!(hassas::HASSAS_OBEK),
                        json!(koken),
                        json!("konum"),
                        json!(birebir),
                    ],
                ),
            )
            .await
            .map_err(hata)?;
        betik_kodu(&v)?;
        if let (Some(x), Some(y)) = (v["x"].as_f64(), v["y"].as_f64()) {
            imlec_git(t, &cdp, &sekme, None, karakter, "yaz", Some((x, y)), false).await;
        }
        let _ = katman_cagir(
            t,
            &cdp,
            &sekme,
            None,
            &format!("yaziyor({}, {YAZMA_NOKTASI_MS})", json!(id)),
        )
        .await;
    }
    let v = t
        .js(
            &cdp,
            &sekme,
            &ifade(
                YAZ_JS,
                &[
                    json!(hedef),
                    json!(metin),
                    json!(hassas::HASSAS_SOZCUK),
                    json!(hassas::HASSAS_OBEK),
                    json!(koken),
                    json!("yaz"),
                    json!(birebir),
                ],
            ),
        )
        .await
        .map_err(hata)?;
    betik_kodu(&v)?;
    Ok(json!({}))
}

/// Tıklama: hedef bulunur, denetlenir ve aynı yalıtılmış dünyada bir bekçi kurulur; bekçi (pencerenin yakalama aşamasında)
/// hedefin kendisine ya da içine düşmeyen gerçek fare olaylarını durdurur ve sonucu bir sözle bildirir. Fare olayları CDP ile
/// gönderilir (ayrı `mouseMoved` yok); sonuç bekçiden gelir (güvenlik denetimi G1-2: denetim ile tıklama arasında sayfanın
/// hedefi değiştirmesi tıklamayı başka öğeye düşüremez). CDP fare olayları sayfanın içine verilir; işletim sisteminin fare
/// imleci hiç hareket etmez (T-2). Karakter verilmişse önce hedef bulunup imleç merkezine süzülür; denetim ve tıklama
/// süzülmeden sonra, aynı adımda yapılır (süzülme sırasında kayan sayfada eski noktaya tıklanmaz).
async fn tikla(
    t: &Tarayici,
    hedef: &str,
    koken: Option<&str>,
    birebir: bool,
    karakter: Option<&str>,
) -> Result<Value, Kod> {
    let (cdp, sekme) = t.hazirla().await.map_err(hata)?;
    if karakter.is_some() {
        let v = t
            .js(
                &cdp,
                &sekme,
                &ifade(
                    TIKLA_JS,
                    &[json!(hedef), json!(koken), json!("konum"), json!(birebir)],
                ),
            )
            .await
            .map_err(hata)?;
        betik_kodu(&v)?;
        if let (Some(x), Some(y)) = (v["x"].as_f64(), v["y"].as_f64()) {
            imlec_git(t, &cdp, &sekme, None, karakter, "tikla", Some((x, y)), false).await;
        }
    }
    let baglam = t.dunya(&cdp, &sekme).await.map_err(hata)?;
    let v = t
        .degerlendir(
            &cdp,
            &sekme,
            baglam,
            &ifade(
                TIKLA_JS,
                &[json!(hedef), json!(koken), json!("tikla"), json!(birebir)],
            ),
            false,
        )
        .await
        .map_err(hata)?;
    betik_kodu(&v)?;
    let (Some(x), Some(y)) = (v["x"].as_f64(), v["y"].as_f64()) else {
        return Err("sayfa_hatasi");
    };
    // Süzülmeden sonra hedef kaydıysa imleç tıklamanın noktasına hemen düzelir.
    imlec_git(
        t,
        &cdp,
        &sekme,
        Some(baglam),
        karakter,
        "tikla",
        Some((x, y)),
        true,
    )
    .await;
    let sid = Some(sekme.oturum.as_str());
    let bekci = t.degerlendir(&cdp, &sekme, baglam, "globalThis.__mimletTikla", true);
    let fare = async {
        for tur in ["mousePressed", "mouseReleased"] {
            cdp.cagir(
                "Input.dispatchMouseEvent",
                json!({ "type": tur, "x": x, "y": y, "button": "left", "clickCount": 1 }),
                sid,
            )
            .await
            .map_err(|h| hata(h.into()))?;
        }
        if let Some(id) = karakter {
            let _ = katman_cagir(t, &cdp, &sekme, Some(baglam), &format!("halka({})", json!(id))).await;
        }
        Ok::<(), Kod>(())
    };
    let (sonuc, gonderim) = tokio::join!(bekci, fare);
    gonderim?;
    betik_kodu(&sonuc.map_err(hata)?)?;
    Ok(json!({}))
}

/// W-072: adres o an açık sayfada bir bağlantı mı (`a[href]`, `area[href]`; tarayıcının çözdüğü mutlak adresle birebir). İmleç
/// hareket etmez; sayfa değişmez.
async fn baglanti(t: &Tarayici, adres: &str) -> Result<Value, Kod> {
    let (cdp, sekme) = t.hazirla().await.map_err(hata)?;
    let v = t
        .js(
            &cdp,
            &sekme,
            &ifade(BAGLANTI_JS, &[json!(adres), json!(BAGLANTI_TARAMA_EN_COK)]),
        )
        .await
        .map_err(hata)?;
    Ok(json!({ "var": v["var"] == true }))
}

async fn kaydir(t: &Tarayici, yon: &str, miktar: u32, karakter: Option<&str>) -> Result<Value, Kod> {
    let (cdp, sekme) = t.hazirla().await.map_err(hata)?;
    imlec_git(t, &cdp, &sekme, None, karakter, "kaydir", None, false).await;
    let v = t
        .js(&cdp, &sekme, &ifade(KAYDIR_JS, &[json!(yon), json!(miktar)]))
        .await
        .map_err(hata)?;
    Ok(json!({ "y": v["y"].as_i64().unwrap_or(0) }))
}

#[cfg(test)]
mod sinama {
    use super::*;

    #[test]
    fn listeler_hassas_rs_ile_ayni() {
        // `yaz.js`'e giden listeler `hassas.rs`'deki denetimle aynı sonucu vermeli.
        for s in hassas::HASSAS_SOZCUK {
            assert!(hassas::hassas_alan(s), "{s}");
        }
        for o in hassas::HASSAS_OBEK {
            assert!(hassas::hassas_alan(o), "{o}");
        }
    }

    #[test]
    fn ifade_bicimi() {
        let i = ifade("// x\n(function (M, a) { return a; });\n", &[json!("b")]);
        assert!(i.contains("return (// x\n(function (M, a) { return a; }))(M, \"b\");"));
        assert!(i.starts_with("(() => {\n"));
    }

    #[test]
    fn betik_kodlari() {
        assert_eq!(betik_kodu(&json!({"kod": null})), Ok(()));
        assert_eq!(betik_kodu(&json!({"kod": "parola_alani"})), Err("parola_alani"));
        assert_eq!(betik_kodu(&json!({"kod": "baska"})), Err("sayfa_hatasi"));
        assert_eq!(betik_kodu(&json!(null)), Err("sayfa_hatasi"));
    }

    #[test]
    fn arguman_sinirlari() {
        assert!(kisa("a", 500));
        assert!(!kisa("", 500));
        assert!(!kisa(&"a".repeat(501), 500));
        assert!(kisa(&"ş".repeat(500), 500));
    }
}
