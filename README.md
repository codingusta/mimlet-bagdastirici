# Mimlet bağdaştırıcısı

Mimlet bağdaştırıcısı, Mimlet web uygulamasındaki karakterlerin bilgisayarındaki Chrome tarayıcısını kullanabilmesi için
çalışan küçük bir masaüstü programıdır. Program yalnız bu bilgisayarın `127.0.0.1` adresinde dinler, Chrome'u kendi ayrı
profiliyle açar ve yalnız açık Mimlet sayfasından gelen, Mimlet sunucusunun imzaladığı kısa ömürlü bir eşleşme belirteciyle
kurulan bağlantıyı kabul eder. Yapay zekâ çağırmaz, anahtar taşımaz, sayfa içeriğini ya da yazılan metni diske yazmaz.

The Mimlet adapter is a small desktop program that lets the characters in the Mimlet web app use Chrome on this computer.
It listens only on `127.0.0.1`, opens Chrome with its own separate profile, and accepts a connection only from the open
Mimlet page with a short-lived pairing token signed by the Mimlet server.

İlk sürüm yalnız Windows içindir. / The first release is for Windows only.

## Lisans / License

Apache License 2.0; ayrıntı için `LICENSE` ve `NOTICE` dosyalarına bak.
Licensed under the Apache License, Version 2.0; see `LICENSE` and `NOTICE`.

**Mimlet adı ve logosu bu lisansla verilmez.** / **The Mimlet name and logo are not licensed under this license.**

## Kullanım / Usage

Gereksinimler: Windows 10 ya da 11 (64 bit, x64) ve Google Chrome (standart kurulum yolunda).
Requirements: Windows 10 or 11 (64-bit, x64) and Google Chrome (installed in the standard location).

1. Sürüm sayfasından `mimlet-bagdastirici.exe`'yi indir ve SHA-256 değerini doğrula (aşağıda).
2. Dosyayı çift tıklayarak aç. Açılan pencerede programın ne olduğu ve kapatmak için pencereyi kapatman gerektiği iki dilde
   yazar. Program açılamazsa nedeni yazar ve pencere Enter'a basana dek açık kalır.
3. Mimlet'i aç: sayfa programa kendisi bağlanır; Ayarlar > Bağdaştırıcılar'da browser-usage satırının durumu "Bağlı" olur.
4. Kapatmak için pencereyi kapat; program açtığı Chrome'u da kapatır.

1. Download `mimlet-bagdastirici.exe` from the release page and verify its SHA-256 (below).
2. Double-click it. The window says in Turkish and English what the program is and that closing the window quits it. If the
   program cannot start, the window shows why and stays open until you press Enter.
3. Open Mimlet: the page connects by itself; in Settings > Bağdaştırıcılar the browser-usage row shows "Bağlı" (Connected).
4. Close the window to quit; the program also closes the Chrome it opened.

Programın açtığı Chrome sekmesinde her karakterin kendi renginde, altında adı yazan bir imleci görünür; altta ortadaki
kapsülün Durdur düğmesi bütün karakterlerin işini durdurur, Başlat durdurulan görevi sürdürür. Ayrıntı: `docs/protokol.md`
(ileti sözleşmesi, sürüm 2) ve `docs/gelistirme.md`.

In the Chrome tab the program opens, each character has a cursor in its own color with its name below; the capsule at the
bottom has Stop (stops all characters) and Start (resumes the stopped task). See `docs/protokol.md` (message contract,
version 2) and `docs/gelistirme.md`.

### "Windows kişisel bilgisayarınızı korudu" / "Windows protected your PC"

Program kod imzalama sertifikasıyla imzalanmamıştır; Windows SmartScreen ilk açılışta bu uyarıyı gösterebilir. Dosyayı yalnız
bu deponun sürüm sayfasından indirdiysen ve SHA-256 tutuyorsa **Ek bilgi** > **Yine de çalıştır**. Tutmuyorsa çalıştırma.

The program is not code-signed, so Windows SmartScreen may show this warning the first time. If you downloaded it only from
this repository's release page and the SHA-256 matches, click **More info** > **Run anyway**. Otherwise do not run it.

### SHA-256

```powershell
Get-FileHash .\mimlet-bagdastirici.exe -Algorithm SHA256
```

Çıkan değer sürüm sayfasındakiyle aynı olmalıdır. / The value must match the one on the release page.

### Genel anahtar / Public key

Program, Mimlet sunucusunun eşleşme belirtecini doğrulamak için sunucunun Ed25519 anahtarının genel yarısını içinde taşır
(`yayin/genel-anahtar.txt`; sır değildir) ve yalnız ona güvenir. Sunucunun anahtarı değişirse eski sürüm bağlanamaz: yeni
sürüm gerekir. Ek anahtar (`--genel-anahtar`) yalnız sınama derlemesinde (`--features sinama`) vardır.

The program carries the public half of the Mimlet server's Ed25519 key (`yayin/genel-anahtar.txt`; not a secret) to verify
pairing tokens and trusts only that key. If the server key changes, older releases cannot connect and a new release is
needed. An extra key (`--genel-anahtar`) exists only in the test build (`--features sinama`).
