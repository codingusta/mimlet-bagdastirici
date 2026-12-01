# Mimlet bağdaştırıcısı protokolü · sürüm 2

Bu belge Mimlet web uygulaması ile Mimlet bağdaştırıcısı (bu depo) arasındaki ileti sözleşmesidir. Aynı sürüm Mimlet
deposunda da aynı metinle durur. Sözleşmede uyumsuz bir değişiklik sürümü artırır; program desteklemediği sürümü kabul
etmez.

Sürüm 2 (W-071) sürüm 1'e karakterlerin imleçlerini ve tek Başlat/Durdur kapsülünü ekler: `komut`'ta isteğe bağlı
`karakter`, yeni `karakterler` ve `gorev` iletileri, yeni `dugme` olayı ve `duraklatildi` kodu (bölüm 3, 4, 5). Sürüm 1
istemcisi 4426 ile reddedilir; yayın olmadığı için geçiş dönemi yoktur.

W-072 sürüm 2'ye uyumlu eklemeler yaptı: `baglanti` komutu ve `yaz`/`tikla`'da isteğe bağlı `birebir` (bölüm 3). Komutu tanımayan program `komut_yok` döner; Mimlet bunu
"bağlantı değil" sayar (kapalı başarısız: kullanıcıya sorulur). Sürüm değişmedi.

## 1. Bağlantı

- Adres: `ws://127.0.0.1:47613/`. Program yalnız `127.0.0.1`'de dinler; dış ağdan erişilemez.
- Yükseltmeden önce program şunları denetler; biri tutmazsa HTTP yanıtı verir ve bağlantı kurulmaz:

