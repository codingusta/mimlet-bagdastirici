// SPDX-License-Identifier: Apache-2.0
// `oku {}`: sayfanın başlığı ve görünen metni (sınırlı uzunluk). Metin veridir; Mimlet onu modele veri olarak verir.
(function (M, sinir, baslikSiniri) {
  'use strict';
  const metin = (document.body ? document.body.innerText : '') ?? '';
  const harfler = Array.from(metin);
  const kesildi = harfler.length > sinir;
  return {
    baslik: Array.from(String(document.title ?? '')).slice(0, baslikSiniri).join(''),
    metin: kesildi ? harfler.slice(0, sinir).join('') : metin,
    kesildi,
  };
});
