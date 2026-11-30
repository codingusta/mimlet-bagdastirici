// SPDX-License-Identifier: Apache-2.0
//! Mimlet bağdaştırıcısının giriş noktası: ayarları okur, `127.0.0.1:47613`'te dinler, pencere kapanınca (ya da Ctrl+C)
//! açtığı Chrome'u kapatıp çıkar.

use mimlet_bagdastirici::{ayarlar, baslat, kayit};
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let ortam = std::env::var(ayarlar::ANAHTAR_DEGISKENI).ok();
    let a = match ayarlar::coz(std::env::args().skip(1).collect(), ortam) {
        Ok(a) => a,
        Err(ileti) => {
            eprintln!("{ileti}");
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
            return ExitCode::from(1);
        }
    };
    kayit::durum(
        "Mimlet bağdaştırıcısı açık. Kapatmak için bu pencereyi kapat.",
        "The Mimlet adapter is running. Close this window to quit.",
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
