// SPDX-License-Identifier: Apache-2.0
// `baglanti {adres}` (W-072): adres o an açık sayfada bir bağlantı mı. Sayfadaki `a[href]` ve `area[href]` öğelerinin tarayıcının
// çözdüğü mutlak adresleriyle (`href`) birebir karşılaştırılır (adres `URL.href` biçimine getirilir). Yalıtılmış dünyada
// çalışır: sayfanın betiği `href` okuyucusunu değiştiremez. Mimlet okumadan sonra modelin açmak istediği adresi buna göre serbest
// bırakır ya da kullanıcıya sorar.
(function (M, adres, enCok) {
  'use strict';
  let hedef;
  try {
    hedef = new URL(adres).href;
  } catch {
    return { var: false };
  }
  let n = 0;
  for (const a of document.querySelectorAll('a[href], area[href]')) {
    if (++n > enCok) break;
    if (typeof a.href === 'string' && a.href === hedef) return { var: true };
  }
  return { var: false };
});
