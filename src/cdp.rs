// SPDX-License-Identifier: Apache-2.0
//! Küçük, elle yazılmış Chrome DevTools Protocol istemcisi. Tek bir tarayıcı düzeyi WebSocket bağlantısı; sekme
//! komutları düz (`flatten`) oturum kimliğiyle aynı bağlantıdan gider. Bağlantı yalnız Chrome'un kendi yazdığı
//! `DevToolsActivePort` dosyasındaki `127.0.0.1` adresinedir.

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::{Mutex, broadcast, mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

/// Bir CDP komutunun en uzun süresi.
const KOMUT_SURESI: Duration = Duration::from_secs(30);
/// Chrome'dan gelen bir iletinin en büyük boyu (bayt).
const ILETI_EN_COK: usize = 64 * 1024 * 1024;

/// CDP olayı.
#[derive(Debug, Clone)]
pub struct Olay {
    pub method: String,
    pub params: Value,
    pub oturum: Option<String>,
}

/// CDP hatası (iç; istemciye kapalı kodla yansır).
#[derive(Debug)]
pub enum CdpHata {
    /// Bağlantı kapandı ya da kurulamadı.
    Kapandi,
    /// Komut zamanında yanıtlanmadı.
    ZamanAsimi,
    /// Chrome komutu reddetti (`error` alanı; ileti kayda yazılmaz).
    Yanit,
}

type Bekleyenler = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, CdpHata>>>>>;

/// Dinleyenlere hiç verilmeyen olaylar. `Runtime.enable` (yalnız katmanın ayrı bağlantısında; bağlama için gerekir, W-071)
/// sayfanın her konsol iletisini, istisnasını ve yürütme bağlamını olay olarak gönderir: sayfa bunlarla olay kanalını taşırıp
/// düğme bildirimlerini kaçırtamasın. `Runtime` olaylarından yalnız `Runtime.bindingCalled` geçer; büyük iletiler ayrıştırılmadan
/// atılır. İleti sınırını aşan dev bir konsol iletisi bağlantıyı koparır: bu yüzden `Runtime` ana (denetim) bağlantısında hiç
/// açılmaz; katman bağlantısı koparsa yeniden kurulur, o sürede basmalar yoklamayla gelir (güvenlik denetimi G3-2, G4-2).
fn gurultulu(method: &str) -> bool {
    method.starts_with("Runtime.") && method != "Runtime.bindingCalled"
}

pub struct Cdp {
    gonderici: mpsc::UnboundedSender<String>,
    bekleyen: Bekleyenler,
    sonraki: AtomicU64,
    olaylar: broadcast::Sender<Olay>,
    kapali: Arc<AtomicBool>,
}

impl Cdp {
    /// `ws://127.0.0.1:<port>/devtools/browser/<kimlik>` adresine bağlanır.
    pub async fn baglan(adres: &str) -> Result<Arc<Cdp>, CdpHata> {
        if !adres.starts_with("ws://127.0.0.1:") {
            return Err(CdpHata::Kapandi);
        }
        let ayar = WebSocketConfig::default()
            .max_message_size(Some(ILETI_EN_COK))
            .max_frame_size(Some(ILETI_EN_COK));
        let (ws, _) = tokio::time::timeout(
            Duration::from_secs(10),
            tokio_tungstenite::connect_async_with_config(adres, Some(ayar), true),
        )
        .await
        .map_err(|_| CdpHata::ZamanAsimi)?
        .map_err(|_| CdpHata::Kapandi)?;
        let (mut yazici, mut okuyucu) = ws.split();
        let (gonderici, mut alici) = mpsc::unbounded_channel::<String>();
        let bekleyen: Bekleyenler = Arc::new(Mutex::new(HashMap::new()));
        let (olaylar, _) = broadcast::channel(8_192);
        let kapali = Arc::new(AtomicBool::new(false));

        let k = kapali.clone();
        tokio::spawn(async move {
            while let Some(metin) = alici.recv().await {
                if yazici.send(Message::text(metin)).await.is_err() {
                    break;
                }
            }
            k.store(true, Ordering::SeqCst);
            let _ = yazici.close().await;
        });

        let (b, o, k) = (bekleyen.clone(), olaylar.clone(), kapali.clone());
        tokio::spawn(async move {
            while let Some(Ok(ileti)) = okuyucu.next().await {
                let Message::Text(metin) = ileti else {
                    continue;
                };
                // Chrome olayı `{"method":"…` ile başlatır: gürültülü olay ayrıştırılmadan atılır (büyük konsol iletileri).
                if let Some(m) = metin
                    .as_str()
                    .strip_prefix("{\"method\":\"")
                    .and_then(|s| s.split('"').next())
                    && gurultulu(m)
                {
                    continue;
                }
                let Ok(v) = serde_json::from_str::<Value>(metin.as_str()) else {
                    continue;
                };
                if let Some(no) = v.get("id").and_then(Value::as_u64) {
                    if let Some(tx) = b.lock().await.remove(&no) {
                        let sonuc = if v.get("error").is_some() {
                            Err(CdpHata::Yanit)
                        } else {
                            Ok(v.get("result").cloned().unwrap_or(Value::Null))
                        };
                        let _ = tx.send(sonuc);
                    }
                } else if let Some(m) = v.get("method").and_then(Value::as_str) {
                    if gurultulu(m) {
                        continue;
                    }
                    let _ = o.send(Olay {
                        method: m.to_string(),
                        params: v.get("params").cloned().unwrap_or(Value::Null),
                        oturum: v.get("sessionId").and_then(Value::as_str).map(str::to_string),
                    });
                }
            }
            k.store(true, Ordering::SeqCst);
            for (_, tx) in b.lock().await.drain() {
                let _ = tx.send(Err(CdpHata::Kapandi));
            }
            // Dinleyenlere kapanışı bildir.
            let _ = o.send(Olay {
                method: String::from("Mimlet.kapandi"),
                params: Value::Null,
                oturum: None,
            });
        });

        Ok(Arc::new(Cdp {
            gonderici,
            bekleyen,
            sonraki: AtomicU64::new(1),
            olaylar,
            kapali,
        }))
    }

    /// Bağlantı kapandı mı.
    pub fn kapali(&self) -> bool {
        self.kapali.load(Ordering::SeqCst)
    }

    /// Olaylara abone olur.
    pub fn olaylar(&self) -> broadcast::Receiver<Olay> {
        self.olaylar.subscribe()
    }

    /// Komutu gönderir ve yanıtı bekler.
    pub async fn cagir(&self, method: &str, params: Value, oturum: Option<&str>) -> Result<Value, CdpHata> {
        self.cagir_sureli(method, params, oturum, KOMUT_SURESI).await
    }

    /// Komutu verilen süre sınırıyla gönderir.
    pub async fn cagir_sureli(
        &self,
        method: &str,
        params: Value,
        oturum: Option<&str>,
        sure: Duration,
    ) -> Result<Value, CdpHata> {
        if self.kapali() {
            return Err(CdpHata::Kapandi);
        }
        let no = self.sonraki.fetch_add(1, Ordering::SeqCst);
        let mut ileti = json!({ "id": no, "method": method, "params": params });
        if let Some(s) = oturum {
            ileti["sessionId"] = Value::String(s.to_string());
        }
        let (tx, rx) = oneshot::channel();
        self.bekleyen.lock().await.insert(no, tx);
        if self.gonderici.send(ileti.to_string()).is_err() {
            self.bekleyen.lock().await.remove(&no);
            return Err(CdpHata::Kapandi);
        }
        match tokio::time::timeout(sure, rx).await {
            Ok(Ok(sonuc)) => sonuc,
            Ok(Err(_)) => Err(CdpHata::Kapandi),
            Err(_) => {
                self.bekleyen.lock().await.remove(&no);
                Err(CdpHata::ZamanAsimi)
            }
        }
    }
}
