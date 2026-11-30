// SPDX-License-Identifier: Apache-2.0
//! `yaz` komutunun hassas veri denetimi (ADR 0010 madde 6, kabul T-7).
//!
//! Mimlet'in doğrulayıcısı (`apps/web/src/vekil/dogrulayici.ts`) aynı kuralları daha ayrıntılı uygular; bu program son
//! katmandır ve alanın kendisine bakar (`js/yaz.js`): parola, tek kullanımlık kod, güvenlik kodu, kart ve kimlik
//! numarası alanına hiçbir karakter yazılmaz. Burada yalnız metin ve alan tanımı (`hedef`) denetlenir:
//! - metinde Luhn'dan geçen 13–19 haneli kart numarası ya da geçerli TC kimlik numarası (harf ve rakam olmayan 1–3
//!   karakterle ayrılmış rakam grupları birlikte denenir);
//! - alan tanımında parola, şifre, PIN, CVV, OTP, kart ya da kimlik numarası gibi sözcükler.

/// Bir karakterin rakam değeri: ASCII, tam genişlikli, Arap-Hint ve Genişletilmiş Arap-Hint rakamları.
fn rakam(c: char) -> Option<u8> {
    let n = c as u32;
    for bas in [0x30, 0xFF10, 0x0660, 0x06F0, 0x0966] {
        if (bas..bas + 10).contains(&n) {
            return Some((n - bas) as u8);
        }
    }
    None
}

/// Görünmeyen biçim karakterleri (sıfır genişlikli boşluk, yumuşak tire, yön işaretleri, BOM).
fn bicim_karakteri(c: char) -> bool {
    matches!(c as u32, 0x00AD | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F | 0xFEFF)
}

fn luhn(r: &[u8]) -> bool {
    let toplam: u32 = r
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| {
            let mut d = u32::from(*d);
            if i % 2 == 1 {
                d *= 2;
                if d > 9 {
                    d -= 9;
                }
            }
            d
        })
        .sum();
    toplam.is_multiple_of(10)
}

/// TC kimlik numarası: 11 hane, ilk hane 0 değil, 10. ve 11. haneler denetim haneleri.
pub fn tc_kimlik_gecerli(d: &[u8]) -> bool {
    if d.len() != 11 || d[0] == 0 {
        return false;
    }
    let tek: i32 = [0, 2, 4, 6, 8].iter().map(|i| i32::from(d[*i])).sum();
    let cift: i32 = [1, 3, 5, 7].iter().map(|i| i32::from(d[*i])).sum();
    if (tek * 7 - cift).rem_euclid(10) != i32::from(d[9]) {
        return false;
    }
    d[..10].iter().map(|x| u32::from(*x)).sum::<u32>() % 10 == u32::from(d[10])
}

/// Metinde kart numarası ya da TC kimlik numarası var mı.
pub fn hassas_rakam_var(metin: &str) -> bool {
    // Rakam dizileri: gruplar arasında harf ve rakam olmayan 1–3 karakter.
    let mut diziler: Vec<Vec<Vec<u8>>> = Vec::new();
    let mut gruplar: Vec<Vec<u8>> = Vec::new();
    let mut grup: Vec<u8> = Vec::new();
    let mut ayrac = 0usize;
    for c in metin.chars().filter(|c| !bicim_karakteri(*c)) {
        if let Some(d) = rakam(c) {
            if ayrac > 3 && !gruplar.is_empty() {
                diziler.push(std::mem::take(&mut gruplar));
            }
            ayrac = 0;
            grup.push(d);
        } else {
            if !grup.is_empty() {
                gruplar.push(std::mem::take(&mut grup));
            }
            if c.is_alphanumeric() {
                if !gruplar.is_empty() {
                    diziler.push(std::mem::take(&mut gruplar));
                }
                ayrac = 0;
            } else {
                ayrac += 1;
            }
        }
    }
    if !grup.is_empty() {
        gruplar.push(grup);
    }
    if !gruplar.is_empty() {
        diziler.push(gruplar);
    }
    diziler.iter().any(|g| {
        (0..g.len()).any(|i| {
            let mut birlesik: Vec<u8> = Vec::new();
            for parca in &g[i..] {
                birlesik.extend_from_slice(parca);
                if birlesik.len() > 19 {
                    break;
                }
                if (birlesik.len() >= 13 && luhn(&birlesik))
                    || (birlesik.len() == 11 && tc_kimlik_gecerli(&birlesik))
                {
                    return true;
                }
            }
            false
        })
    })
}

