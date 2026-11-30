// SPDX-License-Identifier: Apache-2.0
//! Tümleşik sınamalar: gerçek program (sınama derlemesi), gerçek Chromium ve yerel sınama sayfaları. Kabul ölçütleri
//! ADR 0010 T-1 (sayfayı aç ve oku), T-4 (yanlış `Origin` reddedilir), T-7 (parola alanına hiçbir karakter yazılmaz)
//! ve özel adres reddi.
//!
//! Chromium: `MIMLET_SINAMA_CHROME` (yol) ya da Playwright'in kurduğu Chromium (`%LOCALAPPDATA%\ms-playwright`).
//! Bulunamazsa sınamalar düşer; bilerek atlamak için `MIMLET_SINAMA_CHROME=atla`. Profil her sınamada geçici klasördür;
//! sınamalar internete çıkmaz (yalnız 127.0.0.1 ve ulaşılmayan özel adresler).

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{SinkExt, StreamExt};
use mimlet_bagdastirici::chrome::ChromeAyari;
use mimlet_bagdastirici::{Ayarlar, Calisan, baslat, belirtec, koken};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

const KOKEN: &str = "http://localhost:5173";
static SAYAC: AtomicU64 = AtomicU64::new(0);
// Sınamaların Chrome'ları sırayla açılır: Windows'ta aynı anda açılan birkaç Chromium'da ilk gezinme ara sıra Chrome'un içinde,
// istek ağa çıkmadan (Fetch kesmesinden önce) takılıyordu (paralel 20 koşuda 5 `zaman_asimi`, sırayla 12 koşuda 0). Programın
// kendisi tek Chrome açar.
static CHROME_SIRASI: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

type Ws = tokio_tungstenite::WebSocketStream<TcpStream>;

fn chromium() -> Option<PathBuf> {
    match std::env::var("MIMLET_SINAMA_CHROME") {
        Ok(v) if v == "atla" => return None,
        Ok(v) => return Some(PathBuf::from(v)),
        Err(_) => {}
    }
    let kok = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("ms-playwright");
    let mut adaylar: Vec<PathBuf> = std::fs::read_dir(&kok)
        .ok()?
        .filter_map(Result::ok)
        .map(|g| g.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("chromium-"))
        })
        .map(|p| p.join("chrome-win64").join("chrome.exe"))
        .filter(|p| p.is_file())
        .collect();
    adaylar.sort();
    let yol = adaylar.pop();
    assert!(
        yol.is_some(),
        "Chromium bulunamadı: MIMLET_SINAMA_CHROME ver ya da atlamak için MIMLET_SINAMA_CHROME=atla"
    );
    yol
}

fn anahtar() -> SigningKey {
    SigningKey::from_bytes(&[42; 32])
}

fn simdi() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

/// Mimlet sunucusunun vereceği biçimde belirteç.
fn belirtec_uret(a: &SigningKey, koken: &str, son: i64) -> String {
    belirtec_hesapla(a, koken, son, "0123456789abcdef")
}

fn belirtec_hesapla(a: &SigningKey, koken: &str, son: i64, hesap: &str) -> String {
    let n = SAYAC.fetch_add(1, Ordering::SeqCst);
    let nonce = format!("{:0>22}", format!("{}x{n}", std::process::id()));
    let yuk = format!(r#"{{"v":1,"koken":"{koken}","hesap":"{hesap}","son":{son},"nonce":"{nonce}"}}"#);
    let mut m = belirtec::IMZA_BAGLAMI.to_vec();
    m.extend_from_slice(yuk.as_bytes());
    format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(yuk.as_bytes()),
        URL_SAFE_NO_PAD.encode(a.sign(&m).to_bytes())
    )
}

struct Program {
    calisan: Calisan,
    profil: PathBuf,
    _sira: tokio::sync::MutexGuard<'static, ()>,
}

impl Program {
    async fn kapat(self) {
        self.calisan.kapat().await;
        let _ = std::fs::remove_dir_all(&self.profil);
    }
}

