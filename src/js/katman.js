// SPDX-License-Identifier: Apache-2.0
// Chrome sekmesindeki Mimlet katmanı (ADR 0010 madde 5; W-071): her karakterin kendi renginde imleci ve altında adı (liderde
// taç), bütün karakterler için tek Başlat/Durdur kapsülü.
//
// - Yalnız programın kendi sekmesinde, üst çerçevede ve programın yalıtılmış dünyasında çalışır (sayfanın JavaScript'i bu
//   işlevleri ve kapalı gölge kökü göremez). `Page.addScriptToEvaluateOnNewDocument` ile her yeni belgede yeniden kurulur.
// - Basılan düğme programa iki yoldan gider; program kimlikle tekilleştirir: (1) programın ayrı katman bağlantısındaki bağlama
//   (yalnız bu yalıtılmış dünyaya açılır; anında, bekleyen bir gezinme sırasında da), (2) programın ana bağlantıdan yoklaması
//   (`__mimletKatman.al()`, ~150 ms; katman bağlantısı koparsa da çalışır, güvenlik denetimi G4-2). Durum da yoklamayla verilir
//   (`durum`; sürüm eskiyse). Yoklama 35 sn gelmezse (program yok ya da sayfa donmuş) kapsül kendini kullanılamaz sayar.
// - Sayfa düzenini değiştirmez: tek bir sabit konumlu ana öğe (`pointer-events: none`), içinde kapalı gölge kök. Yalnız kapsül
//   tıklanır; imleçler hiçbir fare olayını tutmaz (`tikla`'nın `elementFromPoint` denetimini engellemez). Stiller CSSOM ile
//   verilir (sayfanın CSP'si engellemez). Sayfa ana öğeyi silerse ya da özniteliklerini değiştirirse geri konur; ana öğe üst
//   katmandadır (`popover`) ve sayfa üst katmana bir şey çıkarınca yeniden üste alınır.
// - Düğme yalnız gerçek kullanıcı tıklamasıyla (`isTrusted`) sayılır; dinleyiciler pencerenin yakalama aşamasında, sayfanın
//   betiklerinden önce kurulur ve kapsüle düşen olaylar (fare, işaretçi, dokunma, klavye, odak) sayfaya hiç ulaşmaz. Programın
//   kendi `tikla`'sının noktasına düşen olay düğme sayılmaz. Başlat yalnız görünürken (IntersectionObserver v2) ve kapsül
//   sağlamken kabul edilir; Durdur her zaman (durdurmak güvenlidir).
// - Ad yalnız `textContent` ile yazılır; yazılan metin hiçbir zaman gösterilmez (yazarken yalnız noktalar).
(function (BAGLAMA) {
  'use strict';
  // Bağlama her çerçevede önce yakalanıp küresel addan silinir (alt çerçevede de kalmaz; güvenlik denetimi G3-6).
  const ilkBildirim = globalThis[BAGLAMA];
  try {
    delete globalThis[BAGLAMA];
  } catch {
    // silinemezse de yalnız bu yalıtılmış dünyada görünür
  }
  if (window !== window.top) return;
  // Katman bu belgede zaten kurulu (betik iki oturumdan kurulur ya da katman bağlantısı yeniden kuruldu): bağlama ona verilir.
  if (globalThis.__mimletKatman !== undefined) {
    if (typeof ilkBildirim === 'function') globalThis.__mimletKatman.baglama(ilkBildirim);
    return;
  }
  let bildirim = typeof ilkBildirim === 'function' ? ilkBildirim : null;
  /** Basılan düğmeler (`ad:kimlik`; program `al()` ile de okur, kimlikle tekilleştirir). */
  const BELGE = crypto.randomUUID().slice(0, 8);
  let sayac = 0;
  const basmalar = [];
  const bildir = (ad) => {
    sayac += 1;
    const b = `${ad}:${BELGE}-${sayac}`;
    if (basmalar.length < 16) basmalar.push(b);
    try {
      bildirim?.(b);
    } catch {
      // bağlama koptuysa yoklama iletir
    }
  };

  const METIN = {
    tr: {
      kapsul: 'Mimlet karakterleri',
      calisiyor: 'Çalışıyor',
      durduruldu: 'Durduruldu',
      hazir: 'Hazır',
      durdur: 'Durdur',
      baslat: 'Başlat',
      durdurEtiket: 'Durdur: bütün karakterlerin işini durdur',
      baslatEtiket: 'Başlat: durdurulan görevi kaldığı yerden sürdür',
      lider: 'lider',
      yaziyor: 'yazıyor',
      sorun: "Durdur'u Mimlet'te kullan",
    },
    en: {
      kapsul: 'Mimlet characters',
      calisiyor: 'Running',
      durduruldu: 'Stopped',
      hazir: 'Ready',
      durdur: 'Stop',
      baslat: 'Start',
      durdurEtiket: 'Stop: stop all characters',
      baslatEtiket: 'Start: resume the stopped task from where it left off',
      lider: 'leader',
      yaziyor: 'typing',
      sorun: 'Use Stop in Mimlet',
    },
  };
  /** Süzülme süresi, tarama süresi, boşta kalma süresi (ms) ve çakışan haplar arasındaki kayma (px). */
  const SURE = 350;
  const TARA_SURE = 1600;
  const BOS_SURE = 10_000;
  const KAYMA = 18;
  const KOYU = '#14161a';
  const SVG = 'http://www.w3.org/2000/svg';

  const CSS = `
:host { all: initial; }
* { box-sizing: border-box; }
.imlecler { position: fixed; inset: 0; pointer-events: none; overflow: hidden; }
.imlec { position: absolute; left: 0; top: 0; pointer-events: none; will-change: transform;
  transition: transform ${SURE}ms cubic-bezier(.2,.7,.2,1), opacity 400ms ease; }
.imlec.bos { opacity: .6; }
.ok { position: absolute; left: 0; top: 0; width: 22px; height: 28px; overflow: visible;
  filter: drop-shadow(0 1px 2px rgba(0,0,0,.35)); }
.hap { position: absolute; left: 14px; top: 25px; display: inline-flex; align-items: center; gap: 4px; max-width: 240px;
  padding: 2px 8px; border-radius: 999px; white-space: nowrap; overflow: hidden;
  font: 700 12px/16px system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; letter-spacing: .01em;
  box-shadow: 0 1px 3px rgba(0,0,0,.30); transition: transform 200ms ease; }
.ad { overflow: hidden; text-overflow: ellipsis; }
.tac { flex: none; width: 13px; height: 11px; overflow: visible; }
.noktalar { display: none; gap: 2px; margin-left: 1px; }
.hap.yaziyor .noktalar { display: inline-flex; }
.noktalar i { width: 3px; height: 3px; border-radius: 50%; background: currentColor; animation: nokta 900ms infinite ease-in-out; }
.noktalar i:nth-child(2) { animation-delay: 150ms; }
.noktalar i:nth-child(3) { animation-delay: 300ms; }
@keyframes nokta { 0%, 80%, 100% { opacity: .25; } 40% { opacity: 1; } }
.halka { position: absolute; left: -14px; top: -14px; width: 28px; height: 28px; border-radius: 50%; border: 3px solid;
  pointer-events: none; animation: halka 480ms ease-out forwards; }
@keyframes halka { from { transform: scale(.35); opacity: .95; } to { transform: scale(1.6); opacity: 0; } }
.kapsul { position: fixed; left: 50%; bottom: 20px; transform: translateX(-50%); display: flex; align-items: center; gap: 10px;
  min-height: 44px; padding: 6px 6px 6px 16px; border-radius: 999px; pointer-events: auto; user-select: none;
  background: rgba(20,22,26,.86);
  box-shadow: 0 8px 28px rgba(0,0,0,.28), inset 0 0 0 1px rgba(255,255,255,.09);
  color: #f4f5f7; font: 600 13px/1.2 system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; white-space: nowrap; }
.marka { font-weight: 700; letter-spacing: .01em; }
.durum { display: inline-flex; align-items: center; gap: 7px; color: rgba(244,245,247,.86); font-weight: 500; }
.nokta { width: 8px; height: 8px; border-radius: 50%; background: #8e8e93; }
.kapsul[data-hal="calisiyor"] .nokta { background: #30d158; box-shadow: 0 0 0 3px rgba(48,209,88,.22); }
.kapsul[data-hal="durduruldu"] .nokta { background: #ffb340; box-shadow: 0 0 0 3px rgba(255,179,64,.22); }
.kapsul[data-sorun="1"] .nokta { background: #ff6961; box-shadow: 0 0 0 3px rgba(255,105,97,.25); }
.kapsul[data-sorun="1"] .durum { color: #ffd9d6; }
.ayrac { width: 1px; height: 22px; background: rgba(255,255,255,.14); margin: 0 2px; }
.dugmeler { display: flex; gap: 6px; }
button { all: unset; box-sizing: border-box; display: inline-flex; align-items: center; justify-content: center; gap: 7px;
  min-width: 32px; min-height: 32px; padding: 0 14px; border-radius: 999px; cursor: pointer;
  font: 600 13px/1 system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; color: #14161a; background: #f4f5f7;
  transition: background 120ms ease, opacity 120ms ease; }
button:hover { background: #ffffff; }
button:disabled { cursor: default; color: rgba(244,245,247,.42); background: rgba(255,255,255,.06); }
button:focus-visible { outline: 2px solid #8ab4ff; outline-offset: 2px; }
button svg { width: 12px; height: 12px; flex: none; }
@media (prefers-reduced-motion: reduce) {
  .imlec, .hap, button { transition: none; }
  .noktalar i { animation: none; opacity: .8; }
  .halka { animation: none; opacity: .9; }
}`;

  // --- Olay bekçisi: sayfanın betiklerinden önce kurulur ---------------------------------------------------------------
  let host = null;
  let kok = null;
  // Kapsüle düşen her olay sayfadan saklanır (zamanlama ve nişan bilgisi de; güvenlik denetimi G4-4).
  const KORUNAN = [
    'pointerdown',
    'pointerup',
    'pointercancel',
    'pointermove',
    'pointerrawupdate',
    'pointerover',
    'pointerout',
    'pointerenter',
    'pointerleave',
    'gotpointercapture',
    'lostpointercapture',
    'mousedown',
    'mouseup',
    'mousemove',
    'mouseover',
    'mouseout',
    'mouseenter',
    'mouseleave',
    'click',
    'dblclick',
    'auxclick',
    'contextmenu',
    'touchstart',
    'touchmove',
    'touchend',
    'touchcancel',
    'keydown',
    'keyup',
    'keypress',
    'focusin',
    'focusout',
  ];
  const yapayTik = (e) => {
    // Programın kendi `tikla`'sı (CDP fare olayı da `isTrusted`'tır) düğme sayılmaz.
    const y = globalThis.__mimletYapayTik;
    return (
      y !== undefined &&
      performance.now() < y.son &&
      Math.abs(e.clientX - y.x) < 3 &&
      Math.abs(e.clientY - y.y) < 3
    );
  };
  const icinde = (d, x, y) => {
    if (d === null) return false;
    const r = d.getBoundingClientRect();
    return r.width > 0 && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
  };
  const bekci = (e) => {
    if (host === null) return;
    if (e.target !== host) {
      // Kapsülün düğmesinin üstüne düşen ama ana öğeye gitmeyen gerçek tıklama: kapsülü bir şey örtüyor (G4-1). Sayfaya gitmez;
      // Durdur'un yerindeyse Durdur sayılır (durdurmak güvenlidir), kapsül bir süre kullanılamaz sayılır.
      if (e.type === 'click' && e.isTrusted && !yapayTik(e)) {
        const durdurda = icinde(dugmeDurdur, e.clientX, e.clientY);
        if (durdurda || icinde(dugmeBaslat, e.clientX, e.clientY)) {
          e.stopImmediatePropagation();
          e.preventDefault();
          ortuTasti = performance.now();
          if (durdurda && son?.durdur_acik === true) bildir('durdur');
          saglikDenetle();
        }
      }
      return;
    }
    // Kapsüle düşen olay sayfaya (ve `tikla`'nın bekçisine) ulaşmaz.
    e.stopImmediatePropagation();
    if (e.type !== 'click' || !e.isTrusted || yapayTik(e)) return;
    const el = e.detail === 0 ? kok.activeElement : kok.elementFromPoint(e.clientX, e.clientY);
    const d = el instanceof Element ? el.closest('button[data-dugme]') : null;
    if (d === null || d.disabled) return;
    const ad = d.getAttribute('data-dugme');
    if (ad === 'durdur') bildir('durdur');
    // Başlat yalnız görünürken ve kapsül sağlamken (görünmez örtüyle bastırılamaz; G4-3).
    else if (ad === 'baslat' && gorunur.baslat === true && sorunBul() === null) bildir('baslat');
  };
  // `document.open` penceredeki ve belgedeki bütün dinleyicileri siler (güvenlik denetimi G3-1): her denetimde nöbetçi bir olayla
  // anlaşılır; dinleyiciler yeniden kurulur ama artık sayfanınkilerden sonradır, kapsül bu belge boyunca kullanılamaz sayılır.
  const NOBET = `mimlet-nobet-${crypto.randomUUID()}`;
  let nobetGeldi = false;
  let belgeBozuk = false;
  const dinleyicileriKur = () => {
    for (const o of KORUNAN)
      window.addEventListener(o, bekci, o.startsWith('touch') ? { capture: true, passive: true } : true);
    window.addEventListener(NOBET, () => {
      nobetGeldi = true;
    });
    window.addEventListener('resize', boyutDegisti);
    // Pencerenin yakalama aşamasında (sayfa durduramaz; G4-1).
    window.addEventListener('toggle', ustAcildi, true);
    // `documentElement` henüz yoksa (belgenin en başı) gelince yerleştirilir.
    document.addEventListener('readystatechange', () => yerlestir(), true);
  };
  dinleyicileriKur();
  const nobetDenetle = () => {
    nobetGeldi = false;
    window.dispatchEvent(new Event(NOBET));
    if (!nobetGeldi) {
      belgeBozuk = true;
      dinleyicileriKur();
    }
  };

  // --- Yapı ------------------------------------------------------------------------------------------------------------
  const yeni = (ad, sinif) => {
    const e = document.createElement(ad);
    if (sinif) e.className = sinif;
    return e;
  };
  const svg = (ad, oz) => {
    const e = document.createElementNS(SVG, ad);
    for (const [k, v] of Object.entries(oz)) e.setAttribute(k, v);
    return e;
  };
  const okSvg = () => {
    const s = svg('svg', { class: 'ok', viewBox: '0 0 22 28', width: '22', height: '28', 'aria-hidden': 'true' });
    s.append(
      svg('path', {
        d: 'M3 2 L3 22.6 L8.3 17.7 L11.7 25.9 L15.3 24.4 L11.9 16.4 L19.2 16.4 Z',
        'stroke-width': '2',
        'stroke-linejoin': 'round',
        stroke: KOYU,
      }),
    );
    return s;
  };
  const tacSvg = () => {
    const s = svg('svg', { class: 'tac', viewBox: '0 0 13 11', width: '13', height: '11', 'aria-hidden': 'true' });
    s.append(
      svg('path', {
        d: 'M1.2 9.6 L1.6 3.2 L4.4 5.8 L6.5 1.3 L8.6 5.8 L11.4 3.2 L11.8 9.6 Z',
        fill: '#F6C531',
        stroke: KOYU,
        'stroke-width': '1.1',
        'stroke-linejoin': 'round',
      }),
    );
    return s;
  };
  const simge = (tur) => {
    const s = svg('svg', { viewBox: '0 0 12 12', 'aria-hidden': 'true' });
    s.append(
      tur === 'durdur'
        ? svg('rect', { x: '1.5', y: '1.5', width: '9', height: '9', rx: '1.6', fill: 'currentColor' })
        : svg('path', { d: 'M3 1.6 L10.4 6 L3 10.4 Z', fill: 'currentColor', 'stroke-linejoin': 'round' }),
    );
    return s;
  };

  let imlecKatmani = null;
  let kapsul = null;
  let dugmeDurdur = null;
  let dugmeBaslat = null;
  let durumMetni = null;
  let beklenenStil = '';
  /** Sayfanın kökündeki `zoom`'un tersi (kapsül ve imleçler her zaman gerçek boyutunda; G3-1). */
  let zoom = 1;
  /** Kapsül kullanılamıyorsa nedeni (kapalı kod), değilse `null`. */
  let sorun = null;
  /** IntersectionObserver v2'nin son görünürlük kaydı (bilinmiyorsa `null`). */
  const gorunur = { durdur: null, baslat: null };
  let gorunurlukGozcusu = null;
  /** Kapsülün örtüldüğü son an (5 sn kullanılamaz sayılır) ve programın son yoklaması. */
  let ortuTasti = -Infinity;
  let sonOkuma = -Infinity;
  const HOST_STILI =
    'all: initial !important; display: block !important; position: fixed !important; inset: 0 !important; ' +
    'width: 100vw !important; height: 100vh !important; max-width: none !important; max-height: none !important; ' +
    'margin: 0 !important; padding: 0 !important; border: 0 !important; background: transparent !important; ' +
    'overflow: visible !important; pointer-events: none !important; z-index: 2147483647 !important; ' +
    'visibility: visible !important; opacity: 1 !important; transform: none !important; filter: none !important; ' +
    'clip-path: none !important; contain: none !important; color-scheme: normal !important;';

  const kur = () => {
    if (host !== null) return;
    host = document.createElement('div');
    kok = host.attachShadow({ mode: 'closed' });
    const sayfa = new CSSStyleSheet();
    sayfa.replaceSync(CSS);
    kok.adoptedStyleSheets = [sayfa];
    imlecKatmani = yeni('div', 'imlecler');
    kapsul = yeni('div', 'kapsul');
    kapsul.setAttribute('role', 'toolbar');
    const marka = yeni('span', 'marka');
    marka.textContent = 'Mimlet';
    const durum = yeni('span', 'durum');
    durum.setAttribute('role', 'status');
    durum.setAttribute('aria-live', 'polite');
    durumMetni = yeni('span', 'durum-metni');
    durum.append(yeni('span', 'nokta'), durumMetni);
    const ayrac = yeni('span', 'ayrac');
    ayrac.setAttribute('aria-hidden', 'true');
    const dugmeler = yeni('div', 'dugmeler');
    dugmeDurdur = yeni('button', 'durdur');
    dugmeDurdur.type = 'button';
    dugmeDurdur.setAttribute('data-dugme', 'durdur');
    dugmeDurdur.append(simge('durdur'), yeni('span', 'etiket'));
    dugmeBaslat = yeni('button', 'baslat');
    dugmeBaslat.type = 'button';
    dugmeBaslat.setAttribute('data-dugme', 'baslat');
    dugmeBaslat.append(simge('baslat'), yeni('span', 'etiket'));
    dugmeler.append(dugmeDurdur, dugmeBaslat);
    kapsul.append(marka, durum, ayrac, dugmeler);
    kok.append(imlecKatmani, kapsul);
    host.setAttribute('popover', 'manual');
    stilUygula();
    yerlestir();
    gozcu.observe(document, { childList: true });
    if (document.documentElement) gozcu.observe(document.documentElement, { childList: true });
    gozcu.observe(host, { attributes: true });
    ustGozcu.observe(document, { subtree: true, attributes: true, attributeFilter: ['open'] });
    // Görünürlük (IntersectionObserver v2): üstüne çizilen saydam ya da `pointer-events: none` örtüyü de görür (G4-3). Kapsülde
    // `backdrop-filter` yoktur: Chromium onu görünürlüğü bozan etki sayar (denendi).
    try {
      gorunurlukGozcusu = new IntersectionObserver(
        (kayitlar) => {
          for (const k of kayitlar) {
            if (k.target === dugmeDurdur) gorunur.durdur = k.isVisible === true;
            else if (k.target === dugmeBaslat) gorunur.baslat = k.isVisible === true;
          }
          saglikDenetle();
        },
        { trackVisibility: true, delay: 100 },
      );
      gorunurlukGozcusu.observe(dugmeDurdur);
      gorunurlukGozcusu.observe(dugmeBaslat);
    } catch {
      // görünürlük izlenemiyorsa Başlat kabul edilmez (gorunur.baslat null kalır)
    }
    sonOkuma = performance.now();
    bosSayaci = setInterval(bosDenetle, 1000);
    saglikSayaci = setInterval(saglikDenetle, 200);
  };
  let saglikSayaci = null;

  const stilUygula = () => {
    host.style.cssText = `${HOST_STILI} zoom: ${zoom} !important;`;
    beklenenStil = host.style.cssText;
    gozcu.takeRecords();
  };

  /** Ana öğe belgede değilse geri koyar ve üst katmana alır. */
  const yerlestir = () => {
    if (host === null) return;
    const ust = document.documentElement;
    if (ust === null) return;
    if (host.parentNode !== ust) ust.appendChild(host);
    try {
      if (!host.matches(':popover-open')) host.showPopover();
    } catch {
      // belge etkin değil
    }
  };

  // Sayfanın ana öğeye dokunması: geri koyma ve öznitelikleri onarma (saniyede en çok 60 kez; sayfa kavga ederse bir süre durur).
  let onarim = 0;
  let onarimPenceresi = 0;
  const onarabilir = () => {
    const t = performance.now();
    if (t - onarimPenceresi > 1000) {
      onarimPenceresi = t;
      onarim = 0;
    }
    onarim += 1;
    if (onarim > 60) onarimTasti = t;
    return onarim <= 60;
  };
  let onarimTasti = -Infinity;
  const onar = () => {
    if (host === null || !onarabilir()) return;
    for (const a of [...host.attributes]) if (a.name !== 'popover' && a.name !== 'style') host.removeAttribute(a.name);
    if (host.getAttribute('popover') !== 'manual') host.setAttribute('popover', 'manual');
    if (host.style.cssText !== beklenenStil) stilUygula();
    yerlestir();
    gozcu.takeRecords();
  };
  const gozcu = new MutationObserver(() => {
    if (host === null) return;
    if (document.documentElement) gozcu.observe(document.documentElement, { childList: true });
    const bozuk =
      host.parentNode !== document.documentElement ||
      host.attributes.length !== 2 ||
      host.getAttribute('popover') !== 'manual' ||
      host.style.cssText !== beklenenStil;
    if (bozuk) onar();
  });

  // Üst katman: sayfa bir açılır öğe ya da iletişim kutusu açınca katman yeniden üste alınır (saniyede en çok 20 kez).
  let ustSayisi = 0;
  let ustPenceresi = 0;
  const ustAl = () => {
    if (host === null || !host.isConnected) return;
    const t = performance.now();
    if (t - ustPenceresi > 1000) {
      ustPenceresi = t;
      ustSayisi = 0;
    }
    ustSayisi += 1;
    if (ustSayisi > 20) return;
    try {
      if (host.matches(':popover-open')) host.hidePopover();
      host.showPopover();
    } catch {
      // belge etkin değil
    }
  };
  const ustGozcu = new MutationObserver((kayitlar) => {
    if (kayitlar.some((k) => k.target !== host && k.target instanceof Element && k.target.hasAttribute('open')))
      queueMicrotask(ustAl);
  });
  function ustAcildi(e) {
    if (host !== null && e.target !== host && e.newState === 'open') queueMicrotask(ustAl);
  }

  // --- Kendini denetleme (G3-1) ----------------------------------------------------------------------------------------
  // Sayfa kapsülü etkisiz kılabilir (kökte `inert`, modal iletişim kutusu, tam ekran, `document.open`, düğmeleri örtme ya da
  // küçültme, onarım kavgası). Kapsül her saniye ve her durumda kendini sınar; kullanılamıyorsa düğmeler devre dışı kalır,
  // kapsülde "Durdur'u Mimlet'te kullan" yazar ve programa bildirilir (kayıt). Kökteki `zoom` tersiyle dengelenir; tam ekran
  // kapatılır.
  const zoomDuzelt = () => {
    if (host === null || document.documentElement === null) return;
    const z = Number.parseFloat(getComputedStyle(document.documentElement).zoom) || 1;
    const hedef = sinirla(1 / z, 0.02, 50);
    if (Math.abs(hedef - zoom) < 1e-6) return;
    zoom = hedef;
    stilUygula();
  };
  const sorunBul = () => {
    if (host === null || !host.isConnected) return 'yerinde_degil';
    if (belgeBozuk) return 'belge';
    if (document.documentElement?.inert === true) return 'etkisiz';
    if (document.fullscreenElement !== null) {
      document.exitFullscreen().catch(() => undefined);
      return 'tam_ekran';
    }
    if (document.querySelector(':modal') !== null) return 'modal';
    if (performance.now() - onarimTasti < 2000) return 'onarim';
    if (performance.now() - ortuTasti < 5000) return 'ortulu';
    if (performance.now() - sonOkuma > 35_000) return 'baglanti';
    if (gorunur.durdur === false || gorunur.baslat === false) return 'gorunmuyor';
    for (const d of [dugmeDurdur, dugmeBaslat]) {
      const r = d.getBoundingClientRect();
      if (r.width < 24 || r.height < 24) return 'kucuk';
      const e = kok.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      if (!(e instanceof Element) || !d.contains(e)) return 'ortulu';
    }
    return null;
  };
  const saglikDenetle = () => {
    if (host === null) return;
    nobetDenetle();
    zoomDuzelt();
    const s = sorunBul();
    // Örtü görüldü: yeniden üste alınır ama kapsül 5 sn kullanılamaz sayılır (sayfa hemen yeniden örtebilir; G4-1).
    if (s === 'ortulu' && performance.now() - ortuTasti >= 5000) {
      ortuTasti = performance.now();
      ustAl();
    }
    if (s === sorun) return;
    sorun = s;
    if (son !== null) kapsuluCiz(son);
  };

  // --- İmleçler --------------------------------------------------------------------------------------------------------
  /** id → {kap, hap, ad, tac, x, y, fx, fy, son, zaman} */
  const imlecler = new Map();
  let sira = [];
  let bosSayaci = null;
  const azHareket = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
  const sinirla = (v, a, b) => Math.min(Math.max(v, a), b);

  const imlecKur = () => {
    const kap = yeni('div', 'imlec');
    kap.setAttribute('aria-hidden', 'true');
    const hap = yeni('div', 'hap');
    const tac = tacSvg();
    const ad = yeni('span', 'ad');
    const noktalar = yeni('span', 'noktalar');
    noktalar.append(yeni('i'), yeni('i'), yeni('i'));
    hap.append(tac, ad, noktalar);
    kap.append(okSvg(), hap);
    imlecKatmani.append(kap);
    return { kap, hap, ad, tac, ok: kap.firstChild, x: 0, y: 0, fx: null, fy: null, son: performance.now(), zaman: null, yazma: null };
  };

  /** İmleci (x, y)'ye götürür: ucu tam noktadadır. */
  const tasi = (i, x, y, sure, egri) => {
    const w = innerWidth;
    const h = innerHeight;
    // Ucu görünür alanda kalır; hedefin noktası ucun noktasıdır (kırpılmaz).
    i.x = sinirla(x, 0, Math.max(0, w - 1));
    i.y = sinirla(y, 0, Math.max(0, h - 1));
    i.fx = w > 0 ? i.x / w : 0;
    i.fy = h > 0 ? i.y / h : 0;
    i.kap.style.transition =
      sure === 0 ? 'none' : `transform ${sure}ms ${egri ?? 'cubic-bezier(.2,.7,.2,1)'}, opacity 400ms ease`;
    i.kap.style.transform = `translate(${i.x - 3}px, ${i.y - 2}px)`;
    i.son = performance.now();
    i.kap.classList.remove('bos');
    cakisma();
  };

  /** Çakışan haplar: sıradaki hap 18 px aşağı kayar (çakışma kalmayana dek). */
  const cakisma = () => {
    const kutular = [];
    for (const id of sira) {
      const i = imlecler.get(id);
      if (i === undefined) continue;
      const g = i.hap.offsetWidth || 60;
      const y = i.hap.offsetHeight || 20;
      let kayma = 0;
      const kutu = () => ({ x: i.x + 11, y: i.y + 23 + kayma, g, y2: y });
      const ust = (a, b) => a.x < b.x + b.g && b.x < a.x + a.g && a.y < b.y + b.y2 && b.y < a.y + a.y2;
      for (let n = 0; n < 32 && kutular.some((b) => ust(kutu(), b)); n++) kayma += KAYMA;
      kutular.push(kutu());
      i.hap.style.transform = kayma === 0 ? '' : `translateY(${kayma}px)`;
    }
  };

  const bosDenetle = () => {
    const t = performance.now();
    for (const i of imlecler.values()) if (t - i.son > BOS_SURE) i.kap.classList.add('bos');
  };

  const parkYeri = (n) => [Math.max(24, innerWidth - 170), 96 + n * 60];

  const imlecleriGuncelle = (liste, konumlar, m) => {
    const yeniSira = [];
    liste.forEach((k, n) => {
      if (typeof k?.id !== 'string') return;
      let i = imlecler.get(k.id);
      const ilk = i === undefined;
      if (ilk) {
        i = imlecKur();
        imlecler.set(k.id, i);
      }
      i.ad.textContent = String(k.ad ?? '');
      i.hap.style.background = String(k.renk ?? '#888888');
      i.hap.style.color = String(k.yazi ?? '#ffffff');
      i.ok.firstChild.setAttribute('fill', String(k.renk ?? '#888888'));
      i.tac.style.display = k.lider === true ? '' : 'none';
      i.lider = k.lider === true;
      i.renk = String(k.renk ?? '');
      i.yazi = String(k.yazi ?? '');
      i.hap.setAttribute('title', k.lider === true ? `${k.ad} · ${m.lider}` : String(k.ad ?? ''));
      if (ilk) {
        const kayitli = konumlar?.[k.id];
        const [x, y] =
          Array.isArray(kayitli) && kayitli.length === 2
            ? [Number(kayitli[0]) * innerWidth, Number(kayitli[1]) * innerHeight]
            : parkYeri(n);
        tasi(i, x, y, 0);
      }
      yeniSira.push(k.id);
    });
    for (const [id, i] of imlecler) {
      if (!yeniSira.includes(id)) {
        i.kap.remove();
        imlecler.delete(id);
      }
    }
    sira = yeniSira;
    cakisma();
  };

  function boyutDegisti() {
    for (const i of imlecler.values()) if (i.fx !== null) tasi(i, i.fx * innerWidth, i.fy * innerHeight, 0);
  }

  // --- Durum -----------------------------------------------------------------------------------------------------------
  let surum = -1;
  let son = null;

  const kaldir = () => {
    gozcu.disconnect();
    ustGozcu.disconnect();
    if (bosSayaci !== null) clearInterval(bosSayaci);
    bosSayaci = null;
    if (saglikSayaci !== null) clearInterval(saglikSayaci);
    saglikSayaci = null;
    gorunurlukGozcusu?.disconnect();
    gorunurlukGozcusu = null;
    gorunur.durdur = null;
    gorunur.baslat = null;
    for (const i of imlecler.values()) {
      clearTimeout(i.zaman);
      clearTimeout(i.yazma);
    }
    imlecler.clear();
    sira = [];
    sorun = null;
    const h = host;
    host = null;
    kok = null;
    if (h !== null) {
      try {
        if (h.matches(':popover-open')) h.hidePopover();
      } catch {
        // belge etkin değil
      }
      h.remove();
    }
  };

  const durum = (s) => {
    if (typeof s !== 'object' || s === null || typeof s.surum !== 'number' || !(s.surum > surum)) return;
    surum = s.surum;
    son = s;
    if (s.bagli !== true) {
      kaldir();
      return;
    }
    kur();
    kapsuluCiz(s);
    imlecleriGuncelle(Array.isArray(s.karakterler) ? s.karakterler : [], s.konumlar, METIN[s.dil] ?? METIN.tr);
    saglikDenetle();
  };

  const kapsuluCiz = (s) => {
    const m = METIN[s.dil] ?? METIN.tr;
    const hal = s.hal === 'calisiyor' || s.hal === 'durduruldu' ? s.hal : 'hazir';
    kapsul.setAttribute('aria-label', m.kapsul);
    kapsul.setAttribute('data-hal', hal);
    kapsul.setAttribute('data-sorun', sorun === null ? '0' : '1');
    durumMetni.textContent = sorun === null ? m[hal] : m.sorun;
    dugmeDurdur.lastChild.textContent = m.durdur;
    dugmeDurdur.setAttribute('aria-label', m.durdurEtiket);
    // Durdur'u yalnız programın hali kapatır: kapsüle ulaşan gerçek tıklama her zaman durdurabilir (G4-5).
    dugmeDurdur.disabled = s.durdur_acik !== true;
    dugmeBaslat.lastChild.textContent = m.baslat;
    dugmeBaslat.setAttribute('aria-label', m.baslatEtiket);
    dugmeBaslat.disabled = sorun !== null || s.baslat_acik !== true;
  };

  /** Eylemden önce imleci hedefe süzer; `{sure, fx, fy}` döner (program `sure` kadar bekler). */
  const git = (id, tur, x, y, aninda) => {
    const i = imlecler.get(id);
    if (i === undefined) return null;
    clearTimeout(i.zaman);
    const w = innerWidth;
    const h = innerHeight;
    let hx = Number(x);
    let hy = Number(y);
    if (tur === 'ac') [hx, hy] = [w / 2, 56];
    else if (tur === 'kaydir') [hx, hy] = [w - 56, h / 2];
    if (!Number.isFinite(hx) || !Number.isFinite(hy)) return null;
    const sure = aninda === true || azHareket() ? 0 : SURE;
    tasi(i, hx, hy, sure);
    return { sure, fx: i.fx, fy: i.fy };
  };

  /** `oku`: imleç görünen içerikte yavaşça aşağı tarar (beklenmez). */
  const tara = (id) => {
    const i = imlecler.get(id);
    if (i === undefined) return null;
    clearTimeout(i.zaman);
    const x = innerWidth * 0.32;
    if (azHareket()) {
      tasi(i, x, innerHeight * 0.5, 0);
      return { fx: i.fx, fy: i.fy };
    }
    tasi(i, x, innerHeight * 0.18, SURE);
    i.zaman = setTimeout(() => tasi(i, x, innerHeight * 0.82, TARA_SURE, 'linear'), SURE);
    return { fx: i.fx, fy: innerHeight > 0 ? 0.82 : 0 };
  };

  /** Tıklama anında imlecin ucunda karakterin renginde halka. */
  const halka = (id) => {
    const i = imlecler.get(id);
    if (i === undefined) return;
    const h = yeni('div', 'halka');
    h.style.borderColor = i.renk;
    i.kap.append(h);
    setTimeout(() => h.remove(), azHareket() ? 300 : 520);
  };

  /** Yazarken hapta noktalar (`ms` sonra kalkar). Yazılan metin gösterilmez. */
  const yaziyor = (id, ms) => {
    const i = imlecler.get(id);
    if (i === undefined) return;
    clearTimeout(i.yazma);
    i.hap.classList.add('yaziyor');
    i.yazma = setTimeout(() => i.hap.classList.remove('yaziyor'), Math.min(Math.max(Number(ms) || 0, 0), 5000));
  };

  /** Sınama ve gösterim için: kapsülün düğmelerinin konumu ve imleçlerin durumu (yalnız bu yalıtılmış dünyada). */
  const bilgi = () => {
    const kutu = (e) => {
      if (e === null) return null;
      const r = e.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2, g: r.width, y2: r.height };
    };
    return {
      bagli: host !== null && host.isConnected,
      gorunur: host !== null && getComputedStyle(host).display !== 'none' && getComputedStyle(host).visibility !== 'hidden',
      ustKatman: host !== null && host.matches(':popover-open'),
      sorun,
      gorunurluk: { ...gorunur },
      metin: kok?.textContent ?? '',
      hal: kapsul?.getAttribute('data-hal') ?? null,
      durumMetni: durumMetni?.textContent ?? null,
      durdur: dugmeDurdur === null ? null : { ...kutu(dugmeDurdur), acik: !dugmeDurdur.disabled, metin: dugmeDurdur.textContent },
      baslat: dugmeBaslat === null ? null : { ...kutu(dugmeBaslat), acik: !dugmeBaslat.disabled, metin: dugmeBaslat.textContent },
      kapsul: kutu(kapsul),
      imlecler: sira.map((id) => {
        const i = imlecler.get(id);
        const hap = i.hap.getBoundingClientRect();
        return {
          id,
          ad: i.ad.textContent,
          renk: i.renk,
          yazi: i.yazi,
          lider: i.lider,
          tac: i.tac.style.display !== 'none',
          x: i.x,
          y: i.y,
          bos: i.kap.classList.contains('bos'),
          yaziyor: i.hap.classList.contains('yaziyor'),
          hap: { x: hap.left, y: hap.top, g: hap.width, y2: hap.height },
        };
      }),
    };
  };

  Object.defineProperty(globalThis, '__mimletKatman', {
    value: Object.freeze({
      durum,
      git,
      tara,
      halka,
      yaziyor,
      bilgi,
      // Programın yoklaması: basılan düğmeler, katmanın durum sürümü ve sorunu (yalnız bu yalıtılmış dünyadan çağrılabilir).
      al: () => {
        sonOkuma = performance.now();
        return { surum, basmalar: basmalar.splice(0), sorun };
      },
      surumu: () => surum,
      // Programın katman bağlantısı yeniden kurulunca yeni bağlama.
      baglama: (fn) => {
        if (typeof fn === 'function') bildirim = fn;
      },
    }),
    writable: false,
    configurable: false,
    enumerable: false,
  });
});
