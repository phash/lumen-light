//! JS-Zahlensemantik an einer Stelle (Builder-Ruling 2 im N1-Plan), dazu
//! JS-Leerraum (`String.prototype.trim`).
//!
//! Jeder Port nutzt `js::max`/`js::min`, wo TS `Math.max`/`Math.min` aufruft,
//! nie `f64::max` (das ignoriert NaN und behandelt -0/+0 beliebig).

/// `Math.max`: NaN setzt sich durch, +0 ist groesser als -0.
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == b {
        // Nur bei +-0 relevant: die positive Null gewinnt.
        if a.is_sign_positive() { a } else { b }
    } else if a > b {
        a
    } else {
        b
    }
}

/// `Math.min`: NaN setzt sich durch, -0 ist kleiner als +0.
pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == b {
        if a.is_sign_negative() { a } else { b }
    } else if a < b {
        a
    } else {
        b
    }
}

/// `Math.round`: Gleichstand Richtung +Unendlich (-50.5 -> -50), -0 bleibt
/// erhalten, und -0.5 <= x < 0 ergibt -0. `f64::round` rundet dagegen vom
/// Nullpunkt weg und ist deshalb fuer negative Werte falsch.
pub fn round(x: f64) -> f64 {
    if (-0.5..0.0).contains(&x) {
        return -0.0;
    }
    let r = x.floor();
    // x - floor(x) ist fuer |x| < 2^52 exakt, darueber 0.
    if x - r >= 0.5 { r + 1.0 } else { r }
}

/// `Number.prototype.toFixed(digits)` (ECMA-262): Rundung auf dem exakten
/// Binaerwert, bei exaktem Gleichstand das groessere n (0.125 -> "0.13").
/// Ab |x| >= 1e21 wie `String(x)`. `digits` > 100 wirft in JS einen
/// RangeError; hier wird auf 100 begrenzt.
pub fn to_fixed(x: f64, digits: u32) -> String {
    let f = digits.min(100) as usize;
    if !x.is_finite() {
        return fmt_number(x);
    }
    // -0 ist nicht < 0, (-0).toFixed(2) ist also "0.00".
    let (sign, x) = if x < 0.0 { ("-", -x) } else { ("", x) };
    if x >= 1e21 {
        return format!("{sign}{}", fmt_number(x));
    }
    let (int_digits, frac_digits) = exact_decimal(x);
    // n = Ganzzahl aus Vorkommastellen und den ersten f Nachkommastellen.
    let mut n: Vec<u8> = int_digits;
    n.extend((0..f).map(|i| frac_digits.get(i).copied().unwrap_or(0)));
    // Naechste Ziffer >= 5 heisst aufrunden: groesser als die Haelfte, oder
    // exakter Gleichstand (dann das groessere n).
    if frac_digits.get(f).copied().unwrap_or(0) >= 5 {
        let mut i = n.len();
        loop {
            if i == 0 {
                n.insert(0, 1);
                break;
            }
            i -= 1;
            if n[i] == 9 {
                n[i] = 0;
            } else {
                n[i] += 1;
                break;
            }
        }
    }
    // Fuehrende Nullen weg (mindestens eine Vorkommastelle bleibt).
    let lead = n
        .iter()
        .take(n.len().saturating_sub(f + 1))
        .take_while(|&&d| d == 0)
        .count();
    let n = &n[lead..];
    let mut out = String::with_capacity(n.len() + 2);
    out.push_str(sign);
    let split = n.len() - f;
    out.extend(n[..split].iter().map(|&d| char::from(b'0' + d)));
    if f > 0 {
        out.push('.');
        out.extend(n[split..].iter().map(|&d| char::from(b'0' + d)));
    }
    out
}

/// Exakte Dezimaldarstellung eines endlichen x >= 0: (Vorkommaziffern,
/// Nachkommaziffern), Vorkommaziffern ohne fuehrende Nullen (mindestens "0").
fn exact_decimal(x: f64) -> (Vec<u8>, Vec<u8>) {
    let bits = x.to_bits();
    let exp_bits = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    // x = mant * 2^exp
    let (mant, exp) = if exp_bits == 0 {
        (frac, -1074)
    } else {
        (frac | (1u64 << 52), exp_bits - 1075)
    };
    if mant == 0 {
        return (vec![0], Vec::new());
    }
    if exp >= 0 {
        // Ganzzahl; nur fuer x < 1e21 < 2^70 aufgerufen, passt in u128.
        let v = u128::from(mant) << exp;
        return (decimal_digits_u128(v), Vec::new());
    }
    // mant / 2^k = mant * 5^k / 10^k
    let k = (-exp) as usize;
    let mut big = BigDec::from_u64(mant);
    let mut rest = k;
    while rest > 0 {
        let step = rest.min(13); // 5^13 < 2^32
        big.mul_small(5u32.pow(step as u32));
        rest -= step;
    }
    let mut digits = big.to_digits();
    if digits.len() <= k {
        let pad = k + 1 - digits.len();
        digits.splice(0..0, std::iter::repeat_n(0, pad));
    }
    let frac_part = digits.split_off(digits.len() - k);
    (digits, frac_part)
}

