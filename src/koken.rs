// SPDX-License-Identifier: Apache-2.0
//! WebSocket yükseltmesinden önceki başlık denetimleri (ADR 0010 madde 2, kabul T-4).
//!
//! - `Host` yalnız `127.0.0.1:<port>` ya da `localhost:<port>` olabilir (DNS rebinding: başka bir ada çözülen sayfa
//!   bu programa kendi ana makine adıyla gelir ve reddedilir).
//! - `Origin` izin listesindeki bir kökenle **birebir** aynı olmalıdır; yoksa ya da eşleşmezse bağlantı kurulmaz.

/// Yayın derlemesinin izin listesi: Mimlet'in geliştirme (`vite`) ve önizleme (`vite preview`) kökenleri.
/// Yayın kökeni, yayın kararıyla birlikte buraya eklenir.
pub const VARSAYILAN_KOKENLER: &[&str] = &["http://localhost:5173", "http://localhost:4173"];

/// `Host` başlığı bu programın kendi adresi mi: `127.0.0.1:<port>` ya da `localhost:<port>` (ad büyük-küçük harf
/// duyarsız; port birebir). Başka ad, IPv6, portsuz yazım ve boşluk reddedilir.
pub fn host_gecerli(host: &str, port: u16) -> bool {
    let beklenen_port = port.to_string();
    let Some((ad, p)) = host.rsplit_once(':') else {
        return false;
    };
    if p != beklenen_port {
        return false;
    }
    ad == "127.0.0.1" || ad.eq_ignore_ascii_case("localhost")
}

/// `Origin` başlığı izin listesinde mi (birebir; büyük-küçük harf, sondaki `/` ve boşluk farkı başka kökendir).
pub fn koken_izinli(origin: &str, izinli: &[String]) -> bool {
    izinli.iter().any(|k| k == origin)
}

/// Komut satırından gelen ek kökenin biçimi: `http://` ya da `https://`, ana makine ve isteğe bağlı port; yol, sorgu,
/// kullanıcı bilgisi ve sondaki `/` yoktur (tarayıcının `Origin` başlığına yazdığı biçim).
pub fn koken_bicimi_gecerli(koken: &str) -> bool {
    let Ok(u) = url::Url::parse(koken) else {
        return false;
    };
    (u.scheme() == "http" || u.scheme() == "https")
        && u.username().is_empty()
        && u.password().is_none()
        && u.host_str().is_some()
        && u.origin().ascii_serialization() == koken
}

#[cfg(test)]
mod sinama {
    use super::*;

    #[test]
    fn host_yalniz_kendi_adresi() {
        assert!(host_gecerli("127.0.0.1:47613", 47613));
        assert!(host_gecerli("localhost:47613", 47613));
        assert!(host_gecerli("LocalHost:47613", 47613));
        assert!(!host_gecerli("127.0.0.1:47614", 47613));
        assert!(!host_gecerli("127.0.0.1", 47613));
        assert!(!host_gecerli("localhost", 47613));
        assert!(!host_gecerli("evil.example:47613", 47613));
        assert!(!host_gecerli("127.0.0.1.nip.io:47613", 47613));
        assert!(!host_gecerli("[::1]:47613", 47613));
        assert!(!host_gecerli("0.0.0.0:47613", 47613));
        assert!(!host_gecerli(" 127.0.0.1:47613", 47613));
        assert!(!host_gecerli("127.0.0.1:47613 ", 47613));
        assert!(!host_gecerli("127.0.0.1:047613", 47613));
        assert!(!host_gecerli("", 47613));
    }

    #[test]
    fn origin_birebir() {
        let izinli: Vec<String> = VARSAYILAN_KOKENLER.iter().map(|s| s.to_string()).collect();
        assert!(koken_izinli("http://localhost:5173", &izinli));
        assert!(koken_izinli("http://localhost:4173", &izinli));
        assert!(!koken_izinli("http://localhost:5173/", &izinli));
        assert!(!koken_izinli("http://127.0.0.1:5173", &izinli));
        assert!(!koken_izinli("https://localhost:5173", &izinli));
        assert!(!koken_izinli("http://LOCALHOST:5173", &izinli));
        assert!(!koken_izinli("http://localhost:5174", &izinli));
        assert!(!koken_izinli("null", &izinli));
        assert!(!koken_izinli("https://evil.example", &izinli));
        assert!(!koken_izinli("", &izinli));
    }

    #[test]
    fn ek_koken_bicimi() {
        assert!(koken_bicimi_gecerli("http://localhost:4300"));
        assert!(koken_bicimi_gecerli("https://mimlet.example"));
        assert!(!koken_bicimi_gecerli("http://localhost:4300/"));
        assert!(!koken_bicimi_gecerli("http://localhost:4300/yol"));
        assert!(!koken_bicimi_gecerli("ws://localhost:4300"));
        assert!(!koken_bicimi_gecerli("http://a@localhost:4300"));
        assert!(!koken_bicimi_gecerli("null"));
        assert!(!koken_bicimi_gecerli("HTTP://localhost:4300"));
    }
}