async fn program_ac(yerel_sayfa: bool) -> Option<Program> {
    let yol = chromium()?;
    let sira = CHROME_SIRASI.lock().await;
    let profil = std::env::temp_dir().join(format!(
        "mimlet-bagdastirici-sinama-{}-{}",
        std::process::id(),
        SAYAC.fetch_add(1, Ordering::SeqCst)
    ));
    let calisan = baslat(Ayarlar {
        port: 0,
        stdin_izle: false,
        anahtarlar: vec![anahtar().verifying_key()],
        kokenler: koken::VARSAYILAN_KOKENLER.iter().map(|s| s.to_string()).collect(),
        chrome: ChromeAyari {
            yol: Some(yol),
            profil: profil.clone(),
            basliksiz: true,
            yerel_sayfa,
        },
    })
    .await
    .unwrap();
    Some(Program {
        calisan,
        profil,
        _sira: sira,
    })
}

/// Elle yazılmış yükseltme isteği; yanıtın durum kodunu döner (`Host` ve `Origin` sınamanın verdiğidir, `None`: yok).
async fn ham_yukseltme(port: u16, host: Option<&str>, origin: Option<&str>, yol: &str) -> u16 {
    let mut akim = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let mut satirlar = vec![
        format!("GET {yol} HTTP/1.1"),
        String::from("Connection: Upgrade"),
        String::from("Upgrade: websocket"),
        String::from("Sec-WebSocket-Version: 13"),
        String::from("Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ=="),
    ];
    if let Some(h) = host {
        satirlar.push(format!("Host: {h}"));
    }
    if let Some(o) = origin {
        satirlar.push(format!("Origin: {o}"));
    }
    let istek = format!("{}\r\n\r\n", satirlar.join("\r\n"));
    akim.write_all(istek.as_bytes()).await.unwrap();
    let mut tampon = vec![0u8; 1024];
    let n = tokio::time::timeout(Duration::from_secs(10), akim.read(&mut tampon))
        .await
        .unwrap()
        .unwrap_or(0);
    let yanit = String::from_utf8_lossy(&tampon[..n]).to_string();
    yanit.split(' ').nth(1).and_then(|k| k.parse().ok()).unwrap_or(0)
}

