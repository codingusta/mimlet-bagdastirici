// SPDX-License-Identifier: Apache-2.0
// `yaz {hedef, metin}`: hedef alanı bulur; alan parola, tek kullanımlık kod, güvenlik kodu, kart ya da kimlik numarası
// alanıysa HİÇBİR karakter yazmaz (`parola_alani`, ADR 0010 T-7). Yazmadan hemen önce odaktaki öğe yeniden denetlenir;
// denetim ve yazma aynı eşzamanlı çalışmadadır (arada sayfanın kodu çalışamaz). Alanın içeriği metinle değiştirilir.
// `kip`: `konum` yalnız alanı bulur, denetler ve kaydırır; noktasını döner (imleç oraya süzülür, W-071; metin verilmez);
// `yaz` yazar (bütün denetimler yeniden yapılır).
(function (M, hedef, metin, sozcukler, obekler, koken, kip, birebir) {
  'use strict';
  // İzin verilen köken verildiyse sayfa hâlâ o kökende olmalı (aynı eşzamanlı çalışmada, yazmadan önce).
  if (koken !== null && location.origin !== koken) return { kod: 'koken_degisti' };
  const SOZ = new Set(sozcukler);
  const HASSAS_AUTOCOMPLETE = new Set([
    'current-password',
    'new-password',
    'one-time-code',
    'cc-number',
    'cc-csc',
    'cc-exp',
    'cc-exp-month',
    'cc-exp-year',
  ]);
  const YAZI_TURLERI = new Set(['text', 'search', 'email', 'url', 'tel', 'number', 'password']);
  const hassasTanim = (t) => {
    const s = M.sozcuklere(t);
    const bitisik = s.replace(/ /g, '');
    return s.split(' ').some((w) => SOZ.has(w)) || obekler.some((o) => bitisik.includes(o));
  };
  const hassasAlan = (el) => {
    if (el instanceof HTMLInputElement && el.type === 'password') return true;
    // Görünüşte parola alanı (`-webkit-text-security`; güvenlik denetimi G1-14).
    if ((getComputedStyle(el).webkitTextSecurity ?? 'none') !== 'none') return true;
    const ac = (el.getAttribute('autocomplete') ?? '').toLowerCase().split(/\s+/);
    if (ac.some((a) => HASSAS_AUTOCOMPLETE.has(a))) return true;
    return [...M.tanimlar(el), el.getAttribute('type') ?? ''].some(hassasTanim);
  };
  const duzenlenebilir = (el) => {
    if (el instanceof HTMLTextAreaElement) return !el.disabled && !el.readOnly;
    if (el instanceof HTMLInputElement) return YAZI_TURLERI.has(el.type) && !el.disabled && !el.readOnly;
    return el instanceof HTMLElement && el.isContentEditable;
  };

  if (hassasTanim(hedef)) return { kod: 'parola_alani' };
  const adaylar = [...document.querySelectorAll('input, textarea, [contenteditable]')].filter(
    (el) => duzenlenebilir(el) && M.gorunur(el),
  );
  // W-072: izinle yapılan yazmada yalnız birebir görünen ad (etiket, aria-label, placeholder, title).
  const r = birebir === true ? M.bulBirebir(hedef, adaylar) : M.bul(hedef, adaylar);
  if (!r.el) return { kod: r.kod };
  const el = r.el;
  if (M.captcha(el)) return { kod: 'captcha' };
  if (hassasAlan(el)) return { kod: 'parola_alani' };
  if (kip === 'konum') {
    el.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
    const k = el.getBoundingClientRect();
    return { kod: null, x: k.left + Math.min(24, k.width / 2), y: k.top + k.height / 2 };
  }
  el.focus({ preventScroll: false });
  // Odak olayları sayfanın kodunu çalıştırır: öğe değişmiş ya da parola alanına dönmüş olabilir.
  const odak = document.activeElement;
  if (odak !== el || !duzenlenebilir(odak)) return { kod: 'odak_yok' };
  if (M.captcha(odak) || hassasAlan(odak)) return { kod: 'parola_alani' };
  if (odak instanceof HTMLInputElement || odak instanceof HTMLTextAreaElement) {
    const proto = odak instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    const ayarla = Object.getOwnPropertyDescriptor(proto, 'value').set;
    ayarla.call(odak, metin);
    odak.dispatchEvent(new Event('input', { bubbles: true }));
    odak.dispatchEvent(new Event('change', { bubbles: true }));
  } else {
    const secim = getSelection();
    secim.selectAllChildren(odak);
    document.execCommand('insertText', false, metin);
  }
  return { kod: null };
});
