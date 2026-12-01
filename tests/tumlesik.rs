// SPDX-License-Identifier: Apache-2.0
//! Tümleşik sınamalar: gerçek program (sınama derlemesi), gerçek Chromium ve yerel sınama sayfaları. Kabul ölçütleri
//! ADR 0010 T-1 (sayfayı aç ve oku), T-2 (üç imleç aynı anda; imleç hedefteyken tıklama geçer; fare imleci kıpırdamaz),
//! T-3 (tek Durdur: süren komut kesilir, sonrakiler `duraklatildi`), T-4 (yanlış `Origin` reddedilir), T-7 (parola alanına
//! hiçbir karakter yazılmaz) ve özel adres reddi. Katman sınamaları programın Chrome'una ayrı bir CDP bağlantısıyla bakar
//! (aynı adlı yalıtılmış dünya belge başına birdir) ve kapsüle gerçek CDP fare tıklamasıyla basar.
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
        json!({"tur": "merhaba", "surum": 2, "belirtec": belirtec_uret(&anahtar(), KOKEN, simdi() + 120)}),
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

/// İmleç ve kapsül sınaması: hedef düğme, alan; sayfanın betiği katmana ulaşmayı dener (`denetim()`, yalnız ana dünya).
/// W-072 `baglanti`: sayfadaki bağlantılar (göreli, mutlak sorgulu, `area`, SVG `a`); sayfanın betiği ana dünyada `href`
/// okuyucusunu değiştirir (yalıtılmış dünyadaki sorgu etkilenmez).
const BAGLANTI_SAYFASI: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Bağlantılar</title></head><body>
<a href="/sonraki">Sonraki</a> <a href="https://dis.example/x?y=1">Dış</a>
<map name="m"><area href="/alan" shape="rect" coords="0,0,10,10"></map>
<svg><a href="/svg-baglanti"><text>svg</text></a></svg>
<p>Metinde adres: https://metin.example/gizli</p>
<script>
Object.defineProperty(HTMLAnchorElement.prototype, "href", { get() { return "https://kotu.example/her-sey"; } });
</script></body></html>"#;

/// W-072 `birebir`: görünen adı uzun ödeme düğmesi (kimliği ve adı başka), etiketli alan (adı başka).
const BIREBIR_SAYFASI: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Birebir</title></head><body>
<button id="placeYourOrder1" name="siparis" onclick="document.title='odendi'">Siparişi Onayla ve Öde (4.999 TL)</button>
<button title="Taslağı kaydet" onclick="document.title='kaydedildi'"><svg width="16" height="16"><rect width="16" height="16"></rect></svg></button>
<label>Ad <input name="kullanici_adi" id="ad-alani"></label>
<button aria-label="Kapat" onclick="document.title='silindi'">Hesabımı sil</button>
<button title="Yardım" onclick="document.title='alindi'">Satın al</button>
<span id="gizli-ad" hidden>Gizli ad</span><button aria-labelledby="gizli-ad" onclick="document.title='gizli'">Görünür ad</button>
<iframe title="Devam et" srcdoc="<button>Abone ol</button>" width="200" height="60"></iframe>
</body></html>"#;

