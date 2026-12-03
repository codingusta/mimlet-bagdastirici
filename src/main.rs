// SPDX-License-Identifier: Apache-2.0
//! Mimlet bağdaştırıcısının giriş noktası: ayarları okur, `127.0.0.1:47613`'te dinler, pencere kapanınca (ya da Ctrl+C)
//! açtığı Chrome'u kapatıp çıkar. Yayın derlemesi genel anahtarı içinde taşır: çift tıklamayla argümansız açılır. Açılamazsa
//! nedeni iki dilde yazılır; program çift tıklamayla açıldıysa pencere Enter'a basılana dek açık kalır.

use mimlet_bagdastirici::{ayarlar, baslat, kayit};
use std::io::IsTerminal;
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    // Ek anahtar ortam değişkeni yalnız sınama derlemesinde okunur; yayın derlemesi yalnız gömülü anahtara güvenir.
    #[cfg(feature = "sinama")]
    let ortam = std::env::var(ayarlar::ANAHTAR_DEGISKENI).ok();
    #[cfg(not(feature = "sinama"))]
    let ortam = None;
    let a = match ayarlar::coz(
        std::env::args().skip(1).collect(),
        ortam,
        ayarlar::GENEL_ANAHTAR_DOSYASI,
    ) {
        Ok(a) => a,
        Err(ileti) => {
            eprintln!("{ileti}");
            kapatmadan_once_bekle();
            return ExitCode::from(2);
        }
    };
    let stdin_izle = a.stdin_izle;
    let calisan = match baslat(a).await {
        Ok(c) => c,
        Err(_) => {
            kayit::durum(
                "Mimlet bağdaştırıcısı açılamadı: port kullanımda (program zaten açık olabilir).",
                "The Mimlet adapter could not start: the port is in use (it may already be running).",
            );
            kapatmadan_once_bekle();
            return ExitCode::from(1);
        }
    };
    kayit::durum(
        "Mimlet bağdaştırıcısı açık: Mimlet'teki karakterler bu bilgisayardaki Chrome'u bununla kullanır. Kapatmak için bu pencereyi kapat.",
        "The Mimlet adapter is running: it lets Mimlet's characters use Chrome on this computer. Close this window to quit.",
    );
    if stdin_izle {
        tokio::select! {
            _ = bitisi_bekle() => {}
            _ = stdin_kapanisi() => {}
        }
    } else {
        bitisi_bekle().await;
    }
    calisan.kapat().await;
    ExitCode::SUCCESS
}

/// Program açılamadıysa ve pencere yalnız bu programınsa (çift tıklama) Enter'a basılana dek bekler: pencere hemen kapanmaz,
/// neden okunur. Komut satırından ya da başka bir programdan (sınama) açıldıysa beklemez: konsolu başka süreçlerle paylaşıyorsa
/// ya da standart girdi konsol değilse (boru, kapalı) beklemeden döner.
fn kapatmadan_once_bekle() {
    if !kendi_penceresi() || !std::io::stdin().is_terminal() {
        return;
    }
    kayit::durum("Kapatmak için Enter'a bas.", "Press Enter to close.");
    let mut satir = String::new();
    let _ = std::io::stdin().read_line(&mut satir);
}

/// Konsol penceresi yalnız bu sürecin mi (Windows çift tıklamada programa yeni bir konsol açar).
#[cfg(windows)]
fn kendi_penceresi() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleProcessList(liste: *mut u32, sayi: u32) -> u32;
    }
    let mut liste = [0u32; 4];
    // SAFETY: tampon `liste.len()` öğeliktir; işlev en çok o kadar öğe yazar ve konsola bağlı süreç sayısını döner (konsol
    // yoksa 0).
    let sayi = unsafe { GetConsoleProcessList(liste.as_mut_ptr(), liste.len() as u32) };
    sayi == 1
}

#[cfg(not(windows))]
fn kendi_penceresi() -> bool {
    false
}

/// Ctrl+C ya da (Windows'ta) konsol penceresinin kapanışı.
async fn bitisi_bekle() {
    #[cfg(windows)]
    {
        use tokio::signal::windows;
        match (windows::ctrl_close(), windows::ctrl_break()) {
            (Ok(mut kapanis), Ok(mut kirma)) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = kapanis.recv() => {}
                    _ = kirma.recv() => {}
                }
            }
            _ => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

/// Yalnız sınama (`--stdin-izle`): standart girdi kapanınca (sınayan süreç bitti) döner.
async fn stdin_kapanisi() {
    let _ = tokio::task::spawn_blocking(|| {
        let mut tampon = [0u8; 64];
        loop {
            match std::io::Read::read(&mut std::io::stdin(), &mut tampon) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    })
    .await;
}
