// SPDX-License-Identifier: Apache-2.0
// `tikla {hedef}`: tıklanabilir öğeyi bulur, görünür alana kaydırır ve merkezinin koordinatını döner; tıklamayı program
// CDP fare olaylarıyla yapar. Merkezdeki öğe hedefin kendisi ya da içi değilse (üstü örtülü; Mimlet kapsülü de) tıklanmaz.
// CAPTCHA'ya hiçbir zaman tıklanmaz. `kip`: `konum` yalnız hedefi bulup kaydırır ve merkezini döner (imleç oraya süzülür,
// W-071); `tikla` denetler, bekçiyi kurar ve tıklamanın noktasını katmana bildirir (katman o noktaya düşen olayı düğme saymaz).
(function (M, hedef, koken, kip, birebir) {
  'use strict';
  if (koken !== null && location.origin !== koken) return { kod: 'koken_degisti' };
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
  // W-072: izinle yapılan tıklamada yalnız birebir görünen ad (kartta onaylanan ad tıklanan öğenin adıdır).
  const r = birebir === true ? M.bulBirebir(hedef, adaylar, metni) : M.bul(hedef, adaylar, metni);
  if (!r.el) return { kod: r.kod };
  const el = r.el;
  if (M.captcha(el)) return { kod: 'captcha' };
  el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
  const k = el.getBoundingClientRect();
  const x = k.left + k.width / 2;
  const y = k.top + k.height / 2;
  if (kip === 'konum') return { kod: null, x, y };
  const ust = document.elementFromPoint(x, y);
  if (ust === null || !(ust === el || el.contains(ust))) return { kod: 'hedef_ortulu' };
  // Bekçi: tıklama bitene dek (en çok 3 sn) hedefin dışına düşen gerçek fare olayları pencerenin yakalama aşamasında durdurulur;
  // sonuç bu yalıtılmış dünyadaki sözdür (sayfa göremez, değiştiremez).
  const OLAYLAR = ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click', 'auxclick', 'dblclick', 'contextmenu'];
  globalThis.__mimletTikla = new Promise((coz) => {
    let ortulu = false;
    let bitti = false;
    const bitir = (sonuc) => {
      if (bitti) return;
      bitti = true;
      for (const o of OLAYLAR) window.removeEventListener(o, bekci, true);
      coz(sonuc);
    };
    const bekci = (e) => {
      if (!e.isTrusted) return;
      const hedefte = e.target instanceof Node && (e.target === el || el.contains(e.target));
      if (!hedefte || ortulu) {
        ortulu = true;
        e.preventDefault();
        e.stopImmediatePropagation();
        if (e.type === 'click') bitir({ kod: 'hedef_ortulu' });
        return;
      }
      if (e.type === 'click') bitir({ kod: null });
    };
    for (const o of OLAYLAR) window.addEventListener(o, bekci, true);
    setTimeout(() => bitir({ kod: ortulu ? 'hedef_ortulu' : 'tiklanmadi' }), 3000);
  });
  globalThis.__mimletYapayTik = { x, y, son: performance.now() + 3500 };
  return { kod: null, x, y };
});
