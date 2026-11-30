// SPDX-License-Identifier: Apache-2.0
//! `ac` komutunun ve denetlenen sekmedeki her belge isteğinin adres kuralı (protokol v1 `ac`; mimlet-web
//! `apps/server/src/vekil/adres.ts` ile aynı kural).
//!
//! - Yalnız `http:` ve `https:`; kullanıcı adı ve parola yok; ana makine boş değil.
//! - Yazılı IP yerel, özel, bağlantı yerel, çok noktaya yayın ya da ayrılmışsa reddedilir (`ozel_adres`).
//! - `localhost`, `.localhost`, `.local`, `.internal` ve tek etiketli ad reddedilir.
//! - Ad, açmadan önce çözümlenir: çözülen adreslerin **hepsi** herkese açık olmalıdır (DNS rebinding'e karşı ilk katman;
//!   ikinci katman Chrome'un gerçekten bağlandığı adresin denetimidir, `chrome.rs`).
//! - Program yalnız yazdırılabilir ASCII kabul eder: Mimlet adresi `URL.href` ile normalleştirip gönderir.
//!
//! Sınama derlemesindeki `--yerel-sayfa` yalnız `127.0.0.1`'i açar (yerel sınama sayfası); yayın derlemesinde yoktur.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;
use url::{Host, Url};

/// Adresin en uzun hâli (karakter; mimlet-web `ADRES_EN_COK`).
pub const ADRES_EN_COK: usize = 2_048;
/// Ad çözümlemesinin en uzun süresi.
const COZUMLEME_SURESI: Duration = Duration::from_secs(5);

/// Adres reddinin kapalı kodu (protokoldeki hata kodları).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdresRed {
    /// Biçim, şema, kullanıcı bilgisi ya da uzunluk.
    Gecersiz,
    /// Yerel, özel ya da ayrılmış adres; yerel ad.
    Ozel,
    /// Ad çözümlenemedi.
    Cozulemedi,
}

impl AdresRed {
    pub fn kod(self) -> &'static str {
        match self {
            AdresRed::Gecersiz => "adres_gecersiz",
            AdresRed::Ozel => "ozel_adres",
            AdresRed::Cozulemedi => "ad_cozulemedi",
        }
    }
}

/// `a.b.c.d/önek` aralıklarından birinde mi.
fn aralikta(ip: Ipv4Addr, araliklar: &[([u8; 4], u8)]) -> bool {
    let n = u32::from(ip);
    araliklar.iter().any(|(bas, onek)| {
        let b = u32::from(Ipv4Addr::from(*bas));
        let maske = if *onek == 0 {
            0
        } else {
            u32::MAX << (32 - u32::from(*onek))
        };
        n & maske == b & maske
    })
}

/// Yerel, özel ya da ayrılmış IPv4 (mimlet-web `OZEL_IPV4` ile aynı liste).
pub fn ozel_ipv4(ip: Ipv4Addr) -> bool {
    aralikta(
        ip,
        &[
            ([0, 0, 0, 0], 8),
            ([10, 0, 0, 0], 8),
            ([100, 64, 0, 0], 10),
            ([127, 0, 0, 0], 8),
            ([169, 254, 0, 0], 16),
            ([172, 16, 0, 0], 12),
            ([192, 168, 0, 0], 16),
            ([224, 0, 0, 0], 4),
            ([240, 0, 0, 0], 4),
        ],
    )
}

/// Yerel, özel ya da ayrılmış IPv6 (mimlet-web `ozelIpv6` ile aynı kural): `::`, `::1`, IPv4 eşlenmiş ve uyumlu
/// (gömülü IPv4'e bakılır), NAT64 `64:ff9b::/96` (gömülü IPv4), `fc00::/7`, `fe80::/10`, `fec0::/10`, `ff00::/8`.
pub fn ozel_ipv6(ip: Ipv6Addr) -> bool {
    let g = ip.segments();
    let gomulu = Ipv4Addr::new((g[6] >> 8) as u8, g[6] as u8, (g[7] >> 8) as u8, g[7] as u8);
    let ilk_bes_sifir = g[..5].iter().all(|x| *x == 0);
    if ilk_bes_sifir && g[5] == 0 && g[6] == 0 && (g[7] == 0 || g[7] == 1) {
        return true;
    }
    if ilk_bes_sifir && (g[5] == 0xffff || g[5] == 0) {
        return ozel_ipv4(gomulu);
    }
    if g[0] == 0x64 && g[1] == 0xff9b && g[2..6].iter().all(|x| *x == 0) {
        return ozel_ipv4(gomulu);
    }
    (g[0] & 0xfe00) == 0xfc00
        || (g[0] & 0xffc0) == 0xfe80
        || (g[0] & 0xffc0) == 0xfec0
        || (g[0] & 0xff00) == 0xff00
}