fn decimal_digits_u128(mut v: u128) -> Vec<u8> {
    if v == 0 {
        return vec![0];
    }
    let mut out = Vec::new();
    while v > 0 {
        out.push((v % 10) as u8);
        v /= 10;
    }
    out.reverse();
    out
}

/// Minimale Ganzzahl zur Basis 1e9 (Limbs little-endian) fuer `exact_decimal`.
struct BigDec(Vec<u32>);

const LIMB: u64 = 1_000_000_000;

impl BigDec {
    fn from_u64(mut v: u64) -> Self {
        let mut limbs = Vec::new();
        while v > 0 {
            limbs.push((v % LIMB) as u32);
            v /= LIMB;
        }
        BigDec(limbs)
    }

    fn mul_small(&mut self, m: u32) {
        let mut carry = 0u64;
        for limb in &mut self.0 {
            let t = u64::from(*limb) * u64::from(m) + carry;
            *limb = (t % LIMB) as u32;
            carry = t / LIMB;
        }
        while carry > 0 {
            self.0.push((carry % LIMB) as u32);
            carry /= LIMB;
        }
    }

    fn to_digits(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.0.len() * 9);
        for (i, limb) in self.0.iter().rev().enumerate() {
            let s = if i == 0 {
                limb.to_string()
            } else {
                format!("{limb:09}")
            };
            out.extend(s.bytes().map(|b| b - b'0'));
        }
        out
    }
}

/// `String(x)` bzw. ECMA-262 Number::toString(x) zur Basis 10: kuerzeste
/// Rundreise-Ziffern, Exponentialform ab 1e21 und unter 1e-6, -0 -> "0".
pub fn fmt_number(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_owned();
    }
    if x == 0.0 {
        return "0".to_owned();
    }
    if x < 0.0 {
        return format!("-{}", fmt_number(-x));
    }
    if x.is_infinite() {
        return "Infinity".to_owned();
    }
    // `{:e}` liefert die kuerzesten Rundreise-Ziffern, z. B. "1.2345e-7".
    let sci = format!("{x:e}");
    let (mantissa, exp) = sci.split_once('e').expect("LowerExp hat immer ein e");
    let exp: i32 = exp.parse().expect("Exponent ist eine Ganzzahl");
    let digits: String = mantissa.chars().filter(|&c| c != '.').collect();
    let k = digits.len() as i32;
    // x = 0.d1d2...dk * 10^n
    let n = exp + 1;
    if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        let (a, b) = digits.split_at(n as usize);
        format!("{a}.{b}")
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let e = n - 1;
        let e_sign = if e >= 0 { '+' } else { '-' };
        let (first, rest) = digits.split_at(1);
        if rest.is_empty() {
            format!("{first}e{e_sign}{}", e.abs())
        } else {
            format!("{first}.{rest}e{e_sign}{}", e.abs())
        }
    }
}

/// Leerraum im Sinne von JS `String.prototype.trim` (WhiteSpace und
/// LineTerminator). Anders als Rust `char::is_whitespace`: U+FEFF zaehlt,
/// U+0085 nicht.
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// `String.prototype.trim` (Leerraum laut `is_space`), nie `str::trim`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_space)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exakte_dezimalentwicklung_von_0_125() {
        let (int, frac) = exact_decimal(0.125);
        assert_eq!(int, vec![0]);
        // Rest sind Nullen aus der 53-Bit-Mantisse.
        assert_eq!(frac[..3], [1, 2, 5]);
        assert!(frac[3..].iter().all(|&d| d == 0));
        let (int, frac) = exact_decimal(12.0);
        assert_eq!(int, vec![1, 2]);
        assert!(frac.iter().all(|&d| d == 0));
        assert_eq!(exact_decimal(2f64.powi(60)).0.len(), 19);
    }

    #[test]
    fn grosse_stellenzahl_traegt_ueber() {
        assert_eq!(to_fixed(9.995, 2), "9.99"); // 9.995 liegt binaer knapp darunter
        assert_eq!(to_fixed(9.9999, 2), "10.00");
        assert_eq!(to_fixed(0.0, 0), "0");
    }
}
