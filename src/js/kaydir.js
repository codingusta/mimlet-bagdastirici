// SPDX-License-Identifier: Apache-2.0
// `kaydir {yon, miktar}`: sayfayı ekran yüksekliğinin %90'ı × miktar kadar kaydırır; yeni dikey konumu döner.
(function (M, yon, miktar) {
  'use strict';
  const adim = Math.round(window.innerHeight * 0.9) * miktar;
  window.scrollBy({ top: yon === 'asagi' ? adim : -adim, left: 0, behavior: 'instant' });
  return { y: Math.round(window.scrollY) };
});