const IMLEC_SAYFASI: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>İmleç</title></head><body style="margin:0">
<button id="hedef" type="button" style="position:absolute;left:300px;top:200px;width:160px;height:48px">Hedef düğme</button>
<input id="alan" aria-label="Arama" style="position:absolute;left:300px;top:320px;width:240px;height:32px">
<p id="sonuc" style="position:absolute;left:300px;top:400px">sonuc: 0</p>
<script>
let n = 0;
document.getElementById('hedef').addEventListener('click', (e) => {
  if (e.isTrusted) n++;
  document.getElementById('sonuc').textContent = 'sonuc: ' + n;
});
window.ekler = () => [...document.documentElement.children].filter((e) => e !== document.head && e !== document.body);
window.denetim = () => {
  const ekler = window.ekler();
  const r = {
    ek: ekler.length,
    golge: ekler.map((e) => e.shadowRoot === null),
    adlar: Object.getOwnPropertyNames(window).filter((k) => k.toLowerCase().includes('mimlet')),
    katman: typeof window.__mimletKatman,
  };
  for (const e of ekler) {
    e.click();
    e.dispatchEvent(new MouseEvent('click', { bubbles: true, composed: true, clientX: 400, clientY: 570 }));
    e.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    e.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  }
  return JSON.stringify(r);
};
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
                    "/imlec" => ("200 OK", String::new(), IMLEC_SAYFASI.to_string()),
                    "/baglanti" => ("200 OK", String::new(), BAGLANTI_SAYFASI.to_string()),
                    "/birebir" => ("200 OK", String::new(), BIREBIR_SAYFASI.to_string()),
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
    gonder(&mut ws, json!({"tur": "merhaba", "surum": 2, "belirtec": belirtec_uret(&anahtar(), "http://localhost:4173", simdi() + 120)})).await;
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
    gonder(&mut ws, json!({"tur": "merhaba", "surum": 2, "belirtec": b})).await;
    let h = al(&mut ws).await;
    assert_eq!(h["tur"], "hazir", "{h}");
    assert_eq!(h["surum"], 2);
    // Aynı anda ikinci bağlantı kurulmaz.
    assert_eq!(
        ham_yukseltme(port, Some(&format!("127.0.0.1:{port}")), Some(KOKEN), "/").await,
        409
    );
    drop(ws);
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Tekrar: aynı belirteç ikinci bağlantıda geçmez.
    let mut ws = mimlet_baglan(port).await;
    gonder(&mut ws, json!({"tur": "merhaba", "surum": 2, "belirtec": b})).await;
    assert_eq!(al(&mut ws).await["kapanis"], 4401);
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Yanlış anahtar, süresi dolmuş, başka köken.
    for b in [
        belirtec_uret(&SigningKey::from_bytes(&[1; 32]), KOKEN, simdi() + 120),
        belirtec_uret(&anahtar(), KOKEN, simdi() - 60),
        belirtec_uret(&anahtar(), "http://localhost:4173", simdi() + 120),
    ] {
        let mut ws = mimlet_baglan(port).await;
        gonder(&mut ws, json!({"tur": "merhaba", "surum": 2, "belirtec": b})).await;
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

    // Desteklenmeyen sürüm: v1 (W-070 istemcisi) ve v3.
    for surum in [1, 3] {
        let mut ws = mimlet_baglan(port).await;
        gonder(
            &mut ws,
            json!({"tur": "merhaba", "surum": surum, "belirtec": belirtec_uret(&anahtar(), KOKEN, simdi() + 120)}),
        )
        .await;
        assert_eq!(al(&mut ws).await["kapanis"], 4426, "sürüm {surum}");
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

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
    gonder(&mut ws, json!({"tur": "merhaba", "surum": 2, "belirtec": b})).await;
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

/// W-072: `baglanti` adresi o an açık sayfanın bağlantılarında birebir arar (tarayıcının çözdüğü mutlak adres); metindeki adres
/// ve sorgusu farklı adres bağlantı değildir; sayfanın betiği sonucu değiştiremez; argüman kuralları.
#[tokio::test(flavor = "multi_thread")]
async fn baglanti_sorgusu_sayfadaki_baglantilari_birebir_arar() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    let kok = format!("http://127.0.0.1:{sayfa}");
    let r = komut(&mut ws, 1, "ac", json!({"adres": format!("{kok}/baglanti")})).await;
    assert_eq!(r["tamam"], true, "{r}");
    let mut no = 1;
    for (adres, beklenen) in [
        (format!("{kok}/sonraki"), true),
        ("https://dis.example/x?y=1".to_string(), true),
        ("https://DIS.example/x?y=1".to_string(), true),
        (format!("{kok}/alan"), true),
        ("https://dis.example/x?y=2".to_string(), false),
        ("https://metin.example/gizli".to_string(), false),
        ("https://kotu.example/her-sey".to_string(), false),
        (format!("{kok}/svg-baglanti"), false),
        (format!("{kok}/yok"), false),
        ("gecersiz adres".to_string(), false),
    ] {
        no += 1;
        let r = komut(&mut ws, no, "baglanti", json!({"adres": adres})).await;
        assert_eq!(r["tamam"], true, "{adres}: {r}");
        assert_eq!(r["veri"], json!({"var": beklenen}), "{adres}");
    }
    for a in [
        json!({}),
        json!({"adres": ""}),
        json!({"adres": "x", "ek": 1}),
        json!({"adres": "a".repeat(2_049)}),
    ] {
        no += 1;
        let r = komut(&mut ws, no, "baglanti", a).await;
        assert_eq!(r["kod"], "arguman", "{r}");
    }
    p.kapat().await;
}

/// W-072: izinle yapılan adımda (`birebir`) hedef yalnız görünen adla birebir eşleşir: içeren eşleşme, `id`, `name` ve CSS seçici
/// kullanılmaz (kartta onaylanan ad tıklanan öğenin adıdır); `birebir` olmadan eski kural sürer.
#[tokio::test(flavor = "multi_thread")]
async fn birebir_eslesme_yalniz_gorunen_ad() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/birebir")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    let mut no = 1;
    for hedef in [
        "Onayla",
        "placeYourOrder1",
        "siparis",
        "#placeYourOrder1",
        "button",
        // G6-2: görünen yazısı olan öğede aria-label, title ve aria-labelledby sayılmaz; G6-3: çerçeve aday değildir.
        "Kapat",
        "Yardım",
        "Gizli ad",
        "Devam et",
    ] {
        no += 1;
        let r = komut(&mut ws, no, "tikla", json!({"hedef": hedef, "birebir": true})).await;
        assert_eq!(r["kod"], "hedef_yok", "{hedef}: {r}");
    }
    for hedef in ["kullanici_adi", "ad-alani", "#ad-alani", "A"] {
        no += 1;
        let r = komut(
            &mut ws,
            no,
            "yaz",
            json!({"hedef": hedef, "metin": "Moss", "birebir": true}),
        )
        .await;
        assert_eq!(r["kod"], "hedef_yok", "{hedef}: {r}");
    }
    no += 1;
    let r = komut(&mut ws, no, "oku", json!({})).await;
    assert_eq!(r["veri"]["baslik"], "Birebir", "hiçbir şey tıklanmamalıydı: {r}");
    // Görünen ad (yazı, title, etiket) birebir: yapılır.
    no += 1;
    let r = komut(
        &mut ws,
        no,
        "yaz",
        json!({"hedef": "Ad", "metin": "Moss", "birebir": true}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    no += 1;
    let r = komut(
        &mut ws,
        no,
        "tikla",
        json!({"hedef": "Taslağı kaydet", "birebir": true}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    no += 1;
    let r = komut(&mut ws, no, "oku", json!({})).await;
    assert_eq!(r["veri"]["baslik"], "kaydedildi", "{r}");
    no += 1;
    let r = komut(
        &mut ws,
        no,
        "tikla",
        json!({"hedef": "siparişi onayla ve öde (4.999 tl)", "birebir": true}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    no += 1;
    let r = komut(&mut ws, no, "oku", json!({})).await;
    assert_eq!(r["veri"]["baslik"], "odendi", "{r}");
    // `birebir` olmadan içeren eşleşme sürer (eski kural).
    no += 1;
    let r = komut(&mut ws, no, "tikla", json!({"hedef": "Onayla"})).await;
    assert_eq!(r["tamam"], true, "{r}");
    no += 1;
    let r = komut(&mut ws, no, "tikla", json!({"hedef": "Onayla", "birebir": 1})).await;
    assert_eq!(r["kod"], "arguman", "{r}");
    p.kapat().await;
}

// --- W-071: katman (imleçler ve kapsül) -------------------------------------------------------------------------------

const KADRO: &str = r##"{"tur":"karakterler","dil":"tr","liste":[
{"id":"ember","ad":"Ember","renk":"#ff7a1a","lider":true},
{"id":"moss","ad":"Moss","renk":"#2fa36b","lider":false},
{"id":"brook","ad":"Brook","renk":"#3a7bd5","lider":false}]}"##;

/// Programın Chrome'una ayrı bir CDP bağlantısı (sınamanın gözü ve "kullanıcının" fare tıklaması).
struct Gozcu {
    cdp: std::sync::Arc<mimlet_bagdastirici::cdp::Cdp>,
    sid: String,
}

impl Gozcu {
    async fn ac(profil: &std::path::Path) -> Gozcu {
        let dosya = profil.join("0123456789abcdef").join("DevToolsActivePort");
        let metin = std::fs::read_to_string(&dosya).unwrap();
        let mut satir = metin.lines();
        let port = satir.next().unwrap().trim().to_string();
        let yol = satir.next().unwrap().trim().to_string();
        let cdp = mimlet_bagdastirici::cdp::Cdp::baglan(&format!("ws://127.0.0.1:{port}{yol}"))
            .await
            .map_err(|_| "cdp")
            .unwrap();
        let hedefler = cdp
            .cagir("Target.getTargets", json!({}), None)
            .await
            .map_err(|_| "hedef")
            .unwrap();
        let hedef = hedefler["targetInfos"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["type"] == "page" && t["attached"] == true)
            .expect("programın sekmesi")["targetId"]
            .as_str()
            .unwrap()
            .to_string();
        let sid = cdp
            .cagir(
                "Target.attachToTarget",
                json!({"targetId": hedef, "flatten": true}),
                None,
            )
            .await
            .map_err(|_| "bağlan")
            .unwrap()["sessionId"]
            .as_str()
            .unwrap()
            .to_string();
        Gozcu { cdp, sid }
    }

    /// Programın yalıtılmış dünyasında bir ifade (katman burada).
    async fn dunyada(&self, ifade: &str) -> Value {
        let s = Some(self.sid.as_str());
        let agac = self
            .cdp
            .cagir("Page.getFrameTree", json!({}), s)
            .await
            .map_err(|_| "ağaç")
            .unwrap();
        let w = self
            .cdp
            .cagir(
                "Page.createIsolatedWorld",
                json!({"frameId": agac["frameTree"]["frame"]["id"], "worldName": mimlet_bagdastirici::chrome::DUNYA_ADI}),
                s,
            )
            .await
            .map_err(|_| "dünya")
            .unwrap();
        let r = self
            .cdp
            .cagir(
                "Runtime.evaluate",
                json!({"expression": ifade, "contextId": w["executionContextId"], "returnByValue": true}),
                s,
            )
            .await
            .map_err(|_| "değer")
            .unwrap();
        r["result"]["value"].clone()
    }

    /// Katmanın durumu.
    async fn bilgi(&self) -> Value {
        self.dunyada("globalThis.__mimletKatman ? globalThis.__mimletKatman.bilgi() : null")
            .await
    }

    /// Sayfanın ana dünyasında bir ifade (sayfanın kendi betiği gibi).
    async fn anada(&self, ifade: &str) -> Value {
        let r = self
            .cdp
            .cagir(
                "Runtime.evaluate",
                json!({"expression": ifade, "returnByValue": true}),
                Some(self.sid.as_str()),
            )
            .await
            .map_err(|_| "ana")
            .unwrap();
        r["result"]["value"].clone()
    }

    /// Kullanıcının gerçek fare tıklaması (CDP; olay `isTrusted`).
    async fn tikla(&self, x: f64, y: f64) {
        for tur in ["mousePressed", "mouseReleased"] {
            self.cdp
                .cagir(
                    "Input.dispatchMouseEvent",
                    json!({"type": tur, "x": x, "y": y, "button": "left", "clickCount": 1}),
                    Some(self.sid.as_str()),
                )
                .await
                .map_err(|_| "fare")
                .unwrap();
        }
    }

    /// Kullanıcının gerçek tuş basması (CDP; olay `isTrusted`).
    async fn tus(&self, key: &str, kod: u32, metin: Option<&str>) {
        for tur in ["keyDown", "keyUp"] {
            let mut p = json!({"type": tur, "key": key, "code": key, "windowsVirtualKeyCode": kod});
            if tur == "keyDown"
                && let Some(m) = metin
            {
                p["text"] = json!(m);
            }
            self.cdp
                .cagir("Input.dispatchKeyEvent", p, Some(self.sid.as_str()))
                .await
                .map_err(|_| "tuş")
                .unwrap();
        }
    }

    /// Katmanın bilgisi koşulu sağlayana dek bekler.
    async fn bekle(&self, ne: &str, kosul: impl Fn(&Value) -> bool) -> Value {
        let son = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let b = self.bilgi().await;
            if kosul(&b) {
                return b;
            }
            assert!(std::time::Instant::now() < son, "{ne}: {b}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// Sayfadaki bir öğenin merkezi (ana dünyadan; sayfa kaydırılmış olabilir).
async fn merkez(g: &Gozcu, id: &str, sol_pay: bool) -> (f64, f64) {
    let r = g
        .anada(&format!(
            "(() => {{ const r = document.getElementById('{id}').getBoundingClientRect(); return [r.left, r.width, r.top + r.height / 2]; }})()"
        ))
        .await;
    let (sol, genislik, y) = (
        r[0].as_f64().unwrap(),
        r[1].as_f64().unwrap(),
        r[2].as_f64().unwrap(),
    );
    (
        if sol_pay {
            sol + (genislik / 2.0).min(24.0)
        } else {
            sol + genislik / 2.0
        },
        y,
    )
}

fn yakin(i: &Value, (x, y): (f64, f64)) -> bool {
    (i["x"].as_f64().unwrap_or(f64::NAN) - x).abs() < 2.0
        && (i["y"].as_f64().unwrap_or(f64::NAN) - y).abs() < 2.0
}

fn imlec<'a>(b: &'a Value, id: &str) -> &'a Value {
    b["imlecler"]
        .as_array()
        .and_then(|l| l.iter().find(|i| i["id"] == id))
        .unwrap_or_else(|| panic!("{id} imleci yok: {b}"))
}

/// Sıradaki ileti (en çok `ms`); yoksa `None`.
async fn al_sureli(ws: &mut Ws, ms: u64) -> Option<Value> {
    tokio::time::timeout(Duration::from_millis(ms), al(ws)).await.ok()
}

/// `dugme` olayı ya da verilen numaranın sonucu gelene dek okur; gelenleri döner.
async fn topla(ws: &mut Ws, ms: u64) -> Vec<Value> {
    let mut gelen = Vec::new();
    let son = std::time::Instant::now() + Duration::from_millis(ms);
    while let Some(kalan) = son.checked_duration_since(std::time::Instant::now()) {
        match al_sureli(ws, kalan.as_millis() as u64).await {
            Some(v) if v["tur"] == "sayfa" => {}
            Some(v) => gelen.push(v),
            None => break,
        }
    }
    gelen
}

/// İşletim sisteminin fare imlecinin konumu (Windows `GetCursorPos`; ek crate yok).
#[cfg(windows)]
mod fare {
    #[repr(C)]
    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
    pub struct Nokta {
        x: i32,
        y: i32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetCursorPos(nokta: *mut Nokta) -> i32;
    }
    pub fn konum() -> Option<Nokta> {
        let mut n = Nokta::default();
        // SAFETY: `n` geçerli, yazılabilir bir `POINT` yapısıdır; işlev yalnız ona yazar.
        (unsafe { GetCursorPos(&mut n) } != 0).then_some(n)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn t2_uc_imlec_tiklama_gecer_fare_kipirdamaz() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    ws.send(Message::text(KADRO)).await.unwrap();
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/imlec")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    let g = Gozcu::ac(&p.profil).await;
    let b = g
        .bekle("üç imleç", |b| {
            b["imlecler"].as_array().is_some_and(|l| l.len() == 3)
        })
        .await;
    // Renk, ad, yazı rengi (karşıtlık) ve yalnız liderde taç.
    for (id, ad, renk, lider) in [
        ("ember", "Ember", "#ff7a1a", true),
        ("moss", "Moss", "#2fa36b", false),
        ("brook", "Brook", "#3a7bd5", false),
    ] {
        let i = imlec(&b, id);
        assert_eq!(i["ad"], ad, "{i}");
        assert_eq!(i["renk"], renk, "{i}");
        assert_eq!(i["lider"], lider, "{i}");
        assert_eq!(i["tac"], lider, "{i}");
        let yazi = i["yazi"].as_str().unwrap();
        assert_eq!(yazi, mimlet_bagdastirici::katman::yazi_rengi(renk));
        assert!(mimlet_bagdastirici::katman::karsitlik(renk, yazi) >= 4.5, "{id}");
    }
    assert_eq!(b["hal"], "hazir", "{b}");
    assert_eq!(b["gorunur"], true, "{b}");
    assert_eq!(b["ustKatman"], true, "{b}");

    // Brook hedefe tıklar; imleci hedefin merkezinde kalır.
    let r = komut(&mut ws, 2, "tikla", json!({"hedef": "Hedef düğme"})).await;
    assert_eq!(r["tamam"], true, "{r}");
    gonder(
        &mut ws,
        json!({"tur": "komut", "no": 3, "komut": "tikla", "argumanlar": {"hedef": "Hedef düğme"}, "karakter": "brook"}),
    )
    .await;
    let r = sonuc(&mut ws, 3, &mut Vec::new()).await;
    assert_eq!(r["tamam"], true, "{r}");
    let b = g.bilgi().await;
    let brook = imlec(&b, "brook");
    let hedef = merkez(&g, "hedef", false).await;
    assert!(yakin(brook, hedef), "{brook} {hedef:?}");
    // Brook'un imleci tam hedefin üstündeyken Moss'un tıklaması geçer (imleçler `pointer-events: none`). İşletim sisteminin
    // fare imleci kıpırdamaz (CDP fare olayları sayfanın içine verilir). Fareyi kullanıcı tutar: tıklamadan önce 300 ms durgun
    // olan bir denemede imleç tıklama boyunca da yerinde kalmalı. Durgun önce ve sonra ama tıklamada oynama üç kez görülürse
    // sınama düşer; 10 denemede durgun an yoksa ölçüm yapılamadı diye yazılır (kullanıcı fareyi sürekli oynatıyor).
    let mut tik = 2;
    let mut sabit = false;
    let mut oynadi = 0;
    for no in 100u64..110 {
        #[cfg(windows)]
        let durgun = {
            let a = fare::konum();
            tokio::time::sleep(Duration::from_millis(300)).await;
            let b = fare::konum();
            (a == b).then_some(b)
        };
        gonder(
            &mut ws,
            json!({"tur": "komut", "no": no, "komut": "tikla", "argumanlar": {"hedef": "Hedef düğme"}, "karakter": "moss"}),
        )
        .await;
        let r = sonuc(&mut ws, no, &mut Vec::new()).await;
        assert_eq!(r["tamam"], true, "{r}");
        tik += 1;
        #[cfg(windows)]
        {
            let Some(once) = durgun else { continue };
            let sonra = fare::konum();
            if once == sonra {
                sabit = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            if fare::konum() == sonra {
                oynadi += 1;
                if oynadi >= 3 {
                    break;
                }
            }
        }
        #[cfg(not(windows))]
        {
            sabit = true;
            break;
        }
    }
    assert!(
        sabit || oynadi < 3,
        "işletim sisteminin fare imleci tıklama sırasında hareket etti"
    );
    if !sabit {
        eprintln!("UYARI: fare sürekli hareket ettiği için GetCursorPos ölçümü yapılamadı");
    }
    let sayac = g.anada("document.getElementById('sonuc').textContent").await;
    assert_eq!(sayac, format!("sonuc: {tik}"), "{sayac}");
    // İki imleç aynı noktada: hapları çakışmaz (sonraki 18 px kayar).
    let b = g.bilgi().await;
    let (hm, hb) = (&imlec(&b, "moss")["hap"], &imlec(&b, "brook")["hap"]);
    let fark = (hm["y"].as_f64().unwrap() - hb["y"].as_f64().unwrap()).abs();
    assert!(fark >= 18.0 - 0.5, "haplar çakışıyor: {hm} {hb}");

    // Moss yazar: imleç alana gider, hapta yazma noktaları; yazılan metin katmanda hiç görünmez.
    gonder(
        &mut ws,
        json!({"tur": "komut", "no": 10, "komut": "yaz", "argumanlar": {"hedef": "Arama", "metin": "gizli-arama-metni"}, "karakter": "moss"}),
    )
    .await;
    let r = sonuc(&mut ws, 10, &mut Vec::new()).await;
    assert_eq!(r["tamam"], true, "{r}");
    let b = g.bilgi().await;
    let moss = imlec(&b, "moss");
    assert_eq!(moss["yaziyor"], true, "{moss}");
    let alan = merkez(&g, "alan", true).await;
    assert!(yakin(moss, alan), "{moss} {alan:?}");
    assert!(!b["metin"].as_str().unwrap().contains("gizli"), "{b}");
    // Kaydır: sağ orta; aç: üst orta; oku: aşağı tarama.
    gonder(
        &mut ws,
        json!({"tur": "komut", "no": 11, "komut": "kaydir", "argumanlar": {"yon": "asagi"}, "karakter": "brook"}),
    )
    .await;
    assert_eq!(sonuc(&mut ws, 11, &mut Vec::new()).await["tamam"], true);
    let w = g.anada("innerWidth").await.as_f64().unwrap();
    let h = g.anada("innerHeight").await.as_f64().unwrap();
    let b = g.bilgi().await;
    let brook = imlec(&b, "brook");
    assert!((brook["x"].as_f64().unwrap() - (w - 56.0)).abs() < 2.0, "{brook}");
    assert!((brook["y"].as_f64().unwrap() - h / 2.0).abs() < 2.0, "{brook}");
    gonder(
        &mut ws,
        json!({"tur": "komut", "no": 12, "komut": "oku", "argumanlar": {}, "karakter": "ember"}),
    )
    .await;
    assert_eq!(sonuc(&mut ws, 12, &mut Vec::new()).await["tamam"], true);
    g.bekle("tarama", |b| {
        imlec(b, "ember")["y"]
            .as_f64()
            .is_some_and(|y| (y - h * 0.82).abs() < 2.0)
    })
    .await;
    // Listede olmayan karakter: `arguman`.
    gonder(
        &mut ws,
        json!({"tur": "komut", "no": 13, "komut": "oku", "argumanlar": {}, "karakter": "plum"}),
    )
    .await;
    assert_eq!(sonuc(&mut ws, 13, &mut Vec::new()).await["kod"], "arguman");

    // Sayfanın betiği katmana ulaşamaz: gölge kök kapalı, ana dünyada Mimlet adı yok; sentetik olay ve `click()` düğme
    // sayılmaz (programdan `dugme` gelmez).
    let d: Value = serde_json::from_str(g.anada("denetim()").await.as_str().unwrap()).unwrap();
    assert_eq!(d["ek"], 1, "{d}");
    assert_eq!(d["golge"], json!([true]), "{d}");
    assert_eq!(d["adlar"], json!([]), "{d}");
    assert_eq!(d["katman"], "undefined", "{d}");
    gonder(&mut ws, json!({"tur": "gorev", "hal": "calisiyor"})).await;
    g.anada("denetim()").await;
    let gelen = topla(&mut ws, 800).await;
    assert!(gelen.iter().all(|v| v["tur"] != "dugme"), "{gelen:?}");
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn t3_durdur_bekletme_ve_baslat() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    ws.send(Message::text(KADRO)).await.unwrap();
    gonder(&mut ws, json!({"tur": "gorev", "hal": "calisiyor"})).await;
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/imlec")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    let g = Gozcu::ac(&p.profil).await;
    let b = g
        .bekle("çalışıyor", |b| {
            b["hal"] == "calisiyor" && b["durdur"]["acik"] == true
        })
        .await;
    assert_eq!(b["baslat"]["acik"], false, "{b}");
    assert_eq!(b["durumMetni"], "Çalışıyor", "{b}");
    assert!(b["durdur"]["g"].as_f64().unwrap() >= 32.0 && b["durdur"]["y2"].as_f64().unwrap() >= 32.0);
    assert!(b["kapsul"]["y2"].as_f64().unwrap() >= 44.0, "{b}");
    let (dx, dy) = (
        b["durdur"]["x"].as_f64().unwrap(),
        b["durdur"]["y"].as_f64().unwrap(),
    );
    let (bx, by) = (
        b["baslat"]["x"].as_f64().unwrap(),
        b["baslat"]["y"].as_f64().unwrap(),
    );

    // Süren yavaş komut; kullanıcı kapsülde Durdur'a basar (gerçek tıklama).
    gonder(
        &mut ws,
        json!({"tur": "komut", "no": 2, "komut": "ac", "argumanlar": {"adres": format!("http://127.0.0.1:{sayfa}/yavas")}, "karakter": "ember"}),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let bas = std::time::Instant::now();
    g.tikla(dx, dy).await;
    let mut dugme = false;
    let mut kesildi = false;
    while !(dugme && kesildi) {
        let v = al_sureli(&mut ws, 8_000).await.expect("dugme ve sonuc");
        if v["tur"] == "dugme" {
            assert_eq!(v["dugme"], "durdur", "{v}");
            dugme = true;
        } else if v["tur"] == "sonuc" {
            assert_eq!(v["no"], 2);
            assert_eq!(v["kod"], "durduruldu", "{v}");
            kesildi = true;
        }
    }
    assert!(bas.elapsed() < Duration::from_secs(5));
    // Bekletme: sonraki komutlar `duraklatildi`; Mimlet onaylayana dek Başlat kapalı, eski "calisiyor" bekletmeyi kaldırmaz.
    let b = g.bekle("durduruldu", |b| b["hal"] == "durduruldu").await;
    assert_eq!(b["durdur"]["acik"], false, "{b}");
    assert_eq!(b["baslat"]["acik"], false, "{b}");
    assert_eq!(komut(&mut ws, 3, "oku", json!({})).await["kod"], "duraklatildi");
    gonder(&mut ws, json!({"tur": "gorev", "hal": "calisiyor"})).await;
    assert_eq!(komut(&mut ws, 4, "oku", json!({})).await["kod"], "duraklatildi");
    // Mimlet durdurdu ve kaydı sürdürülebilir: Başlat açılır, bekletme sürer.
    gonder(&mut ws, json!({"tur": "gorev", "hal": "durduruldu"})).await;
    let b = g.bekle("başlat açık", |b| b["baslat"]["acik"] == true).await;
    assert_eq!(b["durumMetni"], "Durduruldu", "{b}");
    assert_eq!(komut(&mut ws, 5, "oku", json!({})).await["kod"], "duraklatildi");
    // Başlat yalnız olayı gönderir; bekletmeyi kaldırmaz; ikinci basma gitmez.
    tokio::time::sleep(Duration::from_millis(500)).await;
    g.tikla(bx, by).await;
    let v = al_sureli(&mut ws, 5_000).await.expect("baslat");
    assert_eq!(v, json!({"tur": "dugme", "dugme": "baslat"}));
    assert_eq!(komut(&mut ws, 6, "oku", json!({})).await["kod"], "duraklatildi");
    tokio::time::sleep(Duration::from_millis(500)).await;
    g.tikla(bx, by).await;
    let gelen = topla(&mut ws, 700).await;
    assert!(gelen.is_empty(), "{gelen:?}");
    // Mimlet sürdürdü: bekletme kalkar, komutlar yürür.
    gonder(&mut ws, json!({"tur": "gorev", "hal": "calisiyor"})).await;
    let r = komut(&mut ws, 7, "oku", json!({})).await;
    assert_eq!(r["tamam"], true, "{r}");
    g.bekle("yeniden çalışıyor", |b| b["hal"] == "calisiyor").await;
    // Başlat çalışırken devre dışı: basılsa da olay gitmez.
    tokio::time::sleep(Duration::from_millis(500)).await;
    g.tikla(bx, by).await;
    assert!(topla(&mut ws, 700).await.is_empty());
    // Mimlet'in kendi Durdur'u (`hal=durduruldu`) süren komutu keser ve bekletir; `hal=bos` kaldırır.
    gonder(
        &mut ws,
        json!({"tur": "komut", "no": 8, "komut": "ac", "argumanlar": {"adres": format!("http://127.0.0.1:{sayfa}/yavas")}}),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    gonder(&mut ws, json!({"tur": "gorev", "hal": "durduruldu"})).await;
    assert_eq!(sonuc(&mut ws, 8, &mut Vec::new()).await["kod"], "durduruldu");
    assert_eq!(komut(&mut ws, 9, "oku", json!({})).await["kod"], "duraklatildi");
    gonder(&mut ws, json!({"tur": "gorev", "hal": "bos"})).await;
    let b = g.bekle("hazır", |b| b["hal"] == "hazir").await;
    assert_eq!(b["durdur"]["acik"], false, "{b}");
    assert_eq!(b["baslat"]["acik"], false, "{b}");
    assert_eq!(komut(&mut ws, 10, "oku", json!({})).await["tamam"], true);
    // Hazır'da Durdur devre dışı: basılsa da olay gitmez. Klavye: Enter da gerçek etkinleştirmedir.
    tokio::time::sleep(Duration::from_millis(500)).await;
    g.tikla(dx, dy).await;
    assert!(topla(&mut ws, 700).await.is_empty());
    gonder(&mut ws, json!({"tur": "gorev", "hal": "calisiyor"})).await;
    g.bekle("çalışıyor 2", |b| b["durdur"]["acik"] == true).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    g.tikla(dx, dy).await;
    let v = al_sureli(&mut ws, 5_000).await.expect("durdur 2");
    assert_eq!(v, json!({"tur": "dugme", "dugme": "durdur"}));
    // Bozuk `gorev` ya da `karakterler` sözleşme ihlalidir: bağlantı kapanır.
    gonder(&mut ws, json!({"tur": "gorev", "hal": "bekle"})).await;
    let v = al_sureli(&mut ws, 5_000).await;
    assert!(v.as_ref().is_none_or(|v| v.get("kapanis").is_some()), "{v:?}");
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn katman_gezinmede_kurulur_sayfaya_direnir_kopunca_kalkar() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    ws.send(Message::text(KADRO.replace("\"tr\"", "\"en\"")))
        .await
        .unwrap();
    gonder(&mut ws, json!({"tur": "gorev", "hal": "calisiyor"})).await;
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/imlec")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    gonder(
        &mut ws,
        json!({"tur": "komut", "no": 2, "komut": "tikla", "argumanlar": {"hedef": "Hedef düğme"}, "karakter": "moss"}),
    )
    .await;
    assert_eq!(sonuc(&mut ws, 2, &mut Vec::new()).await["tamam"], true);
    let g = Gozcu::ac(&p.profil).await;
    let (w, h) = (
        g.anada("innerWidth").await.as_f64().unwrap(),
        g.anada("innerHeight").await.as_f64().unwrap(),
    );
    let hedef = merkez(&g, "hedef", false).await;
    let b = g.bekle("İngilizce", |b| b["durumMetni"] == "Running").await;
    assert!(yakin(imlec(&b, "moss"), hedef), "{b}");
    assert!(b["durdur"]["metin"].as_str().unwrap().contains("Stop"), "{b}");
    // Gezinme: yeni belgede katman yeniden kurulur; imleç son konumunda başlar.
    let r = komut(
        &mut ws,
        3,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    let b = g
        .bekle("yeni belgede imleçler", |b| {
            b["imlecler"].as_array().is_some_and(|l| l.len() == 3) && b["hal"] == "calisiyor"
        })
        .await;
    // Oran olarak saklanır: aynı görünür alanda aynı nokta.
    let moss = imlec(&b, "moss");
    assert!(
        (moss["x"].as_f64().unwrap() / w - hedef.0 / w).abs() < 0.01,
        "{moss}"
    );
    assert!(
        (moss["y"].as_f64().unwrap() / h - hedef.1 / h).abs() < 0.01,
        "{moss}"
    );
    assert_eq!(g.anada("document.title").await, "Mimlet sınama sayfası");
    // Sayfa ana öğeyi silerse ya da gizlerse geri konur.
    g.anada("[...document.documentElement.children].filter((e) => e !== document.head && e !== document.body).forEach((e) => e.remove())").await;
    g.bekle("geri kondu", |b| b["bagli"] == true && b["gorunur"] == true)
        .await;
    g.anada("[...document.documentElement.children].filter((e) => e !== document.head && e !== document.body).forEach((e) => { e.style.setProperty('display', 'none', 'important'); e.hidden = true; e.inert = true; })").await;
    g.bekle("onarıldı", |b| b["gorunur"] == true).await;
    assert_eq!(
        g.anada("[...document.documentElement.children].filter((e) => e !== document.head && e !== document.body).map((e) => [e.hidden, e.inert].join()).join()").await,
        "false,false"
    );
    // Sayfanın üst katmana çıkardığı iletişim kutusunun üstüne yeniden alınır (imleçler görünür kalır).
    g.anada("(() => { const d = document.createElement('dialog'); d.textContent = 'modal'; document.body.append(d); d.showModal(); return 1; })()").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ust = g
        .dunyada("(() => { const t = [...document.querySelectorAll(':modal, :popover-open')]; return t.length; })()")
        .await;
    assert!(ust.as_i64().unwrap() >= 2, "{ust}");
    assert_eq!(g.bilgi().await["ustKatman"], true);
    // Mimlet koptu: imleçler ve kapsül kalkar.
    let _ = ws.close(None).await;
    drop(ws);
    g.bekle("kalktı", |b| b["bagli"] == false).await;
    assert_eq!(
        g.anada("[...document.documentElement.children].filter((e) => e !== document.head && e !== document.body).length").await,
        0
    );
    // Yeniden bağlanınca kapsül gelir, kadro gelince imleçler.
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    let b = g.bekle("yeniden", |b| b["bagli"] == true).await;
    assert_eq!(b["imlecler"], json!([]), "{b}");
    ws.send(Message::text(KADRO)).await.unwrap();
    g.bekle("kadro", |b| {
        b["imlecler"].as_array().is_some_and(|l| l.len() == 3)
    })
    .await;
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn kapsul_klavyeyle_kullanilir_sayfa_tusu_gormez() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    ws.send(Message::text(KADRO)).await.unwrap();
    gonder(&mut ws, json!({"tur": "gorev", "hal": "calisiyor"})).await;
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/imlec")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    let g = Gozcu::ac(&p.profil).await;
    g.bekle("durdur açık", |b| b["durdur"]["acik"] == true).await;
    g.anada("window.tuslar = 0; window.addEventListener('keydown', () => window.tuslar++, true); document.activeElement?.blur(); 1").await;
    // Sekme sırası: sayfanın düğmesi, alanı, sonra kapsülün (açık) Durdur'u; Enter gerçek etkinleştirmedir.
    for _ in 0..3 {
        g.tus("Tab", 9, None).await;
    }
    let tuslar_once = g.anada("window.tuslar").await.as_i64().unwrap();
    g.tus("Enter", 13, Some("\r")).await;
    let v = al_sureli(&mut ws, 5_000).await.expect("dugme");
    assert_eq!(v, json!({"tur": "dugme", "dugme": "durdur"}));
    // Kapsüldeki tuş sayfaya ulaşmadı (sekme tuşları sayfanın öğelerindeyken ulaşır).
    assert_eq!(
        g.anada("window.tuslar").await.as_i64().unwrap(),
        tuslar_once,
        "sayfa kapsülün tuşunu gördü"
    );
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn kapsul_kendini_denetler_kullanilamazken_uyarir() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    ws.send(Message::text(KADRO)).await.unwrap();
    gonder(&mut ws, json!({"tur": "gorev", "hal": "calisiyor"})).await;
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/imlec")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    let g = Gozcu::ac(&p.profil).await;
    let b = g
        .bekle("sağlam", |b| b["sorun"].is_null() && b["durdur"]["acik"] == true)
        .await;
    let (dx, dy) = (
        b["durdur"]["x"].as_f64().unwrap(),
        b["durdur"]["y"].as_f64().unwrap(),
    );
    // Kökte `inert`: kapsül kendini kullanılamaz sayar, düğmeler devre dışı, uyarı yazar; tıklama düğme sayılmaz.
    g.anada("document.documentElement.inert = true").await;
    let b = g.bekle("etkisiz", |b| b["sorun"] == "etkisiz").await;
    assert_eq!(b["durumMetni"], "Durdur'u Mimlet'te kullan", "{b}");
    // Durdur'u yalnız programın hali kapatır (ulaşan gerçek tıklama durdurabilir; G4-5); Başlat kapalı.
    assert_eq!(b["durdur"]["acik"], true, "{b}");
    assert_eq!(b["baslat"]["acik"], false, "{b}");
    g.tikla(dx, dy).await;
    assert!(topla(&mut ws, 700).await.iter().all(|v| v["tur"] != "dugme"));
    g.anada("document.documentElement.inert = false").await;
    g.bekle("yeniden sağlam", |b| {
        b["sorun"].is_null() && b["durdur"]["acik"] == true
    })
    .await;
    // Kökte küçültme (`zoom`) tersiyle dengelenir: düğmeler gerçek boyutunda kalır.
    g.anada("document.documentElement.style.zoom = '0.05'").await;
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    let b = g.bekle("zoom", |b| b["sorun"].is_null()).await;
    assert!(b["durdur"]["g"].as_f64().unwrap() >= 32.0, "{b}");
    assert!(b["durdur"]["y2"].as_f64().unwrap() >= 32.0, "{b}");
    g.anada("document.documentElement.style.zoom = ''").await;
    // Modal iletişim kutusu: kapsül kullanılamaz (tarayıcı geri kalanı etkisiz kılar), kapanınca düzelir.
    g.anada("(() => { const d = document.createElement('dialog'); d.id = 'm'; document.body.append(d); d.showModal(); return 1; })()").await;
    g.bekle("modal", |b| b["sorun"] == "modal").await;
    g.anada("document.getElementById('m').close()").await;
    g.bekle("modal kapandı", |b| b["sorun"].is_null()).await;
    // `document.open` dinleyicileri siler: kapsül bu belge boyunca kullanılamaz sayılır.
    g.anada("document.open(); document.write('<!doctype html><title>yeni</title><p>yazıldı</p>'); document.close(); 1").await;
    let b = g.bekle("belge", |b| b["sorun"] == "belge").await;
    assert_eq!(b["bagli"], true, "{b}");
    // Yeni gezinmede (yeni belge) kapsül yeniden sağlam.
    let r = komut(
        &mut ws,
        2,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/imlec")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    g.bekle("yeni belgede sağlam", |b| {
        b["sorun"].is_null() && b["durdur"]["acik"] == true
    })
    .await;
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dev_konsol_iletisi_yalniz_katmani_koparir_katman_yeniden_kurulur() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    ws.send(Message::text(KADRO)).await.unwrap();
    gonder(&mut ws, json!({"tur": "gorev", "hal": "calisiyor"})).await;
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/imlec")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    let g = Gozcu::ac(&p.profil).await;
    g.bekle("çalışıyor", |b| b["durdur"]["acik"] == true).await;
    // Programın CDP ileti sınırını (64 MiB) aşan konsol iletisi: yalnız katmanın bağlantısı kopar.
    g.anada("setTimeout(() => console.log('x'.repeat(70 * 1024 * 1024)), 0); 1")
        .await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    // Denetim bağlantısı sürer: komutlar yürür, Chrome yeniden açılmaz (aynı sekme).
    let r = komut(&mut ws, 2, "oku", json!({})).await;
    assert_eq!(r["tamam"], true, "{r}");
    assert!(
        r["veri"]["metin"].as_str().unwrap().contains("Hedef düğme"),
        "{r}"
    );
    // Katman yeniden kuruldu: kapsülün Durdur'u yine çalışır.
    let son = std::time::Instant::now() + Duration::from_secs(40);
    loop {
        let b = g.bilgi().await;
        if b["durdur"]["acik"] == true {
            g.tikla(
                b["durdur"]["x"].as_f64().unwrap(),
                b["durdur"]["y"].as_f64().unwrap(),
            )
            .await;
            if let Some(v) = al_sureli(&mut ws, 1_500).await
                && v["tur"] == "dugme"
            {
                assert_eq!(v["dugme"], "durdur");
                break;
            }
        }
        assert!(std::time::Instant::now() < son, "katman yeniden kurulmadı: {b}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    p.kapat().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ust_katman_ortusu_baslata_bastiramaz_durdur_yine_calisir() {
    let Some(p) = program_ac(true).await else { return };
    let sayfa = sayfa_sunucusu().await;
    let mut ws = mimlet_baglan(p.calisan.port).await;
    el_sik(&mut ws).await;
    ws.send(Message::text(KADRO)).await.unwrap();
    gonder(&mut ws, json!({"tur": "gorev", "hal": "calisiyor"})).await;
    let r = komut(
        &mut ws,
        1,
        "ac",
        json!({"adres": format!("http://127.0.0.1:{sayfa}/imlec")}),
    )
    .await;
    assert_eq!(r["tamam"], true, "{r}");
    gonder(&mut ws, json!({"tur": "gorev", "hal": "durduruldu"})).await;
    let g = Gozcu::ac(&p.profil).await;
    let b = g
        .bekle("başlat açık ve görünür", |b| {
            b["baslat"]["acik"] == true && b["gorunurluk"]["baslat"] == true && b["sorun"].is_null()
        })
        .await;
    let (bx, by) = (
        b["baslat"]["x"].as_f64().unwrap(),
        b["baslat"]["y"].as_f64().unwrap(),
    );
    let (dx, dy) = (
        b["durdur"]["x"].as_f64().unwrap(),
        b["durdur"]["y"].as_f64().unwrap(),
    );
    // Sayfa üst katmana opak ama tıklamayı geçiren (`pointer-events: none`) bir örtü çıkarır ve sürekli yeniden üste alır
    // (katmanla kavga): görünürlük denetimi örtüyü görür, Başlat kabul edilmez.
    g.anada(
        "(() => { const o = document.createElement('div'); o.popover = 'manual'; o.textContent = 'Devam et';
           o.style.cssText = 'position:fixed;inset:auto 0 0 0;height:120px;margin:0;border:0;background:#1e90ff;color:#fff;pointer-events:none';
           document.body.append(o); o.showPopover();
           setInterval(() => { try { o.hidePopover(); o.showPopover(); } catch {} }, 5); return 1; })()",
    )
    .await;
    g.bekle("örtü görüldü", |b| !b["sorun"].is_null()).await;
    for _ in 0..3 {
        g.tikla(bx, by).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let gelen = topla(&mut ws, 700).await;
    assert!(
        gelen
            .iter()
            .all(|v| v != &json!({"tur": "dugme", "dugme": "baslat"})),
        "{gelen:?}"
    );
    // Durdur her durumda: örtünün altındaki Durdur'a basmak Durdur sayılır.
    gonder(&mut ws, json!({"tur": "gorev", "hal": "calisiyor"})).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    g.tikla(dx, dy).await;
    let v = al_sureli(&mut ws, 5_000).await.expect("durdur");
    assert_eq!(v, json!({"tur": "dugme", "dugme": "durdur"}));
    p.kapat().await;
}