/// Bir IP yerel, özel ya da ayrılmış mı. `yerel_sayfa` (yalnız sınama) `127.0.0.1`'i açar.
pub fn ozel_ip(ip: IpAddr, yerel_sayfa: bool) -> bool {
    match ip {
        IpAddr::V4(v4) => !(yerel_sayfa && v4 == Ipv4Addr::LOCALHOST) && ozel_ipv4(v4),
        IpAddr::V6(v6) => ozel_ipv6(v6),
    }
}

/// Yerel ad: `localhost`, `local`, `internal` ya da bunlarla biten ad (RFC 6761, RFC 6762).
fn yerel_ad(ad: &str) -> bool {
    ["localhost", "local", "internal"]
        .iter()
        .any(|son| ad == *son || ad.ends_with(&format!(".{son}")))
}

/// Ad çözümlemesinden önceki denetim: geçerse normalleştirilmiş adres. Ad çözümlemesi gerekiyorsa çağıran
/// `cozumle_ve_denetle`'yi de çağırır.
pub fn on_denetim(adres: &str, yerel_sayfa: bool) -> Result<Url, AdresRed> {
    if adres.is_empty() || adres.len() > ADRES_EN_COK || !adres.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return Err(AdresRed::Gecersiz);
    }
    let u = Url::parse(adres).map_err(|_| AdresRed::Gecersiz)?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return Err(AdresRed::Gecersiz);
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err(AdresRed::Gecersiz);
    }
    if u.as_str().len() > ADRES_EN_COK {
        return Err(AdresRed::Gecersiz);
    }
    match u.host() {
        None => Err(AdresRed::Gecersiz),
        Some(Host::Ipv4(ip)) => {
            if ozel_ip(IpAddr::V4(ip), yerel_sayfa) {
                Err(AdresRed::Ozel)
            } else {
                Ok(u)
            }
        }
        Some(Host::Ipv6(ip)) => {
            if ozel_ipv6(ip) {
                Err(AdresRed::Ozel)
            } else {
                Ok(u)
            }
        }
        Some(Host::Domain(ad)) => {
            let ad = ad.trim_end_matches('.').to_ascii_lowercase();
            if ad.is_empty() {
                Err(AdresRed::Gecersiz)
            } else if yerel_ad(&ad) || !ad.contains('.') {
                Err(AdresRed::Ozel)
            } else {
                Ok(u)
            }
        }
    }
}

/// Adın çözümlendiği adreslerin hepsi herkese açık mı (yazılı IP'de çözümleme yapılmaz).
pub async fn cozumle_ve_denetle(u: &Url, yerel_sayfa: bool) -> Result<(), AdresRed> {
    let Some(Host::Domain(ad)) = u.host() else {
        return Ok(());
    };
    let port = u.port_or_known_default().unwrap_or(443);
    let hedef = format!("{}:{port}", ad.trim_end_matches('.'));
    let adresler = tokio::time::timeout(COZUMLEME_SURESI, tokio::net::lookup_host(hedef))
        .await
        .map_err(|_| AdresRed::Cozulemedi)?
        .map_err(|_| AdresRed::Cozulemedi)?
        .map(|s| s.ip())
        .collect::<Vec<_>>();
    if adresler.is_empty() {
        return Err(AdresRed::Cozulemedi);
    }
    if adresler.iter().any(|ip| ozel_ip(*ip, yerel_sayfa)) {
        return Err(AdresRed::Ozel);
    }
    Ok(())
}

/// Tam denetim: ön denetim ve ad çözümlemesi.
pub async fn denetle(adres: &str, yerel_sayfa: bool) -> Result<Url, AdresRed> {
    let u = on_denetim(adres, yerel_sayfa)?;
    cozumle_ve_denetle(&u, yerel_sayfa).await?;
    Ok(u)
}

/// Adresin kökeni (`https://site.com`); kökeni olmayan adreste (`about:blank`, `data:`) `None`.
pub fn koken(adres: &str) -> Option<String> {
    let u = Url::parse(adres).ok()?;
    match u.origin() {
        url::Origin::Tuple(..) => Some(u.origin().ascii_serialization()),
        url::Origin::Opaque(_) => None,
    }
}

#[cfg(test)]
mod sinama {
    use super::*;

    fn kod(adres: &str) -> Result<String, AdresRed> {
        on_denetim(adres, false).map(|u| u.to_string())
    }

