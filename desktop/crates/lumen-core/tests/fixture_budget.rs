//! Fixture-Budget (Plan, Ruling 13): alles unter `tests/fixtures` zusammen
//! hoechstens 2 MiB. Schlaegt fehl, sobald ein neuer Vektorsatz das Budget
//! sprengt, statt erst beim manuellen `du -sh` in Task 15.

const BUDGET_BYTES: u64 = 2 * 1024 * 1024;

fn groesse(dir: &std::path::Path) -> u64 {
    let mut sum = 0;
    for e in std::fs::read_dir(dir).expect("fixtures lesbar") {
        let e = e.expect("Eintrag");
        let meta = e.metadata().expect("Metadaten");
        sum += if meta.is_dir() {
            groesse(&e.path())
        } else {
            meta.len()
        };
    }
    sum
}

#[test]
fn fixtures_im_budget() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let sum = groesse(&dir);
    assert!(
        sum <= BUDGET_BYTES,
        "tests/fixtures ist {sum} Bytes, Budget {BUDGET_BYTES} (Ruling 13)"
    );
}
