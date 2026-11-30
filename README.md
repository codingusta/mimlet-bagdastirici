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

```sh
mimlet-bagdastirici --genel-anahtar <base64url>
```

Program açıkken konsol penceresinde kısa bir durum satırı görünür; kapatmak için pencereyi kapat. Mimlet sayfası
programa kendisi bağlanır. Programın açtığı Chrome sekmesinde her karakterin kendi renginde, altında adı yazan bir imleci
görünür; altta ortadaki kapsülün Durdur düğmesi bütün karakterlerin işini durdurur, Başlat durdurulan görevi sürdürür.
Ayrıntı: `docs/protokol.md` (ileti sözleşmesi, sürüm 2) ve `docs/gelistirme.md`.

While running, a short status line is shown in the console window; close the window to quit. The Mimlet page connects
by itself. In the Chrome tab the program opens, each character has a cursor in its own color with its name below; the
capsule at the bottom has Stop (stops all characters) and Start (resumes the stopped task). See `docs/protokol.md`
(message contract, version 2) and `docs/gelistirme.md`.