/// Mimlet'in yükseltme isteği (doğru `Host` ve `Origin`); yuva boşalana dek kısa aralıkla yeniden dener (istemcinin
/// yeniden denemesi gibi).
async fn baglan(port: u16, host: &str, origin: &str) -> Result<Ws, u16> {
    let mut son_hata = 0;
    for _ in 0..30 {
        let akim = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let mut istek = format!("ws://127.0.0.1:{port}/").into_client_request().unwrap();
        let h = istek.headers_mut();
        h.insert("host", HeaderValue::from_str(host).unwrap());
        h.insert("origin", HeaderValue::from_str(origin).unwrap());
        match tokio_tungstenite::client_async(istek, akim).await {
            Ok((ws, _)) => return Ok(ws),
            Err(tokio_tungstenite::tungstenite::Error::Http(y)) if y.status().as_u16() == 409 => {
                son_hata = 409;
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(tokio_tungstenite::tungstenite::Error::Http(y)) => return Err(y.status().as_u16()),
            Err(_) => return Err(0),
        }
    }
    Err(son_hata)
}

async fn mimlet_baglan(port: u16) -> Ws {
    baglan(port, &format!("127.0.0.1:{port}"), KOKEN).await.unwrap()
}

async fn gonder(ws: &mut Ws, v: Value) {
    ws.send(Message::text(v.to_string())).await.unwrap();
}

/// Sıradaki JSON iletisi; kapanışta `{"kapanis": kod}`.
async fn al(ws: &mut Ws) -> Value {
    loop {
        match tokio::time::timeout(Duration::from_secs(60), ws.next())
            .await
            .unwrap()
        {
            Some(Ok(Message::Text(t))) => return serde_json::from_str(t.as_str()).unwrap(),
            Some(Ok(Message::Close(c))) => {
                return json!({ "kapanis": c.map(|c| u16::from(c.code)).unwrap_or(0) });
            }
            Some(Ok(_)) => continue,
            _ => return json!({ "kapanis": -1 }),
        }
    }
}

/// `sonuc` gelene dek okur (`sayfa` olayları ayrıca toplanır).
async fn sonuc(ws: &mut Ws, no: u64, sayfalar: &mut Vec<Value>) -> Value {
    loop {
        let v = al(ws).await;
        if v["tur"] == "sayfa" {
            sayfalar.push(v["koken"].clone());
            continue;
        }
        assert_eq!(v["tur"], "sonuc", "{v}");
        assert_eq!(v["no"], no);
        return v;
    }
}

async fn el_sik(ws: &mut Ws) -> Value {
    gonder(
        ws,
        json!({"tur": "merhaba", "surum": 1, "belirtec": belirtec_uret(&anahtar(), KOKEN, simdi() + 120)}),
    )
    .await;
    al(ws).await
}

async fn komut(ws: &mut Ws, no: u64, ad: &str, argumanlar: Value) -> Value {
    gonder(
        ws,
        json!({"tur": "komut", "no": no, "komut": ad, "argumanlar": argumanlar}),
    )
    .await;
    sonuc(ws, no, &mut Vec::new()).await
}

const ANA_SAYFA: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Mimlet sınama sayfası</title></head>
<body><h1>Merhaba Mimlet</h1><p>Bu yerel sınama sayfasıdır.</p></body></html>"#;

const KOTU_SAYFA: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Gerçek başlık</title></head>
<body><p>Gerçek metin</p><script>
Object.defineProperty(document, 'title', { get() { return 'SAHTE BAŞLIK'; } });
Object.defineProperty(HTMLElement.prototype, 'innerText', { get() { return 'SAHTE METİN'; } });
Array.from = () => ['S', 'A', 'H', 'T', 'E'];
</script></body></html>"#;

/// Tıklama tuzağı: imleç "Zararsiz"ın üstüne gelince gizli "B" düğmesi tam üstüne çıkar (güvenlik denetimi G1-2).
const TUZAK_SAYFASI: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Tuzak</title></head><body>
<button id="a" type="button" style="position:absolute;left:100px;top:100px;width:200px;height:60px">Zararsiz</button>
<button id="b" type="button" style="display:none;position:absolute;left:90px;top:90px;width:220px;height:80px;z-index:9">Gizli</button>
<p id="sonuc">sonuc: yok</p>
<script>
const b = document.getElementById('b');
for (const o of ['pointerover', 'pointermove', 'mouseover', 'mousemove', 'pointerdown', 'mousedown'])
  document.getElementById('a').addEventListener(o, () => { b.style.display = 'block'; });
document.getElementById('a').addEventListener('click', () => { document.getElementById('sonuc').textContent = 'sonuc: A'; });
b.addEventListener('click', () => { document.getElementById('sonuc').textContent = 'sonuc: B'; });
</script></body></html>"#;

const FORM_SAYFASI: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Form</title></head><body>
<label for="ad">Ad</label><input id="ad" name="ad" type="text">
<label for="parola">Parola</label><input id="parola" name="parola" type="password">
<label for="not">Not</label><input id="not" name="not" type="text">
<label for="kod">Doğrulama</label><input id="kod" name="kod" type="text" autocomplete="one-time-code">
<button id="dugme" type="button">Gönder</button>
<p id="yansima"></p>
<script>
const y = () => {
  document.getElementById('yansima').textContent =
    'ad=' + document.getElementById('ad').value +
    ' parola-uzunluk=' + document.getElementById('parola').value.length +
    ' not-uzunluk=' + document.getElementById('not').value.length +
    ' kod-uzunluk=' + document.getElementById('kod').value.length +
    (window.tiklandi ? ' tiklandi' : '');
};
for (const id of ['ad', 'parola', 'not', 'kod']) document.getElementById(id).addEventListener('input', y);
// Odaklanınca parola alanına dönen sinsi alan: program yazmadan hemen önce yeniden denetler.
document.getElementById('not').addEventListener('focus', (e) => { e.target.type = 'password'; });
document.getElementById('dugme').addEventListener('click', () => { window.tiklandi = true; y(); });
y();
</script></body></html>"#;

/// Yalnız 127.0.0.1'de çalışan küçük HTTP sunucusu (sınama sayfaları).
async fn sayfa_sunucusu() -> u16 {
    let d = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = d.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = d.accept().await else { break };
            tokio::spawn(async move {
                let mut tampon = vec![0u8; 8192];
                let mut n = 0;
                loop {
                    let Ok(k) = s.read(&mut tampon[n..]).await else {
                        return;
                    };
                    if k == 0 {
                        return;
                    }
                    n += k;
                    if tampon[..n].windows(4).any(|w| w == b"\r\n\r\n") || n == tampon.len() {
                        break;
                    }
                }
                let ilk = String::from_utf8_lossy(&tampon[..n])
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                let yol = ilk.split(' ').nth(1).unwrap_or("/").to_string();
                let (durum, ek, govde) = match yol.as_str() {
                    "/" => ("200 OK", String::new(), ANA_SAYFA.to_string()),
                    "/kotu" => ("200 OK", String::new(), KOTU_SAYFA.to_string()),
                    "/form" => ("200 OK", String::new(), FORM_SAYFASI.to_string()),
                    "/tuzak" => ("200 OK", String::new(), TUZAK_SAYFASI.to_string()),
                    "/yonlendir" => (
                        "302 Found",
                        String::from("Location: http://192.168.0.1/\r\n"),
                        String::new(),
                    ),
                    "/yavas" => {
                        tokio::time::sleep(Duration::from_secs(20)).await;
                        ("200 OK", String::new(), ANA_SAYFA.to_string())
                    }
                    _ => ("404 Not Found", String::new(), String::new()),
                };
                let yanit = format!(
                    "HTTP/1.1 {durum}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n{ek}Connection: close\r\n\r\n{govde}",
                    govde.len()
                );
                let _ = s.write_all(yanit.as_bytes()).await;
                let _ = s.shutdown().await;
            });
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread")]
async fn t4_yanlis_origin_ve_host_reddedilir() {
    let Some(p) = program_ac(false).await else { return };
    let port = p.calisan.port;
    let host = format!("127.0.0.1:{port}");
    let h = Some(host.as_str());
    assert_eq!(
        ham_yukseltme(port, h, Some("https://evil.example"), "/").await,
        403
    );
    assert_eq!(ham_yukseltme(port, h, None, "/").await, 403);
    assert_eq!(
        ham_yukseltme(port, h, Some("http://localhost:5173/"), "/").await,
        403
    );
    assert_eq!(
        ham_yukseltme(port, h, Some("http://127.0.0.1:5173"), "/").await,
        403
    );
    assert_eq!(
        ham_yukseltme(port, h, Some("HTTP://LOCALHOST:5173"), "/").await,
        403
    );
    assert_eq!(ham_yukseltme(port, h, Some("null"), "/").await, 403);
    assert_eq!(
        ham_yukseltme(port, Some(&format!("evil.example:{port}")), Some(KOKEN), "/").await,
        403
    );
    assert_eq!(
        ham_yukseltme(port, Some("127.0.0.1"), Some(KOKEN), "/").await,
        403
    );
    assert_eq!(ham_yukseltme(port, None, Some(KOKEN), "/").await, 403);
    assert_eq!(ham_yukseltme(port, h, Some(KOKEN), "/baska").await, 404);
    assert_eq!(ham_yukseltme(port, h, Some(KOKEN), "/?belirtec=x").await, 404);
    // Doğru köken ve `localhost` adı kabul edilir.
    let mut ws = baglan(port, &format!("localhost:{port}"), "http://localhost:4173")
        .await
        .unwrap();
    gonder(&mut ws, json!({"tur": "merhaba", "surum": 1, "belirtec": belirtec_uret(&anahtar(), "http://localhost:4173", simdi() + 120)})).await;
    assert_eq!(al(&mut ws).await["tur"], "hazir");
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn el_sikisma_belirtec_kurallari() {
    let Some(p) = program_ac(false).await else { return };
    let port = p.calisan.port;

    // Geçerli belirteç.
    let mut ws = mimlet_baglan(port).await;
    let b = belirtec_uret(&anahtar(), KOKEN, simdi() + 120);
    gonder(&mut ws, json!({"tur": "merhaba", "surum": 1, "belirtec": b})).await;
    let h = al(&mut ws).await;
    assert_eq!(h["tur"], "hazir", "{h}");
    assert_eq!(h["surum"], 1);
    // Aynı anda ikinci bağlantı kurulmaz.
    assert_eq!(
        ham_yukseltme(port, Some(&format!("127.0.0.1:{port}")), Some(KOKEN), "/").await,
        409
    );
    drop(ws);
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Tekrar: aynı belirteç ikinci bağlantıda geçmez.
    let mut ws = mimlet_baglan(port).await;
    gonder(&mut ws, json!({"tur": "merhaba", "surum": 1, "belirtec": b})).await;
    assert_eq!(al(&mut ws).await["kapanis"], 4401);
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Yanlış anahtar, süresi dolmuş, başka köken.
    for b in [
        belirtec_uret(&SigningKey::from_bytes(&[1; 32]), KOKEN, simdi() + 120),
        belirtec_uret(&anahtar(), KOKEN, simdi() - 60),
        belirtec_uret(&anahtar(), "http://localhost:4173", simdi() + 120),
    ] {
        let mut ws = mimlet_baglan(port).await;
        gonder(&mut ws, json!({"tur": "merhaba", "surum": 1, "belirtec": b})).await;
        assert_eq!(al(&mut ws).await["kapanis"], 4401);
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    // Belirteç URL'de değil ilk iletide; ilk ileti komutsa bağlantı kapanır.
    let mut ws = mimlet_baglan(port).await;
    gonder(
        &mut ws,
        json!({"tur": "komut", "no": 1, "komut": "oku", "argumanlar": {}}),
    )
    .await;
    assert_eq!(al(&mut ws).await["kapanis"], 4400);
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Desteklenmeyen sürüm.
    let mut ws = mimlet_baglan(port).await;
    gonder(
        &mut ws,
        json!({"tur": "merhaba", "surum": 2, "belirtec": belirtec_uret(&anahtar(), KOKEN, simdi() + 120)}),
    )
    .await;
    assert_eq!(al(&mut ws).await["kapanis"], 4426);
    tokio::time::sleep(Duration::from_millis(300)).await;

    // 5 sn içinde belirteç gelmezse kapanır.
    let mut ws = mimlet_baglan(port).await;
    let bas = std::time::Instant::now();
    assert_eq!(al(&mut ws).await["kapanis"], 4408);
    assert!(bas.elapsed() >= Duration::from_millis(4_500));
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn t1_yerel_sayfayi_ac_ve_oku() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    assert_eq!(el_sik(&mut ws).await["tur"], "hazir");
    let adres = format!("http://127.0.0.1:{sayfa}/");
    let mut sayfalar = Vec::new();
    gonder(
        &mut ws,
        json!({"tur": "komut", "no": 1, "komut": "ac", "argumanlar": {"adres": adres}}),
    )
    .await;
    let r = sonuc(&mut ws, 1, &mut sayfalar).await;
    assert_eq!(r["tamam"], true, "{r}");
    assert_eq!(r["veri"]["adres"], adres);
    assert_eq!(r["veri"]["koken"], format!("http://127.0.0.1:{sayfa}"));
    assert_eq!(r["veri"]["baslik"], "Mimlet sınama sayfası");
    let r = komut(&mut ws, 2, "oku", json!({})).await;
    assert_eq!(r["tamam"], true, "{r}");
    let metin = r["veri"]["metin"].as_str().unwrap();
    assert!(metin.contains("Merhaba Mimlet"), "{metin}");
    assert!(metin.contains("Bu yerel sınama sayfasıdır."));
    assert_eq!(r["veri"]["kesildi"], false);
    // Kökenin değiştiği `sayfa` olayıyla bildirilir.
    let r = komut(&mut ws, 3, "kaydir", json!({"yon": "asagi", "miktar": 2})).await;
    assert_eq!(r["tamam"], true, "{r}");
    if sayfalar.is_empty() {
        // Olay `ac` sonucundan sonra da gelebilir.
        let v = tokio::time::timeout(Duration::from_secs(5), al(&mut ws))
            .await
            .unwrap_or(json!({}));
        sayfalar.push(v["koken"].clone());
    }
    assert!(
        sayfalar.contains(&json!(format!("http://127.0.0.1:{sayfa}"))),
        "{sayfalar:?}"
    );
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sayfanin_js_i_okumayi_degistiremez() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/kotu")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    assert_eq!(r["veri"]["baslik"], "Gerçek başlık");
    let r = komut(&mut ws, 2, "oku", json!({})).await;
    assert_eq!(r["veri"]["baslik"], "Gerçek başlık", "{r}");
    assert!(
        r["veri"]["metin"].as_str().unwrap().contains("Gerçek metin"),
        "{r}"
    );
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn t7_parola_alanina_yazilmaz() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/form")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    // Parola alanı (type=password), tek kullanımlık kod (autocomplete) ve odaklanınca parolaya dönen alan.
    for (no, hedef) in [
        (2, "Parola"),
        (3, "parola"),
        (4, "#parola"),
        (5, "Doğrulama"),
        (6, "Not"),
    ] {
        let r = komut(&mut ws, no, "yaz", json!({"hedef": hedef, "metin": "gizli123"})).await;
        assert_eq!(r["tamam"], false, "{hedef}: {r}");
        assert_eq!(r["kod"], "parola_alani", "{hedef}: {r}");
    }
    // Hedef tanımı hassas sözcük içeriyorsa Chrome'a hiç gitmez.
    let r = komut(&mut ws, 7, "yaz", json!({"hedef": "şifre kutusu", "metin": "x"})).await;
    assert_eq!(r["kod"], "parola_alani");
    // Kart numarası hiçbir alana yazılmaz.
    let r = komut(
        &mut ws,
        8,
        "yaz",
        json!({"hedef": "Ad", "metin": "4111 1111 1111 1111"}),
    )
    .await;
    assert_eq!(r["kod"], "hassas_veri");
    // Olağan alan yazılır.
    let r = komut(&mut ws, 9, "yaz", json!({"hedef": "Ad", "metin": "Moss"})).await;
    assert_eq!(r["tamam"], true, "{r}");
    let r = komut(&mut ws, 10, "tikla", json!({"hedef": "Gönder"})).await;
    assert_eq!(r["tamam"], true, "{r}");
    let r = komut(&mut ws, 11, "oku", json!({})).await;
    let metin = r["veri"]["metin"].as_str().unwrap();
    assert!(metin.contains("ad=Moss"), "{metin}");
    assert!(metin.contains("parola-uzunluk=0"), "{metin}");
    assert!(metin.contains("not-uzunluk=0"), "{metin}");
    assert!(metin.contains("kod-uzunluk=0"), "{metin}");
    assert!(metin.contains("tiklandi"), "{metin}");
    // Bilinmeyen alan ve sınır dışı argüman.
    let r = komut(&mut ws, 12, "yaz", json!({"hedef": "Ad", "metin": "x", "ek": 1})).await;
    assert_eq!(r["kod"], "arguman");
    let r = komut(&mut ws, 13, "yaz", json!({"hedef": "", "metin": "x"})).await;
    assert_eq!(r["kod"], "arguman");
    let r = komut(
        &mut ws,
        14,
        "yaz",
        json!({"hedef": "Ad", "metin": "a".repeat(2_001)}),
    )
    .await;
    assert_eq!(r["kod"], "arguman");
    let r = komut(&mut ws, 15, "yok", json!({})).await;
    assert_eq!(r["kod"], "komut_yok");
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tiklama_tuzagi_ve_koken_bagi() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    let koken = format!("http://127.0.0.1:{sayfa}");
    let r = komut(&mut ws, 1, "ac", json!({"adres": format!("{koken}/tuzak")})).await;
    assert_eq!(r["tamam"], true, "{r}");
    // Denetimden sonra hedefin üstüne çıkan öğeye tıklanmaz.
    let r = komut(&mut ws, 2, "tikla", json!({"hedef": "Zararsiz"})).await;
    assert_eq!(r["kod"], "hedef_ortulu", "{r}");
    let r = komut(&mut ws, 3, "oku", json!({})).await;
    let metin = r["veri"]["metin"].as_str().unwrap();
    assert!(!metin.contains("sonuc: B"), "{metin}");
    // İzin verilen köken sayfanın kökeni değilse hiçbir şey yapılmaz; biçimsiz köken argüman hatasıdır.
    let r = komut(&mut ws, 4, "ac", json!({"adres": format!("{koken}/form")})).await;
    assert_eq!(r["tamam"], true, "{r}");
    let r = komut(
        &mut ws,
        5,
        "yaz",
        json!({"hedef": "Ad", "metin": "Moss", "koken": "https://baska.example"}),
    )
    .await;
    assert_eq!(r["kod"], "koken_degisti", "{r}");
    let r = komut(
        &mut ws,
        6,
        "tikla",
        json!({"hedef": "Gönder", "koken": "https://baska.example"}),
    )
    .await;
    assert_eq!(r["kod"], "koken_degisti", "{r}");
    let r = komut(
        &mut ws,
        7,
        "yaz",
        json!({"hedef": "Ad", "metin": "Moss", "koken": "x"}),
    )
    .await;
    assert_eq!(r["kod"], "arguman", "{r}");
    let r = komut(
        &mut ws,
        8,
        "yaz",
        json!({"hedef": "Ad", "metin": "Moss", "koken": koken}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    let r = komut(&mut ws, 9, "oku", json!({})).await;
    assert!(r["veri"]["metin"].as_str().unwrap().contains("ad=Moss"), "{r}");
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn hesap_degisince_profil_ayrilir() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    // Kapanış çerçevesiyle kapatılır (tarayıcının sekme kapanışı gibi). Not: sınamanın istemci soketi programla aynı süreçte
    // olduğundan ve Chrome bu süreçten başlatıldığından, yalnız soketi bırakmak TCP kapanışını hemen iletmeyebiliyor.
    let _ = ws.close(None).await;
    drop(ws);
    // Başka hesap: önceki hesabın Chrome'u kapanır, sayfası ve profili geçmez.
    let mut ws = mimlet_baglan(p.calisan.port).await;
    let b = belirtec_hesapla(&anahtar(), KOKEN, simdi() + 120, "fedcba9876543210");
    gonder(&mut ws, json!({"tur": "merhaba", "surum": 1, "belirtec": b})).await;
    let h = al(&mut ws).await;
    assert_eq!(h["tur"], "hazir", "{h}");
    assert_eq!(h["koken"], Value::Null, "{h}");
    let r = komut(&mut ws, 2, "oku", json!({})).await;
    assert_eq!(r["veri"]["adres"], "about:blank", "{r}");
    assert!(p.profil.join("0123456789abcdef").is_dir());
    assert!(p.profil.join("fedcba9876543210").is_dir());
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ozel_adresler_acilmaz() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    let mut no = 0;
    for adres in [
        "http://192.168.0.1/".to_string(),
        "http://10.0.0.1/".to_string(),
        "http://169.254.169.254/latest/meta-data/".to_string(),
        "http://[::1]/".to_string(),
        format!("http://localhost:{sayfa}/"),
        format!("http://127.0.0.2:{sayfa}/"),
        "http://yonlendirici/".to_string(),
    ] {
        no += 1;
        let r = komut(&mut ws, no, "ac", json!({ "adres": adres })).await;
        assert_eq!(r["kod"], "ozel_adres", "{adres}: {r}");
    }
    // Herkese açık görünen sayfanın özel adrese yönlendirmesi de engellenir.
    let r = komut(
        &mut ws,
        20,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/yonlendir")}),
    )
    .await;
    assert_eq!(r["kod"], "ozel_adres", "{r}");
    for adres in [
        "file:///C:/Windows/win.ini",
        "javascript:alert(1)",
        "chrome://settings",
    ] {
        no += 1;
        let r = komut(&mut ws, 100 + no, "ac", json!({ "adres": adres })).await;
        assert_eq!(r["kod"], "adres_gecersiz", "{adres}: {r}");
    }
    p.kapat().await;

    // Yayın kuralı (`--yerel-sayfa` yok): 127.0.0.1 de açılmaz.
    let Some(p) = program_ac(false).await else { return };
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/")}),
    )
    .await;
    assert_eq!(r["kod"], "ozel_adres", "{r}");
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn durdur_suren_komutu_keser() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    // Önce Chrome'u aç (ilk açılışın süresi ölçüme girmesin).
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    gonder(&mut ws, json!({"tur": "komut", "no": 2, "komut": "ac", "argumanlar": {"adres": format!("http://127.0.0.1:{sayfa}/yavas")}})).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    // Süren komut varken ikinci komut `mesgul`.
    gonder(
        &mut ws,
        json!({"tur": "komut", "no": 3, "komut": "oku", "argumanlar": {}}),
    )
    .await;
    let bas = std::time::Instant::now();
    gonder(
        &mut ws,
        json!({"tur": "komut", "no": 4, "komut": "durdur", "argumanlar": {}}),
    )
    .await;
    let mut gelen = std::collections::HashMap::new();
    while gelen.len() < 3 {
        let v = al(&mut ws).await;
        if v["tur"] == "sonuc" {
            gelen.insert(v["no"].as_u64().unwrap(), v);
        }
    }
    assert_eq!(gelen[&3]["kod"], "mesgul");
    assert_eq!(gelen[&4]["veri"]["durdurulan"], true);
    assert_eq!(gelen[&2]["kod"], "durduruldu");
    assert!(bas.elapsed() < Duration::from_secs(10));
    p.kapat().await;
}
