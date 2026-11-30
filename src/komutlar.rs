// SPDX-License-Identifier: Apache-2.0
//! Protokol v1 komutları: `ac`, `oku`, `yaz`, `tikla`, `kaydir` (`durdur` sunucudadır). Argümanlar mimlet-web'in
//! `tarayici_*` şemalarıyla aynı sınırlardadır (`apps/web/src/vekil/araclar.ts`); bilinmeyen alan kabul edilmez.
//! Sonuçlar ve hata kodları kapalıdır; sayfa içeriği, adres ve yazılan metin kayda girmez.

use crate::adres;
use crate::chrome::{Sekme, Tarayici, TarayiciHata};
use crate::hassas;
use crate::protokol::{AcArg, BosArg, KaydirArg, Kod, TiklaArg, YazArg, js_uzunlugu};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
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

/// Bir komutu yürütür; `durdur` gelirse `durduruldu`.
pub async fn yurut(t: &Tarayici, komut: &str, argumanlar: Value, iptal: &mut Iptal) -> Result<Value, Kod> {
    match komut {
        "ac" => {
            let a: AcArg = arguman(argumanlar)?;
            if !kisa(&a.adres, adres::ADRES_EN_COK) {
                return Err("arguman");
            }
            ac(t, &a.adres, iptal).await
        }
        "oku" => {
            let _: BosArg = arguman(argumanlar)?;
            kesilebilir(oku(t), iptal).await
        }
        "yaz" => {
            let a: YazArg = arguman(argumanlar)?;
            if !kisa(&a.hedef, HEDEF_EN_COK)
                || js_uzunlugu(&a.metin) > YAZI_EN_COK
                || !koken_gecerli(&a.koken)
            {
                return Err("arguman");
            }
            kesilebilir(yaz(t, &a.hedef, &a.metin, a.koken.as_deref()), iptal).await
        }
        "tikla" => {
            let a: TiklaArg = arguman(argumanlar)?;
            if !kisa(&a.hedef, HEDEF_EN_COK) || !koken_gecerli(&a.koken) {
                return Err("arguman");
            }
            kesilebilir(tikla(t, &a.hedef, a.koken.as_deref()), iptal).await
        }
        "kaydir" => {
            let a: KaydirArg = arguman(argumanlar)?;
            let miktar = a.miktar.unwrap_or(1);
            if (a.yon != "asagi" && a.yon != "yukari") || !(1..=10).contains(&miktar) {
                return Err("arguman");
            }
            kesilebilir(kaydir(t, &a.yon, miktar), iptal).await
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

async fn ac(t: &Tarayici, hedef: &str, iptal: &mut Iptal) -> Result<Value, Kod> {
    let url = tokio::select! {
        r = adres::denetle(hedef, t_yerel(t)) => r.map_err(|r| r.kod())?,
        _ = iptal.bekle() => return Err("durduruldu"),
    };
    let (cdp, sekme) = kesilebilir_hazirla(t, iptal).await?;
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

async fn oku(t: &Tarayici) -> Result<Value, Kod> {
    let (cdp, sekme) = t.hazirla().await.map_err(hata)?;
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

async fn yaz(t: &Tarayici, hedef: &str, metin: &str, koken: Option<&str>) -> Result<Value, Kod> {
    // Kart numarası, TC kimlik numarası ve hassas alan tanımı Chrome'a hiç gitmeden reddedilir.
    if hassas::hassas_alan(hedef) {
        return Err("parola_alani");
    }
    if hassas::hassas_rakam_var(metin) {
        return Err("hassas_veri");
    }
    let (cdp, sekme) = t.hazirla().await.map_err(hata)?;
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
/// hedefi değiştirmesi tıklamayı başka öğeye düşüremez).
async fn tikla(t: &Tarayici, hedef: &str, koken: Option<&str>) -> Result<Value, Kod> {
    let (cdp, sekme) = t.hazirla().await.map_err(hata)?;
    let baglam = t.dunya(&cdp, &sekme).await.map_err(hata)?;
    let v = t
        .degerlendir(
            &cdp,
            &sekme,
            baglam,
            &ifade(TIKLA_JS, &[json!(hedef), json!(koken)]),
            false,
        )
        .await
        .map_err(hata)?;
    betik_kodu(&v)?;
    let (Some(x), Some(y)) = (v["x"].as_f64(), v["y"].as_f64()) else {
        return Err("sayfa_hatasi");
    };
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
        Ok::<(), Kod>(())
    };
    let (sonuc, gonderim) = tokio::join!(bekci, fare);
    gonderim?;
    betik_kodu(&sonuc.map_err(hata)?)?;
    Ok(json!({}))
}

async fn kaydir(t: &Tarayici, yon: &str, miktar: u32) -> Result<Value, Kod> {
    let (cdp, sekme) = t.hazirla().await.map_err(hata)?;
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
