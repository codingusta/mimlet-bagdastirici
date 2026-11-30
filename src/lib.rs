// SPDX-License-Identifier: Apache-2.0
//! Mimlet bağdaştırıcısı: Mimlet web uygulamasının karakterleri için bu bilgisayardaki Chrome'u süren küçük program
//! (ADR 0010). Yapay zekâ çağırmaz, anahtar taşımaz, sunucuya kendisi bağlanmaz; yalnız `127.0.0.1`'de dinler.

pub mod adres;
pub mod ayarlar;
pub mod belirtec;
pub mod cdp;
pub mod chrome;
pub mod hassas;
pub mod kapsul;
pub mod katman;
pub mod kayit;
pub mod koken;
pub mod komutlar;
pub mod protokol;
pub mod sunucu;

use chrome::{ChromeAyari, Tarayici};
use ed25519_dalek::VerifyingKey;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// Programın sabit portu (yalnız sınama derlemesinde `--port` ile değişir).
pub const PORT: u16 = 47613;
/// Programın sürümü.
pub const SURUM: &str = env!("CARGO_PKG_VERSION");

/// Programın ayarları.
#[derive(Debug, Clone)]
pub struct Ayarlar {
    pub port: u16,
    /// Yalnız sınama: standart girdi kapanınca çık (`main.rs`).
    pub stdin_izle: bool,
    pub anahtarlar: Vec<VerifyingKey>,
    pub kokenler: Vec<String>,
    pub chrome: ChromeAyari,
}

/// Çalışan program.
pub struct Calisan {
    /// Dinlenen port (sınamada `0` verilirse işletim sisteminin seçtiği).
    pub port: u16,
    kapat: Option<oneshot::Sender<()>>,
    gorev: JoinHandle<()>,
    tarayici: Arc<Tarayici>,
}

impl Calisan {
    /// Dinlemeyi bırakır ve programın açtığı Chrome'u kapatır.
    pub async fn kapat(mut self) {
        if let Some(k) = self.kapat.take() {
            let _ = k.send(());
        }
        let _ = (&mut self.gorev).await;
        self.tarayici.kapat().await;
    }
}

/// `127.0.0.1:<port>`'ta dinlemeye başlar.
pub async fn baslat(a: Ayarlar) -> std::io::Result<Calisan> {
    let dinleyici = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, a.port))).await?;
    let port = dinleyici.local_addr()?.port();
    let tarayici = Tarayici::yeni(a.chrome);
    let p = sunucu::Paylasilan::yeni(
        port,
        a.kokenler,
        belirtec::Dogrulayici::yeni(a.anahtarlar),
        tarayici.clone(),
    );
    let (kapat, kapat_rx) = oneshot::channel();
    let gorev = tokio::spawn(sunucu::dinle(dinleyici, p, kapat_rx));
    Ok(Calisan {
        port,
        kapat: Some(kapat),
        gorev,
        tarayici,
    })
}
