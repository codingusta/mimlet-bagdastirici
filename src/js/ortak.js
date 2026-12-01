// SPDX-License-Identifier: Apache-2.0
// Sayfa betiklerinin ortak yardımcıları. Yalıtılmış dünyada çalışır: sayfanın JavaScript'i bu işlevleri ve dönen değeri
// değiştiremez; DOM'daki metin ve öznitelikler sayfanındır ve yalnız veri olarak okunur. `komutlar.rs` her betiğin önüne
// bu dosyayı koyar; sonuç `M` adlı nesnedir.
const M = (() => {
  'use strict';
  const BICIM = /[­​-‏‪-‮⁠-⁤⁦-⁯﻿]/g;
  const TR = {
    ç: 'c', Ç: 'c', ğ: 'g', Ğ: 'g', ı: 'i', I: 'i', İ: 'i', î: 'i', Î: 'i', ö: 'o', Ö: 'o', ş: 's', Ş: 's',
    ü: 'u', Ü: 'u', û: 'u', Û: 'u', â: 'a', Â: 'a',
  };
  /** Eşleştirme için yalın biçim: NFKC, biçim karakterleri yok, küçük harf, boşluklar tek. */
  const yalin = (s) =>
    String(s ?? '')
      .normalize('NFKC')
      .replace(BICIM, '')
      .toLocaleLowerCase('tr')
      .replace(/\s+/g, ' ')
      .trim();
  /** Hassas sözcük denetiminin biçimi (`hassas.rs` `sozcuklere` ile aynı). */
  const sozcuklere = (s) => {
    const t = String(s ?? '')
      .normalize('NFKC')
      .replace(BICIM, '').replace(/(\p{Ll})(\p{Lu})/gu, '$1 $2');
    let out = '';
    for (const c of t) {
      const k = TR[c] ?? c.toLowerCase();
      out += /^[a-z0-9]$/.test(k) ? k : ' ';
    }
    return out.replace(/ +/g, ' ').trim();
  };
  /** Görünür mü (boyutu var, gizli değil). */
  const gorunur = (el) => {
    if (!(el instanceof Element) || el.getClientRects().length === 0) return false;
    const st = getComputedStyle(el);
    return st.visibility !== 'hidden' && st.display !== 'none';
  };
  /** Bir öğenin `aria-labelledby` ve etiket metinleri. */
  const etiketler = (el) => {
    const out = [];
    if (el.labels) for (const l of el.labels) out.push(l.textContent);
    const ids = (el.getAttribute('aria-labelledby') ?? '').split(/\s+/).filter(Boolean);
    for (const id of ids) {
      const e = document.getElementById(id);
      if (e) out.push(e.textContent);
    }
    return out;
  };
  /** Bir öğeyi anlatan metinler (eşleştirme ve hassas alan denetimi için). */
  const tanimlar = (el) => [
    ...etiketler(el),
    el.getAttribute('aria-label'),
    el.getAttribute('placeholder'),
    el.getAttribute('name'),
    el.getAttribute('id'),
    el.getAttribute('title'),
  ].filter((t) => typeof t === 'string' && t.trim() !== '');
  /**
   * Hedefi adaylar arasında bulur: önce tanımlardan biri birebir, sonra içeriyor, en son CSS seçici. Birden çok aday
   * eşleşirse belirsizdir (hiçbiri seçilmez).
   */
  const bul = (hedef, adaylar, ekTanim) => {
    const h = yalin(hedef);
    const tan = (el) => [...tanimlar(el), ...(ekTanim ? ekTanim(el) : [])].map(yalin);
    const sec = (liste) =>
      liste.length === 1 ? { el: liste[0] } : liste.length > 1 ? { kod: 'hedef_belirsiz' } : null;
    const birebir = adaylar.filter((el) => tan(el).includes(h));
    const r1 = sec(birebir);
    if (r1) return r1;
    if (h.length >= 2) {
      const iceren = adaylar.filter((el) => tan(el).some((t) => t.includes(h)));
      const r2 = sec(iceren);
      if (r2) return r2;
    }
    try {
      const secilen = new Set(document.querySelectorAll(hedef));
      const r3 = sec(adaylar.filter((el) => secilen.has(el)));
      if (r3) return r3;
    } catch {
      // geçerli bir seçici değil
    }
    return { kod: 'hedef_yok' };
  };
  /**
   * W-072 birebir eşleşme (izinle yapılan dış etkili adım): hedef yalın biçimde yalnız öğenin kullanıcıya **görünen** adıyla aynı
   * olmalı: tıklamada görünen yazı (değer, resmin `alt`'ı), alanda görünen etiket (`<label>`) ya da `placeholder`. `aria-label` ve
   * `title` yalnız görünen adı olmayan öğede (simge düğmesi) sayılır (güvenlik denetimi G6-2: görünen yazısı "Hesabımı sil" olan
   * düğme `aria-label="Kapat"` ile bulunamaz). `name`, `id`, `aria-labelledby`, içeren eşleşme ve CSS seçici kullanılmaz;
   * çerçeve (`iframe`, G6-3) ve gölge DOM taşıyan öğe aday değildir. Kullanıcının kartta onayladığı ad, yapılan öğenin adıdır.
   */
  const bulBirebir = (hedef, adaylar, gorunenYazi) => {
    const h = yalin(hedef);
    const dolu = (t) => typeof t === 'string' && t.trim() !== '';
    const tan = (el) => {
      if (el instanceof HTMLIFrameElement || el.shadowRoot !== null) return [];
      const etiket = el.labels ? [...el.labels].filter(gorunur).map((l) => l.innerText) : [];
      const gorunen = [
        ...(gorunenYazi ? gorunenYazi(el) : []),
        ...etiket,
        el.getAttribute('placeholder'),
      ].filter(dolu);
      const adlar = gorunen.length > 0 ? gorunen : [el.getAttribute('aria-label'), el.getAttribute('title')].filter(dolu);
      return adlar.map(yalin);
    };
    const liste = adaylar.filter((el) => tan(el).includes(h));
    return liste.length === 1 ? { el: liste[0] } : liste.length > 1 ? { kod: 'hedef_belirsiz' } : { kod: 'hedef_yok' };
  };
  /** CAPTCHA kutusunun içinde ya da kendisi mi. */
  const captcha = (el) =>
    el.closest(
      '.g-recaptcha, .h-captcha, .cf-turnstile, [class*="captcha" i], [id*="captcha" i], [name*="captcha" i]',
    ) !== null ||
    (el instanceof HTMLIFrameElement &&
      /recaptcha|hcaptcha|turnstile|challenges\.cloudflare/i.test(el.src));
  return { yalin, sozcuklere, gorunur, tanimlar, bul, bulBirebir, captcha };
})();