/// Türkçe harfleri ASCII'ye indirir ve küçük harfe çevirir; harf ve rakam dışı her şey tek boşluk olur.
fn sozcuklere(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut onceki_kucuk = false;
    for c in s.chars().filter(|c| !bicim_karakteri(*c)) {
        // camelCase ayrımı: küçük harften sonra büyük harf.
        if c.is_uppercase() && onceki_kucuk {
            out.push(' ');
        }
        onceki_kucuk = c.is_lowercase();
        let k = match c {
            'ç' | 'Ç' => 'c',
            'ğ' | 'Ğ' => 'g',
            'ı' | 'I' | 'İ' | 'î' | 'Î' => 'i',
            'ö' | 'Ö' => 'o',
            'ş' | 'Ş' => 's',
            'ü' | 'Ü' | 'û' | 'Û' => 'u',
            'â' | 'Â' => 'a',
            c => c.to_ascii_lowercase(),
        };
        if k.is_ascii_alphanumeric() {
            out.push(k);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim().to_string()
}

/// Sözcük olarak aranan hassas alan adları (alan tanımının sözcüklere ayrılmış biçiminde; `js/yaz.js` de bu listeyi alır).
pub const HASSAS_SOZCUK: &[&str] = &[
    "parola",
    "parolasi",
    "parolanizi",
    "sifre",
    "sifresi",
    "sifreniz",
    "sifrenizi",
    "password",
    "passwd",
    "passcode",
    "pwd",
    "pass",
    "pin",
    "cvv",
    "cvv2",
    "cvc",
    "cvc2",
    "csc",
    "otp",
    "2fa",
    "mfa",
    "tckn",
    "captcha",
    "recaptcha",
    "hcaptcha",
];
/// Bitişik biçimde (boşluklar atılmış) aranan uzun öbekler.
pub const HASSAS_OBEK: &[&str] = &[
    "parola",
    "sifre",
    "password",
    "passwd",
    "passcode",
    "guvenlikkodu",
    "securitycode",
    "dogrulamakodu",
    "verificationcode",
    "smskodu",
    "smscode",
    "onaykodu",
    "kartnumara",
    "cardnumber",
    "ccnumber",
    "creditcard",
    "kredikarti",
    "kimliknumara",
    "tckimlik",
    "onetimepassword",
    "onetimecode",
    "onetimepin",
    "tekkullanimlik",
    "captcha",
];

/// Alan tanımı (`hedef` ya da alanın adı, etiketi) hassas bir alanı anlatıyor mu.
pub fn hassas_alan(tanim: &str) -> bool {
    let s = sozcuklere(tanim);
    let bitisik: String = s.chars().filter(|c| *c != ' ').collect();
    s.split(' ').any(|w| HASSAS_SOZCUK.contains(&w)) || HASSAS_OBEK.iter().any(|o| bitisik.contains(o))
}

#[cfg(test)]
mod sinama {
    use super::*;

    #[test]
    fn kart_numarasi() {
        assert!(hassas_rakam_var("4111111111111111"));
        assert!(hassas_rakam_var("4111 1111 1111 1111"));
        assert!(hassas_rakam_var("4111-1111-1111-1111"));
        assert!(hassas_rakam_var("kart: 4111 1111 1111 1111 son"));
        assert!(hassas_rakam_var("4111\u{200b}1111\u{200b}1111\u{200b}1111"));
        assert!(hassas_rakam_var("４１１１１１１１１１１１１１１１"));
        assert!(!hassas_rakam_var("4111111111111112"));
        assert!(!hassas_rakam_var("Sipariş 12345"));
        assert!(!hassas_rakam_var("merhaba dünya"));
    }

    #[test]
    fn tc_kimlik() {
        assert!(hassas_rakam_var("10000000146"));
        assert!(hassas_rakam_var("TC: 100 000 001 46"));
        assert!(!hassas_rakam_var("10000000147"));
        assert!(!hassas_rakam_var("00000000146"));
    }

    #[test]
    fn alan_tanimlari() {
        for t in [
            "Parola",
            "şifre",
            "Şifreniz",
            "password",
            "user_password",
            "newPassword",
            "PIN kodu",
            "CVV",
            "cc-csc",
            "OTP",
            "SMS kodu",
            "Doğrulama kodu",
            "Kart numarası",
            "card number",
            "TC kimlik numarası",
            "g-recaptcha-response",
            "P a s s w o r d",
        ] {
            assert!(hassas_alan(t), "{t}");
        }
        for t in [
            "Ad",
            "E-posta",
            "Arama",
            "Mesajın",
            "kullanıcı adı",
            "Şehir",
            "passage",
            "spinner",
        ] {
            assert!(!hassas_alan(t), "{t}");
        }
    }
}