| Denetim | Kural | Yanıt |
|---|---|---|
| Yol | Yalnız `/` (sorgu dizgisi yok) | 404 |
| `Host` | Yalnız `127.0.0.1:47613` ya da `localhost:47613` (DNS rebinding'e karşı) | 403 |
| `Origin` | Tek başlık ve izin listesindeki bir kökenle **birebir** aynı | 403 |
| Tek bağlantı | Açık bir Mimlet bağlantısı varken yenisi kurulmaz | 409 |

- İzin listesi: `http://localhost:5173` (geliştirme) ve `http://localhost:4173` (önizleme). Yayın kökeni yayın kararıyla
  eklenir. Sınama derlemesi `--ek-koken` ile ek köken alır; yayın derlemesinde bu bayrak yoktur.
- Belirteci geçerli bağlantının hesabı (`hesap`) değişirse program önceki hesabın Chrome'unu kapatır; her hesabın Chrome profili
  ayrıdır (bir hesabın çerezleri, oturumları ve açık sayfası öteki hesaba geçmez).
- İletiler UTF-8 JSON metin çerçeveleridir. İstemciden gelen bir ileti en çok 32 KiB'tır. Bilinmeyen alan kabul edilmez.

## 2. El sıkışma ve eşleşme belirteci

İstemci bağlandıktan sonra **ilk iletide** (URL'de değil) belirteci gönderir; 5 saniye içinde geçerli `merhaba` gelmezse
program bağlantıyı kapatır.

```json
{ "tur": "merhaba", "surum": 2, "belirtec": "<belirteç>" }
```

Başarıda:

```json
{ "tur": "hazir", "surum": 2, "program": "0.1.0", "koken": null }
```

`koken` programın denetlediği sekmenin o anki kökenidir (`https://site.com`; sayfa yoksa ya da kökensizse `null`).

### Belirteç

Mimlet sunucusu oturumu açık kullanıcıya `POST /api/bagdastirici/belirtec` ile verir. Biçim:
`base64url(yük) "." base64url(imza)` (dolgusuz base64url). Yük birebir şu alanları taşıyan JSON'dur:

| Alan | Anlam |
|---|---|
| `v` | `1` |
| `koken` | Sunucunun uygulama kökeni (`APP_ORIGIN`); bağlantının `Origin` başlığıyla birebir aynı olmalı |
| `hesap` | Hesabın kısa özeti: 16 küçük onaltılık karakter (kimliği açmaz) |
| `son` | Son geçerlilik, unix saniye (sunucu en çok 120 sn ileri verir) |
| `nonce` | Tek kullanımlık 16 rastgele bayt, base64url (22 karakter) |

İmza Ed25519'dur ve `mimlet-bagdastirici-belirtec-v1\n` öneki ile yükün baytları üzerine atılır. Özel anahtar yalnız
Mimlet sunucusundadır (`BAGDASTIRICI_IMZA_ANAHTARI`); program yalnız genel anahtarı bilir (`--genel-anahtar` ya da
`MIMLET_BAGDASTIRICI_GENEL_ANAHTAR`; genel anahtar sır değildir).

Program sırayla denetler: uzunluk (en çok 512 karakter) → biçim → imza (yapılandırılan genel anahtarlardan biriyle,
katı doğrulama) → yük şeması → sürüm → köken → süre (saat payı 30 sn; `son` en çok 150 sn ileride olabilir) → nonce
tekrarı (kullanılan nonce süresi boyunca hatırlanır).

### Kapanış kodları

| Kod | Anlam |
|---|---|
| 4400 `ileti_gecersiz` | İlk ileti `merhaba` değil ya da bir ileti bozuk |
| 4401 `belirtec_gecersiz` | Belirteç geçersiz (hangi denetimin düştüğü söylenmez) |
| 4408 `zaman_asimi` | 5 sn içinde geçerli `merhaba` gelmedi |
| 4426 `surum` | Desteklenmeyen sözleşme sürümü (2'den başkası) |

## 3. Komutlar

```json
{ "tur": "komut", "no": 7, "komut": "ac", "argumanlar": { "adres": "https://ornek.com/" }, "karakter": "c1f0…" }
```

`no` 1 ile 2^53−1 arasında bir tamsayıdır; istemci her komutta artırır. `karakter` isteğe bağlıdır: eylemi yapan karakterin
kimliği; son `karakterler` listesinde olmalıdır (yoksa `arguman`). Verilirse o karakterin imleci eylemden önce hedefe
süzülür (bölüm 6). Yanıt:

```json
{ "tur": "sonuc", "no": 7, "tamam": true, "veri": { } }
{ "tur": "sonuc", "no": 7, "tamam": false, "kod": "ozel_adres" }
```

Komutlar sırayla yürür: süren komut varken gelen komut `mesgul` alır; `durdur` süren komutu keser. Bekletmede (bölüm 5)
`durdur` dışındaki her komut `duraklatildi` alır ve yürümez. Argüman sınırları
Mimlet'in `tarayici_*` araç şemalarıyla aynıdır; uzunluklar JavaScript dizge uzunluğuyla (UTF-16 birimi) sayılır.

| Komut | Argümanlar | `veri` |
|---|---|---|
| `ac` | `adres`: 1–2048 karakter | `{adres, koken, baslik}` |
| `oku` | `{}` | `{adres, koken, baslik, metin, kesildi}`; `metin` görünen metin, en çok 50 000 karakter; `baslik` en çok 500 |
| `yaz` | `hedef`: 1–500, `metin`: en çok 2000, isteğe bağlı `koken` ve `birebir` | `{}`; alanın içeriği metinle değiştirilir |
| `tikla` | `hedef`: 1–500, isteğe bağlı `koken` ve `birebir` | `{}` |
| `kaydir` | `yon`: `asagi` ya da `yukari`; `miktar`: 1–10 (varsayılan 1) | `{y}` |
| `baglanti` (W-072) | `adres`: 1–2048 karakter | `{var}`: adres o an açık sayfada bir bağlantı mı |
| `durdur` | `{}` | `{durdurulan}`: süren bir komut kesildi mi |

`hedef` alanın ya da öğenin görünen yazısı, etiketi, `placeholder`'ı, `aria-label`'ı, adı ya da kimliğidir; önce birebir,
sonra içeren eşleşmeye, en son CSS seçiciye bakılır. Birden çok öğe eşleşirse `hedef_belirsiz`.

`birebir: true` (W-072; Mimlet izinle yapılan her dış etkili adımda verir): hedef yalın biçimde (NFKC, biçim karakterleri
yok, Türkçe küçük harf, boşluklar tek) yalnız öğenin kullanıcıya **görünen** adıyla birebir aynı olmalı: tıklamada görünen yazı
(düğme değeri, resmin `alt`'ı), alanda görünen `<label>` ya da `placeholder`. `aria-label` ve `title` yalnız görünen adı
olmayan öğede (simge düğmesi) sayılır. `name`, `id`, `aria-labelledby`, içeren eşleşme ve CSS seçici kullanılmaz; çerçeve
(`iframe`) ve gölge DOM taşıyan öğe aday değildir (kullanıcının kartta onayladığı ad, yapılan öğenin adıdır). Bu alanı tanımayan
eski program `arguman` döner (adım yapılmaz).

`koken` (isteğe bağlı, `https://site.com` biçiminde): adımın izin verildiği köken. Verilirse program sayfanın o anki kökenini
eylemle aynı eşzamanlı betikte denetler; tutmazsa hiçbir şey yapmaz ve `koken_degisti` döner (izin verilen sitede başlayan bir
geçişten sonra eylem başka bir siteye düşmez). Mimlet dış etkili adımda (`yaz`, `tikla`) her zaman iznin kökenini verir
(W-072; kökensiz dış etkili adım programa gitmez).

`baglanti` (W-072): sayfanın üst çerçevesindeki `a[href]` ve `area[href]` öğelerinin tarayıcının çözdüğü mutlak adresleri
(`href`) verilen adresin `URL.href` biçimiyle **birebir** karşılaştırılır (en çok 20 000 öğe; yalıtılmış dünyada, sayfanın betiği
sonucu değiştiremez). Sayfadaki metinde geçen adres, SVG bağlantısı ve sorgusu ya da yolu farklı adres bağlantı sayılmaz. İmleç
hareket etmez, sayfa değişmez. Mimlet bunu okumadan sonra modelin açmak istediği adresin serbest mi yoksa kullanıcıya mı
sorulacağına karar vermek için kullanır.

`tikla` hedefi bulur, örtülü değilse merkezine gerçek fare olaylarıyla tıklar. Tıklama bitene dek (en çok 3 sn) hedefin dışına
düşen fare olayları durdurulur: sayfa denetimden sonra hedefin üstüne başka bir öğe çıkarırsa tıklama ona gitmez ve
`hedef_ortulu` döner; tıklama hiç gerçekleşmezse `tiklanmadi`.

Denetlenen sekmeden açılan açılır pencereler hemen kapatılır; program hiçbir dosya indirmez (indirme Chrome'da kapalıdır).

### `ac` adres kuralı

- Yalnız `http:` ve `https:`; kullanıcı adı ve parola yok; yalnız yazdırılabilir ASCII (Mimlet adresi `URL.href` ile
  normalleştirir).
- Yazılı IP ya da çözümlenen adres yerel, özel, bağlantı yerel, çok noktaya yayın ya da ayrılmışsa `ozel_adres`
  (`0.0.0.0/8`, `10/8`, `100.64/10`, `127/8`, `169.254/16`, `172.16/12`, `192.168/16`, `224/4`, `240/4`; IPv6 `::`, `::1`,
  IPv4 eşlenmiş ve uyumlu, NAT64, `fc00::/7`, `fe80::/10`, `fec0::/10`, `ff00::/8`). `localhost`, `.localhost`, `.local`,
  `.internal` ve tek etiketli ad da `ozel_adres`. Ad çözülemezse `ad_cozulemedi`.
- Denetlenen sekmedeki her belge isteği (yönlendirmeler ve çerçeveler dahil) aynı kuralla denetlenir; Chrome'un gerçekten
  bağlandığı adres özel çıkarsa sayfa kapatılır (`about:blank`) ve `ozel_adres` döner.
- Sınama derlemesindeki `--yerel-sayfa` yalnız `127.0.0.1`'i açar (yerel sınama sayfası); yayın derlemesinde yoktur.

### `yaz` kuralı

Hedef alan parola alanıysa (`type=password`; `autocomplete` `current-password`, `new-password`, `one-time-code`,
`cc-number`, `cc-csc`, `cc-exp*`; adı, kimliği, etiketi, `placeholder`'ı ya da `aria-label`'ı parola, şifre, PIN, CVV, OTP,
doğrulama ya da güvenlik kodu, kart ya da kimlik numarası anlatıyorsa) **hiçbir karakter yazılmaz** ve `parola_alani`
döner. Yazmadan hemen önce odaktaki öğe yeniden denetlenir (denetim ve yazma arasında sayfanın kodu çalışamaz). Metinde
kart numarası ya da TC kimlik numarası varsa `hassas_veri`. CAPTCHA'ya yazılmaz ve tıklanmaz (`captcha`).

### Hata kodları

`arguman`, `komut_yok`, `mesgul`, `durduruldu`, `duraklatildi`, `adres_gecersiz`, `ozel_adres`, `ad_cozulemedi`, `acilamadi`,
`zaman_asimi`, `parola_alani`, `hassas_veri`, `captcha`, `hedef_yok`, `hedef_belirsiz`, `hedef_ortulu`, `tiklanmadi`,
`odak_yok`, `koken_degisti`, `chrome_yok`, `chrome_acilamadi`, `chrome_kapandi`, `sayfa_hatasi`.

## 4. Karakterler ve görev (istemci → program)

```json
{ "tur": "karakterler", "dil": "tr",
  "liste": [ { "id": "c1f0…", "ad": "Ember", "renk": "#ff7a1a", "lider": true },
             { "id": "9a2b…", "ad": "Moss", "renk": "#2fa36b", "lider": false } ] }
```

Mimlet `hazir`'dan sonra ve kadro, lider, renk ya da dil değişince gönderir. Kurallar (biri tutmazsa sözleşme ihlali,
bağlantı kapanır):

| Alan | Kural |
|---|---|
| `dil` | `tr` ya da `en` (kapsülün dili; Mimlet'in dil ayarı) |
| `liste` | En çok 32 öğe; kimlikler tekrar etmez; en çok bir `lider: true` |
| `id` | Mimlet'in kimlik biçimi: `[A-Za-z0-9_-]{1,64}` |
| `ad` | 1–40 karakter (UTF-16 birimi), yalnız boşluk değil; denetim karakteri, görünmez biçim karakteri (ör. yön çeviren), görmezden gelinebilir karakter (Hangul dolgu harfleri, varyasyon seçicileri), Braille boşluğu, satır ve paragraf ayırıcı yok |
| `renk` | `#rrggbb`, küçük harf onaltılık |

Bağlantı kopunca program son listeyi unutur; yeni bağlantı listesini yeniden gönderir.

```json
{ "tur": "gorev", "hal": "calisiyor" }
```

`hal`: `bos` (görev yok), `calisiyor` (görev sürüyor: yeni istek ya da sürdürme), `durduruldu` (görev durduruldu ve
sürdürülebilir). Mimlet `hazir`'dan sonra ve hal değişince gönderir; programın her `dugme` olayından sonra da o anki halini
gönderir (yanıt).

## 5. Olaylar (program → istemci) ve tek Başlat/Durdur

```json
{ "tur": "sayfa", "koken": "https://ornek.com" }
```

Denetlenen sekmenin üst çerçevesinin kökeni değiştiğinde gönderilir (sekme kapanınca `null`). Mimlet dış etkili bir adımın
iznini bu kökenle eşler.

```json
{ "tur": "dugme", "dugme": "durdur" }
```

Kullanıcı Chrome'daki kapsülde `durdur` ya da `baslat`'a bastı. Yalnız gerçek kullanıcı tıklaması (ya da klavyeyle gerçek
etkinleştirme) sayılır; sayfanın betiği bu olayı üretemez (bölüm 6).

Durum makinesi:

- **Durdur:** program Mimlet'i beklemeden süren komutu keser (`durduruldu`), **bekletmeye** geçer ve `dugme: durdur`
  gönderir. Mimlet görevi durdurup `gorev` ile yanıtlayana dek gelen `hal=calisiyor` bekletmeyi kaldırmaz (iletiler
  çaprazlaşmış olabilir). Bu yanıt gelmeden bağlantı koparsa program yeni bağlantıda `dugme: durdur`'u yeniden gönderir.
- Mimlet'in kendi Durdur'u (`gorev hal=durduruldu`) da süren komutu keser ve bekletmeye geçirir.
- Bekletmede `durdur` dışındaki her komut `duraklatildi` alır. Bekletme yalnız Mimlet `gorev hal=calisiyor` ya da
  `hal=bos` gönderince kalkar.
- **Başlat** yalnız `hal=durduruldu` iken, Durdur'un yanıtı beklenmiyorken ve komut sürmüyorken açıktır; basılınca program
  yalnız `dugme: baslat` gönderir, bekletmeyi kendisi kaldırmaz. Mimlet sürdürürse `hal=calisiyor`, sürdüremezse `hal=bos`
  gönderir. Bekletmede komut yürümediği için yapay zekâ Başlat'a basamaz.
- Başlat'ın oranı sınırlıdır: kabul edilen iki Başlat arası en az 400 ms, 10 sn'de en çok 8; fazlası yok sayılır (yok sayılan
  basma sayılmaz). Durdur oran sınırından muaftır (durdurmak her zaman güvenlidir). Devre dışı düğmeye basma yok sayılır.
- Durum Mimlet sayfasının yeniden bağlanmasında korunur; hesap değişince sıfırlanır.

## 6. Katman: imleçler ve kapsül

- Katman yalnız programın kendi sekmesinde, üst çerçevede, programın yalıtılmış dünyasında ve kapalı gölge kökte durur;
  her yeni belgede yeniden kurulur. Sayfa düzenini değiştirmez (tek sabit konumlu öğe, fare olaylarını tutmaz); yalnız
  kapsül tıklanır. Stiller CSSOM ile verilir (sayfanın CSP'si engellemez). Sayfa öğeyi silerse ya da özniteliklerini
  değiştirirse geri konur; öğe üst katmandadır ve sayfa üst katmana bir şey çıkarınca yeniden üste alınır.
- Her karakterin imleci: klasik ok, karakterin renginde dolgu, koyu kenar ve hafif gölge; altında ad hapı (arka plan
  karakterin rengi; yazı beyaz ya da koyu, karşıtlığı yüksek olanı); liderde hapın solunda küçük altın taç. Ad yalnız
  metin olarak yazılır.
- `karakter`'li komutta imleç eylemden önce hedefe yaklaşık 350 ms'de süzülür: `tikla` hedefin merkezine (tıklamada
  halka), `yaz` alana (hapta yazma noktaları; yazılan metin hiçbir zaman gösterilmez), `kaydir` görünür alanın sağ
  ortasına, `ac` üst ortasına; `oku`'da imleç görünen içerikte yavaşça aşağı tarar. İki hap çakışırsa sonraki 18 px
  kayar; 10 sn boşta kalan imleç yarı saydamlaşır; `prefers-reduced-motion` açıksa süzülme yoktur. İmleç işi hiçbir
  zaman komutu düşürmez.
- İmleçler fare olaylarını tutmaz: imleç tam hedefin üstündeyken de tıklama geçer. Program fare olaylarını CDP ile sayfanın
  içine verir; kullanıcının (işletim sisteminin) fare imleci hareket etmez.
- Kapsül altta ortadadır: "Mimlet", durum noktası ve metni (Çalışıyor / Durduruldu / Hazır; İngilizcede Running / Stopped
  / Ready), Durdur ve Başlat düğmeleri; o halde geçersiz olan düğme devre dışıdır. Düğmeler klavyeyle odaklanır.
- Kapsüle düşen fare, işaretçi, dokunma, klavye ve odak olayları sayfaya ulaşmaz. Programın kendi `tikla`'sı kapsüle düşmez:
  hedef kapsülün altındaysa `hedef_ortulu`, kapsülün düğmeleri hedef olarak hiç bulunmaz.
- Basılan düğme programa iki yoldan gelir, program kimlikle tekilleştirir: programın ayrı katman bağlantısındaki bağlama (anında;
  bekleyen bir gezinme sırasında da) ve programın ana bağlantıdan yoklaması (~150 ms; katman bağlantısı koparsa da çalışır).
  Bağlama `Runtime.enable` ister; bu yalnız katman bağlantısında açılır: sayfanın konsol seli komutları ve adres denetimini
  etkilemez, o bağlantı koparsa yeniden kurulur.
- Kapsül kendini sınar (200 ms'de bir ve her durumda): sayfa kökü etkisiz kılarsa (`inert`), modal `<dialog>` açarsa (tarayıcı
  kutunun dışındaki her şeyi etkisiz kılar), tam ekrana geçerse (program tam ekranı kapatır), `document.open` ile belgeyi
  yeniden yazarsa (dinleyiciler silinir; o belge boyunca), düğmeleri örterse (saydam ya da tıklamayı geçiren örtü de:
  görünürlük denetimi, IntersectionObserver v2) ya da küçültürse, katmanla onarım kavgasına girerse ya da program yoklamazsa
  (35 sn) kapsül **kullanılamaz** sayılır: Başlat devre dışı kalır ve kabul edilmez, kapsülde "Durdur'u Mimlet'te kullan"
  ("Use Stop in Mimlet") yazar, durum programın kaydına girer. Örtü görülünce kapsül yeniden üste alınır ama 5 sn kullanılamaz
  sayılır. Durdur'u yalnız görevin hali kapatır: kapsüle ulaşan gerçek tıklama her zaman durdurur; düğmenin üstündeki bir
  örtüye düşen tıklama da Durdur sayılır ve sayfaya gitmez. Kökteki `zoom` tersiyle dengelenir. Mimlet'teki Durdur her zaman
  çalışır.
- Mimlet bağlantısı kopunca imleçler ve kapsül kalkar.

## 7. Kayıt

Program sayfa içeriğini, ekran görüntüsünü, yazılan metni ve adresleri diske ve kayda yazmaz. Konsola yalnız olay türü,
kapalı hata kodu ve kısa Türkçe/İngilizce durum satırı yazılır. Karakterlerin adları, renkleri ve kimlikleri de kayda
girmez (yalnız `gorev`, `dugme` gibi olay türleri ve kodları).
