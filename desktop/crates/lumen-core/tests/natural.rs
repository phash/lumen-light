//! Natuerliche Sortierung und Sortierschluessel `name_key` (Plan N6 Task 3,
//! Spec A9/A49): `natural_key(a).cmp(&natural_key(b))` == `natural_cmp(a, b)`.

use std::cmp::Ordering;

use lumen_core::util::natural::{natural_cmp, natural_key};

#[test]
fn natural_cmp_wie_n3() {
    // Faelle aus app/lumen/tests/folder.rs (N3), hier auf &str.
    let c = natural_cmp;
    assert_eq!(c("DSC_2", "DSC_10"), Ordering::Less);
    assert_eq!(c("DSC_10", "dsc_11"), Ordering::Less);
    assert_eq!(c("DSC_2", "dsc_11"), Ordering::Less);
    assert_eq!(c("dsc_11", "DSC_2"), Ordering::Greater);
    // Gleichstand ohne Gross/Klein: nach Bytes ('A' 0x41 < 'a' 0x61).
    assert_eq!(c("A", "a"), Ordering::Less);
    assert_eq!(c("a", "A"), Ordering::Greater);
    assert_eq!(c("a", "a"), Ordering::Equal);
    // Fuehrende Nullen numerisch gleich, dann nach Bytes.
    assert_eq!(c("img_007", "img_7"), Ordering::Less);
    assert_eq!(c("img_7", "img_08"), Ordering::Less);
    // Sehr lange Zahlen ohne Ueberlauf.
    assert_eq!(
        c("x99999999999999999999999", "x100000000000000000000000"),
        Ordering::Less
    );
    assert_eq!(c("Ärger 01", "Ärger 2"), Ordering::Less);
}

/// xorshift64*, fester Seed: deterministisch ohne Zusatz-Crate.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const ALPHABET: [char; 18] = [
    'a', 'A', 'z', 'Z', 'ä', 'Ä', 'ß', 'İ', 'ẞ', '_', '-', '.', '0', '1', '9', '\u{1}', '\u{2}',
    '\u{3}',
];

/// Name der Laenge 0..12; ab und zu eine Ziffernfolge mit fuehrenden Nullen.
fn zufallsname(rng: &mut Rng) -> String {
    let len = rng.below(13);
    let mut s = String::new();
    while s.chars().count() < len {
        if rng.below(5) == 0 {
            for _ in 0..rng.below(3) {
                s.push('0');
            }
            for _ in 0..=rng.below(3) {
                s.push(['0', '1', '9'][rng.below(3)]);
            }
        } else {
            s.push(ALPHABET[rng.below(ALPHABET.len())]);
        }
    }
    s
}

#[test]
fn schluessel_ordnung_wie_natural_cmp() {
    let mut rng = Rng(0x4C55_4D4E_0000_0003);
    for i in 0..20_000 {
        let a = zufallsname(&mut rng);
        // Jedes vierte Paar: b aus a abgeleitet (Gross/Klein, Nullen), damit
        // Gleichstaende und Beinahe-Gleichstaende oft vorkommen.
        let b = if i % 4 == 0 {
            a.chars()
                .map(|c| {
                    if rng.below(2) == 0 {
                        c.to_uppercase().next().unwrap_or(c)
                    } else {
                        c
                    }
                })
                .collect::<String>()
                .replacen('1', "01", 1)
        } else {
            zufallsname(&mut rng)
        };
        assert_eq!(
            natural_key(&a).cmp(&natural_key(&b)),
            natural_cmp(&a, &b),
            "Paar {i}: {a:?} vs {b:?}"
        );
    }
}

#[test]
fn schluessel_gleich_nur_bei_gleichem_namen() {
    let namen = [
        "",
        "a",
        "A",
        "img_7",
        "img_07",
        "img_007",
        "İ",
        "i\u{307}",
        "ß",
        "ẞ",
        "\u{1}",
        "\u{3}",
        "DSC_0001.NEF",
        "dsc_0001.nef",
        "DSC_1.NEF",
    ];
    for a in namen {
        for b in namen {
            assert_eq!(natural_key(a) == natural_key(b), a == b, "{a:?} vs {b:?}");
        }
    }
    // Kodierung laut Plan: Zahl 0x01 + u32-Laenge + Ziffern, Zeichen 0x02 +
    // klein, 0x01..0x03 maskiert, Ende 0x00 + Originalbytes.
    assert_eq!(
        natural_key("A07"),
        vec![0x02, b'a', 0x01, 0, 0, 0, 1, b'7', 0x00, b'A', b'0', b'7']
    );
    assert_eq!(natural_key("\u{2}"), vec![0x02, 0x03, 0x01, 0x00, 0x02]);
}
