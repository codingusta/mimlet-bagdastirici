// SPDX-License-Identifier: Apache-2.0
//! Kayıt (ADR 0010 madde 9): sayfa içeriği, ekran görüntüsü, yazılan metin ve adresler diske ve kayda girmez. Konsola
//! yalnız olay türü ve kapalı hata kodu yazılır; kısa Türkçe ve İngilizce durum satırları ayrıca gösterilir. Dosyaya
//! hiçbir şey yazılmaz.

/// Kullanıcıya iki dilde kısa durum satırı.
pub fn durum(tr: &str, en: &str) {
    println!("{tr}\n{en}");
}

/// Olay türü ve kapalı kod (yalnız sabit dizgeler alır: değer, adres ya da metin yazılamaz).
pub fn olay(tur: &'static str, kod: &'static str) {
    eprintln!("olay={tur} kod={kod}");
}