    #[test]
    fn herkese_acik_adresler() {
        assert_eq!(
            kod("https://ornek.com/yol?x=1").unwrap(),
            "https://ornek.com/yol?x=1"
        );
        assert_eq!(kod("http://ORNEK.com").unwrap(), "http://ornek.com/");
        assert!(kod("https://8.8.8.8/").is_ok());
        assert!(kod("https://[2001:4860:4860::8888]/").is_ok());
        assert!(kod("https://ornek.com./").is_ok());
        assert!(kod("https://xn--rnek-zoa.com/").is_ok());
        // IPv4 uyumlu biçimde gömülü herkese açık adres (mimlet-web ile aynı).
        assert!(kod("http://[::8.8.8.8]/").is_ok());
    }

    #[test]
    fn sema_ve_bicim() {
        for a in [
            "",
            "ftp://ornek.com/",
            "file:///C:/Windows",
            "javascript:alert(1)",
            "data:text/html,x",
            "chrome://settings",
            "about:blank",
            "https://kullanici:parola@ornek.example/",
            "https://kullanici@ornek.example/",
            "https://ornek.com/ boşluk",
            "https://ornek.com/\u{200b}",
            "https://örnek.com/",
            "https://ornek.com/\t",
            "http://",
        ] {
            assert_eq!(kod(a), Err(AdresRed::Gecersiz), "{a}");
        }
        assert_eq!(
            kod(&format!("https://ornek.com/{}", "a".repeat(2_100))),
            Err(AdresRed::Gecersiz)
        );
    }

    #[test]
    fn ozel_adresler() {
        for a in [
            "http://127.0.0.1/",
            "http://127.1.2.3:8080/",
            "http://2130706433/",
            "http://0x7f.1/",
            "http://0177.0.0.1/",
            "http://0.0.0.0/",
            "http://10.0.0.1/",
            "http://100.64.0.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://172.16.0.1/",
            "http://172.31.255.255/",
            "http://192.168.1.1/",
            "http://224.0.0.1/",
            "http://255.255.255.255/",
            "http://[::1]/",
            "http://[::]/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:7f00:1]/",
            "http://[::ffff:192.168.0.1]/",
            "http://[64:ff9b::10.0.0.1]/",
            "http://[fc00::1]/",
            "http://[fd12:3456::1]/",
            "http://[fe80::1]/",
            "http://[fec0::1]/",
            "http://[ff02::1]/",
            "http://localhost/",
            "http://LOCALHOST:47613/",
            "http://a.localhost/",
            "http://yazici.local/",
            "http://hizmet.internal/",
            "http://yonlendirici/",
            "http://localhost./",
            // WHATWG: fazladan eğik çizgi yok sayılır, ad tek etiketli `yol` olur (JS `URL` ile aynı).
            "http:///yol",
        ] {
            assert_eq!(kod(a), Err(AdresRed::Ozel), "{a}");
        }
        // Sınır komşuları herkese açıktır.
        assert!(kod("http://172.32.0.1/").is_ok());
        assert!(kod("http://100.128.0.1/").is_ok());
        assert!(kod("http://169.255.0.1/").is_ok());
        assert!(kod("http://11.0.0.1/").is_ok());
    }

    #[test]
    fn yerel_sayfa_yalniz_127_0_0_1() {
        assert!(on_denetim("http://127.0.0.1:8080/sayfa.html", true).is_ok());
        assert_eq!(on_denetim("http://127.0.0.2/", true).err(), Some(AdresRed::Ozel));
        assert_eq!(
            on_denetim("http://localhost:8080/", true).err(),
            Some(AdresRed::Ozel)
        );
        assert_eq!(
            on_denetim("http://192.168.1.1/", true).err(),
            Some(AdresRed::Ozel)
        );
        assert_eq!(on_denetim("http://[::1]/", true).err(), Some(AdresRed::Ozel));
        assert_eq!(
            on_denetim("http://127.0.0.1:8080/", false).err(),
            Some(AdresRed::Ozel)
        );
    }

    #[test]
    fn kokenler() {
        assert_eq!(
            koken("https://ornek.com/a/b?c").as_deref(),
            Some("https://ornek.com")
        );
        assert_eq!(
            koken("http://127.0.0.1:8080/x").as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(koken("about:blank"), None);
        assert_eq!(koken("data:text/html,x"), None);
    }

    #[tokio::test]
    async fn cozumleme_yazili_ipde_yapilmaz() {
        let u = on_denetim("https://8.8.8.8/", false).unwrap();
        assert!(cozumle_ve_denetle(&u, false).await.is_ok());
    }
}
