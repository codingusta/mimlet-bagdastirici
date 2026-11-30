// SPDX-License-Identifier: Apache-2.0
// `tikla {hedef}`: tıklanabilir öğeyi bulur, görünür alana kaydırır ve merkezinin koordinatını döner; tıklamayı program
// CDP fare olaylarıyla yapar. Merkezdeki öğe hedefin kendisi ya da içi değilse (üstü örtülü) tıklanmaz. CAPTCHA'ya
// hiçbir zaman tıklanmaz.
(function (M, hedef) {
  'use strict';
  const SECICI = [
    'a[href]',
    'button',
    'input[type="button"]',
    'input[type="submit"]',
    'input[type="reset"]',
    'input[type="image"]',
    'input[type="checkbox"]',
    'input[type="radio"]',
    '[role="button"]',
    '[role="link"]',
    '[role="tab"]',
    '[role="menuitem"]',
    '[role="checkbox"]',
    '[role="option"]',
    'summary',
    'label',
    'iframe',
  ].join(', ');
  const metni = (el) => [
    el instanceof HTMLElement ? el.innerText : el.textContent,
    el instanceof HTMLInputElement ? el.value : null,
    ...[...el.querySelectorAll('img[alt]')].map((i) => i.getAttribute('alt')),
  ].filter((t) => typeof t === 'string' && t.trim() !== '');
  const adaylar = [...document.querySelectorAll(SECICI)].filter(
    (el) => M.gorunur(el) && !(el.disabled === true),
  );
  const r = M.bul(hedef, adaylar, metni);
  if (!r.el) return { kod: r.kod };
  const el = r.el;
  if (M.captcha(el)) return { kod: 'captcha' };
  el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
  const k = el.getBoundingClientRect();
  const x = k.left + k.width / 2;
  const y = k.top + k.height / 2;
  const ust = document.elementFromPoint(x, y);
  if (ust === null || !(ust === el || el.contains(ust))) return { kod: 'hedef_ortulu' };
  return { kod: null, x, y };
});
