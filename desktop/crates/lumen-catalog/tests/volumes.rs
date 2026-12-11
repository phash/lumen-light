//! Volumes, offline/fehlt, Kartenerkennung (Plan N6 Task 5, Spec „Volumes,
//! offline und fehlt“, „Kartenerkennung“, A24, A41, A47, A48, A58).
//!
//! mountinfo-Fixtures liegen unter `tests/fixtures/mountinfo/` (CachyTop-
//! artig). Die synthetischen `/sys`-Baeume entstehen je Test in einem
//! Temp-Ordner (echte Symlinks wie im Kernel, im Repo waeren sie unter
//! Windows-Checkouts kaputt).

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{TempDir, direkt, oeffnen, still, warte};
use lumen_catalog::card::{CardId, cards_from_roots};
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::volumes::{
    FakeVolumes, LinuxProbe, MountEntry, VolumeInfo, VolumeKind, VolumeStatus, case_insensitive_fs,
    classify_kind, effective_dev, identity_for, linux_volume_infos, parse_mountinfo, resolve_path,
};
use lumen_catalog::{Catalog, ImageId, VolumeId};
use lumen_core::util::natural::natural_key;
use rusqlite::{Connection, params};

/// mountinfo-Beilagen eingebettet (Task 22: in der Windows-VM gibt es den
/// Crate-Pfad des Build-Rechners nicht).
fn fixture(name: &str) -> String {
    match name {
        "bind.txt" => include_str!("fixtures/mountinfo/bind.txt"),
        "cachytop.txt" => include_str!("fixtures/mountinfo/cachytop.txt"),
        "escapes.txt" => include_str!("fixtures/mountinfo/escapes.txt"),
        _ => panic!("unbekannte Beilage {name}"),
    }
    .to_owned()
}

fn eintrag<'a>(entries: &'a [MountEntry], mount: &str) -> &'a MountEntry {
    entries
        .iter()
        .find(|e| e.mount_point == Path::new(mount))
        .unwrap_or_else(|| panic!("kein Eintrag fuer {mount}: {entries:?}"))
}

fn probe(by_uuid: &[((u32, u32), &str)], rdev: &[(&str, (u32, u32))], sysfs: &Path) -> LinuxProbe {
    LinuxProbe {
        by_uuid: by_uuid.iter().map(|(k, v)| (*k, (*v).to_owned())).collect(),
        by_label: HashMap::new(),
        source_rdev: rdev.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
        sysfs_root: sysfs.to_path_buf(),
    }
}

fn vol(identity: &str, mount: &str, kind: VolumeKind) -> VolumeInfo {
    VolumeInfo {
        identity: identity.to_owned(),
        kind,
        is_card: false,
        case_insensitive: false,
        label: None,
        mount_path: PathBuf::from(mount),
    }
}

fn karte(identity: &str, mount: &str, label: &str) -> VolumeInfo {
    VolumeInfo {
        is_card: true,
        case_insensitive: true,
        label: Some(label.to_owned()),
        ..vol(identity, mount, VolumeKind::Removable)
    }
}

// ---------------------------------------------------------------- mountinfo

#[test]
fn btrfs_subvolumes_eigene_identitaet() {
    let entries = parse_mountinfo(&fixture("cachytop.txt"));
    let root = eintrag(&entries, "/");
    assert_eq!(root.mount_root, "/@");
    assert_eq!(root.fs_type, "btrfs");
    assert_eq!(root.source, "/dev/nvme0n1p2");
    // btrfs meldet in mountinfo ein anonymes Geraet (0:36); die UUID haengt
    // am echten Blockgeraet der Quelle.
    assert_eq!(root.dev, (0, 36));
    assert_eq!(effective_dev(root, Some((259, 2))), (259, 2));
    assert_eq!(effective_dev(root, None), (0, 36));

    let by_uuid: HashMap<(u32, u32), String> =
        [((259, 2), "6e6a7904".to_owned())].into_iter().collect();
    let mut ids = Vec::new();
    for m in ["/", "/home", "/srv"] {
        let mut e = eintrag(&entries, m).clone();
        e.dev = effective_dev(&e, Some((259, 2)));
        ids.push(identity_for(&e, &by_uuid));
    }
    assert_eq!(
        ids,
        vec![
            "uuid:6e6a7904:/@",
            "uuid:6e6a7904:/@home",
            "uuid:6e6a7904:/@srv"
        ]
    );

    // Ueber den ganzen Linux-Pfad (Pseudo-Dateisysteme fallen weg).
    let t = TempDir::new("btrfs");
    let p = probe(
        &[((259, 2), "6e6a7904"), ((259, 1), "DF2B-6F25")],
        &[("/dev/nvme0n1p2", (259, 2)), ("/dev/nvme0n1p1", (259, 1))],
        &t.0,
    );
    let vols = linux_volume_infos(&entries, &p, &|_| false);
    let by_mount: HashMap<&Path, &VolumeInfo> =
        vols.iter().map(|v| (v.mount_path.as_path(), v)).collect();
    assert_eq!(
        by_mount[Path::new("/home")].identity,
        "uuid:6e6a7904:/@home"
    );
    assert_eq!(by_mount[Path::new("/boot")].identity, "uuid:DF2B-6F25:/");
    assert!(by_mount[Path::new("/boot")].case_insensitive);
    assert!(!by_mount[Path::new("/home")].case_insensitive);
    // tmpfs ohne UUID: Einhaengepunkt.
    assert_eq!(by_mount[Path::new("/tmp")].identity, "path:/tmp");
    for weg in ["/proc", "/sys", "/dev", "/run/docker/netns/15705f11ef00"] {
        assert!(!by_mount.contains_key(Path::new(weg)), "{weg} gelistet");
    }
}

#[test]
fn bind_mount_kuerzester_punkt() {
    let entries = parse_mountinfo(&fixture("bind.txt"));
    let by_uuid: HashMap<(u32, u32), String> = [
        ((259, 2), "root-uuid".to_owned()),
        ((8, 17), "t7-uuid".to_owned()),
    ]
    .into_iter()
    .collect();
    let a = identity_for(eintrag(&entries, "/run/media/manuel/T7"), &by_uuid);
    let b = identity_for(eintrag(&entries, "/mnt/t7"), &by_uuid);
    let sub = identity_for(eintrag(&entries, "/home/manuel/fotos"), &by_uuid);
    assert_eq!(a, "uuid:t7-uuid:/");
    assert_eq!(a, b, "derselbe Teilbaum zweimal eingehaengt");
    assert_eq!(sub, "uuid:t7-uuid:/Fotos", "Bind eines Unterordners");

    let vols = vec![
        vol("uuid:root-uuid:/", "/", VolumeKind::Fixed),
        vol(&a, "/run/media/manuel/T7", VolumeKind::Removable),
        vol(&b, "/mnt/t7", VolumeKind::Removable),
        vol(&sub, "/home/manuel/fotos", VolumeKind::Removable),
    ];
    // Laengster Praefix trifft den langen Einhaengepunkt, gemeldet wird der
    // kuerzeste derselben Identitaet; rel_path ist bei beiden gleich.
    let (v, rel) = resolve_path(Path::new("/run/media/manuel/T7/2026/a"), &vols).unwrap();
    assert_eq!(v.mount_path, Path::new("/mnt/t7"));
    assert_eq!(rel, "2026/a");
    let (v, rel) = resolve_path(Path::new("/mnt/t7/2026/a"), &vols).unwrap();
    assert_eq!(v.mount_path, Path::new("/mnt/t7"));
    assert_eq!(rel, "2026/a");
    let (v, rel) = resolve_path(Path::new("/home/manuel/fotos/x"), &vols).unwrap();
    assert_eq!(v.identity, "uuid:t7-uuid:/Fotos");
    assert_eq!(rel, "x");
}

#[test]
fn escapes_im_pfad() {
    let entries = parse_mountinfo(&fixture("escapes.txt"));
    assert_eq!(entries.len(), 1);
    let e = &entries[0];
    assert_eq!(e.mount_point, Path::new("/run/media/manuel/My Card"));
    assert_eq!(e.mount_root, "/a\\b\tc");
    assert_eq!(e.source, "/dev/disk x");
    assert_eq!(e.fs_type, "exfat");
    assert_eq!(e.dev, (8, 33));
    // Kaputte Zeilen werden uebersprungen, nicht geraten.
    assert!(parse_mountinfo("kaputt\n1 2 3\n").is_empty());
}

#[test]
fn nfs_ist_netz() {
    let entries = parse_mountinfo(&fixture("cachytop.txt"));
    let by_uuid = HashMap::new();
    let nfs = eintrag(&entries, "/mnt/nas");
    let smb = eintrag(&entries, "/mnt/smb");
    assert_eq!(identity_for(nfs, &by_uuid), "net:nas:/fotos");
    assert_eq!(identity_for(smb, &by_uuid), "net://nas/fotos");
    let leer = TempDir::new("nfs");
    assert_eq!(classify_kind(nfs, &leer.0), VolumeKind::Network);
    assert_eq!(classify_kind(smb, &leer.0), VolumeKind::Network);
    for fs in ["nfs", "nfs4", "cifs", "smb3", "fuse.sshfs", "9p"] {
        let e = MountEntry {
            fs_type: fs.to_owned(),
            ..nfs.clone()
        };
        assert_eq!(classify_kind(&e, &leer.0), VolumeKind::Network, "{fs}");
        assert!(identity_for(&e, &by_uuid).starts_with("net:"), "{fs}");
    }
    assert!(!VolumeKind::Network.watched());
    assert!(!VolumeKind::Network.auto_hash());
}

/// Review Task 5: ein haengender `hard`-NFS-Mount darf `lumen-volumes` nicht
/// blockieren, darum nie `DCIM/` auf Netz-Volumes pruefen.
#[test]
fn netz_volume_ohne_dcim_pruefung() {
    let entries = parse_mountinfo(&fixture("cachytop.txt"));
    let leer = TempDir::new("netz-dcim");
    let p = probe(&[], &[], &leer.0);
    let infos = linux_volume_infos(&entries, &p, &|m: &Path| {
        assert!(
            m != Path::new("/mnt/nas") && m != Path::new("/mnt/smb"),
            "DCIM-Pruefung auf Netz-Volume {}",
            m.display()
        );
        false
    });
    for mount in ["/mnt/nas", "/mnt/smb"] {
        let v = infos
            .iter()
            .find(|v| v.mount_path == Path::new(mount))
            .unwrap_or_else(|| panic!("{mount} fehlt"));
        assert_eq!(v.kind, VolumeKind::Network);
        assert!(!v.is_card, "{mount}");
    }
}

#[test]
fn case_insensitive_dateisysteme() {
    for fs in ["vfat", "exfat", "ntfs", "ntfs3", "fuseblk"] {
        assert!(case_insensitive_fs(fs), "{fs}");
    }
    for fs in ["ext4", "btrfs", "xfs", "tmpfs", "nfs4"] {
        assert!(!case_insensitive_fs(fs), "{fs}");
    }
}

#[test]
fn resolve_laengster_praefix() {
    let vols = vec![
        vol("path:/", "/", VolumeKind::Fixed),
        vol("uuid:x:/@home", "/home", VolumeKind::Fixed),
        vol("uuid:y:/", "/home/manuel/ssd", VolumeKind::Removable),
    ];
    let r = |p: &str| resolve_path(Path::new(p), &vols).map(|(v, rel)| (v.identity, rel));
    assert_eq!(
        r("/home/manuel/ssd/2026/x"),
        Some(("uuid:y:/".to_owned(), "2026/x".to_owned()))
    );
    // Praefix je Pfadteil, nicht je Zeichen.
    assert_eq!(
        r("/home/manuel/ssdx/1"),
        Some(("uuid:x:/@home".to_owned(), "manuel/ssdx/1".to_owned()))
    );
    assert_eq!(
        r("/home"),
        Some(("uuid:x:/@home".to_owned(), String::new()))
    );
    assert_eq!(r("/etc/x"), Some(("path:/".to_owned(), "etc/x".to_owned())));
    assert_eq!(resolve_path(Path::new("/x"), &[]), None);
    assert_eq!(resolve_path(Path::new("relativ/x"), &vols), None);
}

// ------------------------------------------------------------------- sysfs

/// Legt unter `root` einen Geraeteordner `devices/<dev>` an und den Symlink
/// `dev/block/<majmin>` darauf (relativ wie im Kernel). Partition: Datei
/// `partition` im Blatt, `removable` im Elternblock.
#[cfg(unix)]
fn sysfs_geraet(root: &Path, majmin: &str, dev: &str, removable: &str, partition: bool) {
    let leaf = root.join("devices").join(dev);
    std::fs::create_dir_all(&leaf).unwrap();
    let block = if partition {
        std::fs::write(leaf.join("partition"), "1\n").unwrap();
        leaf.parent().unwrap().to_path_buf()
    } else {
        leaf.clone()
    };
    std::fs::write(block.join("removable"), format!("{removable}\n")).unwrap();
    let links = root.join("dev/block");
    std::fs::create_dir_all(&links).unwrap();
    std::os::unix::fs::symlink(Path::new("../../devices").join(dev), links.join(majmin)).unwrap();
}

#[cfg(unix)]
fn sysfs_faelle(root: &Path) {
    sysfs_geraet(
        root,
        "8:1",
        "pci0000:00/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0/block/sda/sda1",
        "0",
        true,
    );
    sysfs_geraet(
        root,
        "8:17",
        "pci0000:00/0000:00:14.0/usb2/2-1/2-1:1.0/host6/target6:0:0/6:0:0:0/block/sdb/sdb1",
        "0",
        true,
    );
    sysfs_geraet(
        root,
        "179:1",
        "pci0000:00/0000:00:1c.0/0000:02:00.0/rtsx_pci_sdmmc.0/mmc_host/mmc0/mmc0:aaaa/block/mmcblk0/mmcblk0p1",
        "0",
        true,
    );
    sysfs_geraet(
        root,
        "259:2",
        "pci0000:00/0000:00:01.2/0000:01:00.0/nvme/nvme0/nvme0n1/nvme0n1p2",
        "0",
        true,
    );
    // Interner Kartenleser am SATA-Bus: nur das Elterngeraet meldet 1.
    sysfs_geraet(
        root,
        "8:33",
        "pci0000:00/0000:00:17.0/ata2/host1/target1:0:0/1:0:0:0/block/sdc/sdc1",
        "1",
        true,
    );
}

#[cfg(unix)]
fn entry(dev: (u32, u32), mount: &str, fs: &str) -> MountEntry {
    MountEntry {
        mount_point: PathBuf::from(mount),
        mount_root: "/".to_owned(),
        fs_type: fs.to_owned(),
        source: "/dev/x".to_owned(),
        dev,
    }
}

#[cfg(unix)]
#[test]
fn art_aus_sysfs() {
    let t = TempDir::new("sysfs");
    sysfs_faelle(&t.0);
    let k = |dev, mount| classify_kind(&entry(dev, mount, "ext4"), &t.0);
    assert_eq!(k((8, 1), "/data"), VolumeKind::Fixed, "SATA");
    assert_eq!(
        k((8, 17), "/mnt/t7"),
        VolumeKind::Removable,
        "USB-SSD unter /mnt"
    );
    assert_eq!(k((179, 1), "/data/sd"), VolumeKind::Removable, "mmcblk0p1");
    assert_eq!(k((259, 2), "/"), VolumeKind::Fixed, "NVMe");
    assert_eq!(
        k((8, 33), "/data/karte"),
        VolumeKind::Removable,
        "removable am Elternblock"
    );
    // Nicht lesbar (btrfs-Anonymgeraet ohne Eintrag) → fest.
    assert_eq!(k((0, 36), "/home"), VolumeKind::Fixed);
    // Einhaengepunkt des Automounters → Wechseldatentraeger.
    assert_eq!(k((259, 2), "/run/media/manuel/X"), VolumeKind::Removable);
    assert_eq!(k((259, 2), "/media/manuel/X"), VolumeKind::Removable);
}

#[cfg(windows)]
#[test]
fn art_aus_sysfs() {
    eprintln!("SKIP art_aus_sysfs (Windows)");
}

#[cfg(unix)]
#[test]
fn usb_platte_nicht_ueberwacht_nicht_gehasht() {
    let t = TempDir::new("usb");
    sysfs_faelle(&t.0);
    let entries = parse_mountinfo(&fixture("cachytop.txt"));
    let p = probe(
        &[((8, 17), "t7-uuid"), ((259, 2), "6e6a7904")],
        &[("/dev/sdb1", (8, 17)), ("/dev/nvme0n1p2", (259, 2))],
        &t.0,
    );
    let vols = linux_volume_infos(&entries, &p, &|_| false);
    let t7 = vols
        .iter()
        .find(|v| v.mount_path == Path::new("/mnt/t7"))
        .unwrap();
    assert_eq!(t7.kind, VolumeKind::Removable);
    assert_eq!(t7.identity, "uuid:t7-uuid:/");
    assert!(!t7.kind.watched(), "A24: nicht ueberwacht");
    assert!(!t7.kind.auto_hash(), "A24: nicht automatisch gehasht");
    let home = vols
        .iter()
        .find(|v| v.mount_path == Path::new("/home"))
        .unwrap();
    assert_eq!(home.kind, VolumeKind::Fixed);
    assert!(home.kind.watched() && home.kind.auto_hash());
}

#[cfg(windows)]
#[test]
fn usb_platte_nicht_ueberwacht_nicht_gehasht() {
    eprintln!("SKIP usb_platte_nicht_ueberwacht_nicht_gehasht (Windows)");
}

#[cfg(unix)]
#[test]
fn exfat_karte_unter_run_media() {
    use lumen_catalog::card::{is_card_root, linux_card_mount};
    let t = TempDir::new("exfat");
    sysfs_faelle(&t.0);
    let entries = parse_mountinfo(&fixture("cachytop.txt"));
    let mut p = probe(&[((8, 33), "1234-ABCD")], &[("/dev/sdc1", (8, 33))], &t.0);
    p.by_label.insert((8, 33), "NIKON Z6_3".to_owned());
    let mount = Path::new("/run/media/manuel/My Card");
    let vols = linux_volume_infos(&entries, &p, &|m| m == mount);
    let k = vols.iter().find(|v| v.mount_path == mount).unwrap();
    assert_eq!(k.kind, VolumeKind::Removable);
    assert!(k.case_insensitive);
    assert!(k.is_card);
    assert_eq!(k.identity, "uuid:1234-ABCD:/");
    assert_eq!(k.label.as_deref(), Some("NIKON Z6_3"));
    // Nur die Karte hat DCIM.
    assert_eq!(vols.iter().filter(|v| v.is_card).count(), 1);

    // DCIM/ in der Wurzel eines echten Temp-Ordners.
    let wurzel = TempDir::new("dcim");
    assert!(!is_card_root(&wurzel.0));
    std::fs::create_dir_all(wurzel.0.join("DCIM/100NIKON")).unwrap();
    assert!(is_card_root(&wurzel.0));

    // Erkennung nur unter /run/media/$USER/ und /media/$USER/.
    assert!(linux_card_mount(mount, Some("manuel")));
    assert!(linux_card_mount(
        Path::new("/media/manuel/CARD"),
        Some("manuel")
    ));
    assert!(!linux_card_mount(mount, Some("anna")));
    assert!(!linux_card_mount(Path::new("/mnt/card"), Some("manuel")));
    assert!(!linux_card_mount(
        Path::new("/run/media/manuel"),
        Some("manuel")
    ));
    // Ohne bekannten Benutzer: jede Benutzerebene.
    assert!(linux_card_mount(mount, None));
}

#[cfg(windows)]
#[test]
fn exfat_karte_unter_run_media() {
    eprintln!("SKIP exfat_karte_unter_run_media (Windows)");
}

// ----------------------------------------------------------------- Windows

#[test]
fn subst_laufwerk_ist_path_identitaet() {
    use lumen_catalog::volumes::windows::{subst_target, windows_identity};
    assert_eq!(
        windows_identity(
            "E:\\",
            false,
            Some("\\\\?\\Volume{1234-abcd}\\"),
            None,
            None
        ),
        "win:{1234-abcd}"
    );
    // subst: kein Volume-GUID → Laufwerkswurzel.
    assert_eq!(
        windows_identity("S:\\", false, None, None, None),
        "path:S:\\"
    );
    // Netz: UNC, sonst Wurzel.
    assert_eq!(
        windows_identity("N:\\", true, None, Some("\\\\nas\\fotos"), None),
        "net:\\\\nas\\fotos"
    );
    assert_eq!(windows_identity("N:\\", true, None, None, None), "net:N:\\");
    // QueryDosDeviceW eines subst-Laufwerks → Ziellaufwerk.
    assert_eq!(subst_target("\\??\\C:\\Users\\m\\Fotos"), Some('C'));
    assert_eq!(subst_target("\\??\\d:\\x"), Some('D'));
    assert_eq!(subst_target("\\Device\\HarddiskVolume3"), None);
}

/// Review Task 5: Kartenleser behalten ihre Volume-GUID je Schacht; die
/// Seriennummer des Mediums unterscheidet zwei Karten im selben Schacht.
#[test]
fn wechselmedium_seriennummer_in_identitaet() {
    use lumen_catalog::volumes::windows::windows_identity;
    let guid = Some("\\\\?\\Volume{5ac7-0001}\\");
    let a = windows_identity("F:\\", false, guid, None, Some(0x1234_ABCD));
    let b = windows_identity("F:\\", false, guid, None, Some(0x0000_00FF));
    assert_eq!(a, "win:{5ac7-0001}:1234ABCD");
    assert_eq!(b, "win:{5ac7-0001}:000000FF");
    assert_ne!(a, b, "zwei Karten im selben Schacht");
    // Feste Laufwerke ohne Seriennummer-Anhang (GUID ist schon je Partition).
    assert_eq!(
        windows_identity("D:\\", false, guid, None, None),
        "win:{5ac7-0001}"
    );
    // subst und Netz bleiben unberuehrt.
    assert_eq!(
        windows_identity("S:\\", false, None, None, Some(7)),
        "path:S:\\"
    );
    assert_eq!(
        windows_identity("N:\\", true, None, Some("\\\\nas\\f"), Some(7)),
        "net:\\\\nas\\f"
    );
}

#[test]
fn system_buchstabe_ausgeschlossen() {
    use lumen_catalog::volumes::windows::is_system_drive;
    assert!(is_system_drive('C', Path::new("C:\\Windows")));
    assert!(is_system_drive('c', Path::new("C:\\Windows")));
    assert!(!is_system_drive('E', Path::new("C:\\Windows")));
    assert!(is_system_drive('D', Path::new("d:\\WINNT")));
    assert!(!is_system_drive('C', Path::new("")));
}

// ----------------------------------------------------------------- Katalog

/// Volume, ein Wurzelordner `2026`, `n` Bilder.
fn volume_mit_bildern(conn: &Connection, identity: &str, mount: &str, n: usize) -> Vec<ImageId> {
    conn.execute(
        "INSERT INTO volumes (kind, identity, last_mount_path, last_seen_at)
         VALUES ('fixed', ?1, ?2, 0)",
        params![identity, mount],
    )
    .unwrap();
    let v = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO folders (volume_id, rel_path, is_root) VALUES (?1, '2026', 1)",
        [v],
    )
    .unwrap();
    let f = conn.last_insert_rowid();
    (0..n)
        .map(|i| {
            let name = format!("DSC_{i:04}.NEF");
            conn.execute(
                "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time,
                   imported_at) VALUES (?1, ?2, ?3, 1, 0, ?4, 0)",
                params![f, name, natural_key(&name), i as i64],
            )
            .unwrap();
            ImageId(conn.last_insert_rowid())
        })
        .collect()
}

/// Neuer Katalog-Ordner mit einem Volume samt Bildern, dann Katalog mit
/// FakeVolumes oeffnen.
fn katalog_mit(
    t: &TempDir,
    identity: &str,
    mount: &str,
    fake: &FakeVolumes,
) -> (Catalog, Vec<ImageId>, Vec<CatalogEvent>) {
    let paths = t.paths();
    drop(oeffnen(&paths));
    let ids = volume_mit_bildern(&direkt(&paths), identity, mount, 3);
    let cat = Catalog::new_with_volumes(paths, still(), Box::new(fake.clone()));
    let mut rest = Vec::new();
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Opened(_) => Some(()),
        CatalogEvent::OpenFailed(err) => panic!("{err:?}"),
        _ => None,
    });
    (cat, ids, rest)
}

fn warte_status(
    cat: &Catalog,
    rest: &mut Vec<CatalogEvent>,
    ok: impl Fn(&VolumeStatus) -> bool,
) -> VolumeStatus {
    warte(cat, rest, |e| match e {
        CatalogEvent::Volumes(v) if v.len() == 1 && ok(&v[0]) => Some(v[0].clone()),
        _ => None,
    })
}

fn spalte<T: rusqlite::types::FromSql>(conn: &Connection, sql: &str) -> T {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn einhaengepunkt_wechsel_aktualisiert() {
    let t = TempDir::new("wechsel");
    let id = "uuid:t7:/";
    let fake = FakeVolumes::new(vec![vol(id, "/run/media/m/T7", VolumeKind::Removable)]);
    let (cat, ids, mut rest) = katalog_mit(&t, id, "/run/media/m/T7", &fake);
    let s = warte_status(&cat, &mut rest, |s| s.online);
    assert_eq!(s.id, VolumeId(1));
    assert_eq!(s.mount_path, Path::new("/run/media/m/T7"));
    assert_eq!(s.kind, VolumeKind::Removable);
    assert!(!s.is_card);

    fake.set(vec![vol(id, "/mnt/t7", VolumeKind::Removable)]);
    let s = warte_status(&cat, &mut rest, |s| s.mount_path == Path::new("/mnt/t7"));
    assert!(s.online);
    let conn = direkt(&t.paths());
    let mount: String = spalte(&conn, "SELECT last_mount_path FROM volumes");
    assert_eq!(mount, "/mnt/t7");
    let kind: String = spalte(&conn, "SELECT kind FROM volumes");
    assert_eq!(kind, "removable");
    let n: i64 = spalte(&conn, "SELECT count(*) FROM images");
    assert_eq!(n, 3, "Bilder bleiben");

    cat.fetch_rows(ids.clone(), 7);
    let rows = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Rows {
            generation: 7,
            rows,
        } => Some(rows.clone()),
        _ => None,
    });
    assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), ids);
    assert_eq!(rows[0].path, Path::new("/mnt/t7/2026/DSC_0000.NEF"));
    assert!(!rows[0].offline);
    cat.shutdown();
}

#[test]
fn offline_ist_nicht_fehlt() {
    let t = TempDir::new("offline");
    let id = "uuid:archiv:/@fotos";
    let fake = FakeVolumes::new(vec![vol(id, "/srv/fotos", VolumeKind::Fixed)]);
    let (cat, ids, mut rest) = katalog_mit(&t, id, "/srv/fotos", &fake);
    warte_status(&cat, &mut rest, |s| s.online);

    fake.set(Vec::new());
    let s = warte_status(&cat, &mut rest, |s| !s.online);
    assert_eq!(
        s.mount_path,
        Path::new("/srv/fotos"),
        "letzter Einhaengepunkt"
    );
    let ordner = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Folders(f) if !f.is_empty() && f.iter().all(|n| n.offline) => Some(f.clone()),
        _ => None,
    });
    assert_eq!(ordner.len(), 1);
    let conn = direkt(&t.paths());
    let fehlt: i64 = spalte(&conn, "SELECT count(*) FROM images WHERE missing = 1");
    assert_eq!(fehlt, 0, "offline ist nicht fehlt");
    cat.fetch_rows(ids.clone(), 3);
    let rows = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Rows {
            generation: 3,
            rows,
        } => Some(rows.clone()),
        _ => None,
    });
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r.offline && !r.missing));

    // Wieder da → online, Ordner nicht mehr grau.
    fake.set(vec![vol(id, "/srv/fotos", VolumeKind::Fixed)]);
    warte_status(&cat, &mut rest, |s| s.online);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Folders(f) if !f.is_empty() && f.iter().all(|n| !n.offline) => Some(()),
        _ => None,
    });
    cat.shutdown();
}

#[test]
fn karte_ignorieren_bis_aushaengen() {
    let t = TempDir::new("ignorieren");
    let paths = t.paths();
    let a = karte("uuid:AAAA-0001:/", "/run/media/m/NIKON", "NIKON Z6_3");
    let fake = FakeVolumes::new(vec![a.clone()]);
    let cat = Catalog::new_with_volumes(paths, still(), Box::new(fake.clone()));
    let mut rest = Vec::new();
    let info = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::CardDetected(c) => Some(c.clone()),
        _ => None,
    });
    assert_eq!(info.id, CardId("uuid:AAAA-0001:/".to_owned()));
    assert_eq!(info.label, "NIKON Z6_3");
    assert_eq!(info.root, Path::new("/run/media/m/NIKON"));

    cat.dismiss_card(info.id.clone());
    // Neu eingehaengt an anderer Stelle (ohne Aushaengen) und eine zweite
    // Karte: nur die zweite wird gemeldet.
    let a2 = VolumeInfo {
        mount_path: PathBuf::from("/run/media/m/NIKON1"),
        ..a.clone()
    };
    let b = karte("uuid:BBBB-0002:/", "/run/media/m/CANON", "EOS");
    fake.set(vec![a2, b]);
    let neu = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::CardDetected(c) => Some(c.clone()),
        _ => None,
    });
    assert_eq!(neu.id, CardId("uuid:BBBB-0002:/".to_owned()));
    std::thread::sleep(Duration::from_millis(300));
    rest.extend(cat.poll());
    assert!(
        !rest
            .iter()
            .any(|e| matches!(e, CatalogEvent::CardDetected(_))),
        "ignorierte Karte erneut gemeldet: {rest:?}"
    );

    // Aushaengen → CardGone, wieder einstecken → wieder gemeldet.
    fake.set(Vec::new());
    let mut weg = Vec::new();
    for _ in 0..2 {
        weg.push(warte(&cat, &mut rest, |e| match e {
            CatalogEvent::CardGone(c) => Some(c.clone()),
            _ => None,
        }));
    }
    weg.sort_by(|x, y| x.0.cmp(&y.0));
    assert_eq!(
        weg,
        vec![
            CardId("uuid:AAAA-0001:/".to_owned()),
            CardId("uuid:BBBB-0002:/".to_owned())
        ]
    );
    fake.set(vec![a]);
    let wieder = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::CardDetected(c) => Some(c.clone()),
        _ => None,
    });
    assert_eq!(wieder.id, CardId("uuid:AAAA-0001:/".to_owned()));
    cat.shutdown();
}

#[test]
fn karten_wurzeln_aus_liste() {
    let t = TempDir::new("wurzeln");
    let a = t.0.join("KARTE_A");
    let b = t.0.join("KARTE_B");
    std::fs::create_dir_all(a.join("DCIM")).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let fehlt = t.0.join("gibt-es-nicht");
    let cards = cards_from_roots(&[a.clone(), fehlt, b.clone()]);
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].id, CardId(format!("path:{}", a.display())));
    assert_eq!(cards[0].label, "KARTE_A");
    assert_eq!(cards[0].root, a);
    assert_eq!(cards[1].root, b);
}

/// Kindprozess-Marke: in ihm laeuft der eigentliche Ablauf mit gesetztem
/// `LUMEN_CARD_ROOTS` (Umgebung im Testprozess zu setzen waere ein Wettlauf
/// mit parallelen Tests).
const KIND: &str = "LUMEN_TEST_CARD_ENV_KIND";

#[test]
fn karte_ueber_env() {
    if let Some(dir) = std::env::var_os(KIND) {
        return karte_ueber_env_kind(Path::new(&dir));
    }
    let t = TempDir::new("env");
    let a = t.0.join("A");
    let b = t.0.join("B");
    std::fs::create_dir_all(a.join("DCIM")).unwrap();
    std::fs::create_dir_all(b.join("DCIM")).unwrap();
    let roots = std::env::join_paths([&a, &b]).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "karte_ueber_env",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(KIND, &t.0)
        .env("LUMEN_CARD_ROOTS", roots)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    assert!(text.contains("KIND OK"), "Kind lief nicht: {text}");
}

fn karte_ueber_env_kind(dir: &Path) {
    let paths = lumen_catalog::db::CatalogPaths {
        data_dir: dir.join("data"),
        cache_dir: dir.join("cache"),
    };
    let a = dir.join("A");
    let b = dir.join("B");
    let cat = Catalog::open(paths, still());
    let mut rest = Vec::new();
    let mut gesehen = Vec::new();
    for _ in 0..2 {
        gesehen.push(warte(&cat, &mut rest, |e| match e {
            CatalogEvent::CardDetected(c) => Some(c.clone()),
            _ => None,
        }));
    }
    gesehen.sort_by(|x, y| x.root.cmp(&y.root));
    assert_eq!(gesehen[0].root, a);
    assert_eq!(gesehen[1].root, b);
    assert_eq!(gesehen[1].id, CardId(format!("path:{}", b.display())));
    assert_eq!(gesehen[1].label, "B");

    std::fs::remove_dir_all(&b).unwrap();
    let weg = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::CardGone(c) => Some(c.clone()),
        _ => None,
    });
    assert_eq!(weg, gesehen[1].id);
    cat.shutdown();
    println!("KIND OK");
}

/// Review Task 5: ein Volume, das der Writer nach dem ersten Abgleich neu
/// anlegt (Import auf neuem Laufwerk, Task 8/17/18), ist sofort online.
#[test]
fn neues_volume_sofort_online() {
    let t = TempDir::new("neu-online");
    let a = "uuid:a:/";
    let b = "uuid:b:/";
    let fake = FakeVolumes::new(vec![
        vol(a, "/srv/a", VolumeKind::Fixed),
        vol(b, "/srv/b", VolumeKind::Removable),
    ]);
    let (cat, _, mut rest) = katalog_mit(&t, a, "/srv/a", &fake);
    warte_status(&cat, &mut rest, |s| s.online);

    let neu = cat.__volume_for_path(PathBuf::from("/srv/b/2026/Urlaub"));
    let (id, rel) = neu.expect("Pfad liegt auf einem eingehaengten Volume");
    assert_eq!(rel, "2026/Urlaub");
    assert_eq!(id, VolumeId(2));
    // Zweiter Aufruf: dieselbe Zeile, kein neues Volume.
    let wieder = cat.__volume_for_path(PathBuf::from("/srv/b"));
    assert_eq!(wieder, Some((id, String::new())));
    let status = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Volumes(v) if v.len() == 2 => Some(v.clone()),
        _ => None,
    });
    let s = status.iter().find(|s| s.id == id).unwrap();
    assert!(s.online, "neues Volume online: {status:?}");
    assert_eq!(s.kind, VolumeKind::Removable);
    assert_eq!(s.mount_path, Path::new("/srv/b"));

    // Bilder darauf sind nicht offline.
    let conn = direkt(&t.paths());
    conn.execute(
        "INSERT INTO folders (volume_id, rel_path, is_root) VALUES (?1, '2026/Urlaub', 1)",
        [id.0],
    )
    .unwrap();
    let f = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO images (folder_id, file_name, name_key, size, mtime_ns, sort_time,
           imported_at) VALUES (?1, 'b.jpg', ?2, 1, 0, 0, 0)",
        params![f, natural_key("b.jpg")],
    )
    .unwrap();
    let bild = ImageId(conn.last_insert_rowid());
    cat.fetch_rows(vec![bild], 11);
    let rows = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Rows {
            generation: 11,
            rows,
        } => Some(rows.clone()),
        _ => None,
    });
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].offline, "frisch importiertes Bild offline");
    assert_eq!(rows[0].path, Path::new("/srv/b/2026/Urlaub/b.jpg"));
    // Nicht eingehaengter Pfad: kein Volume.
    assert_eq!(cat.__volume_for_path(PathBuf::from("relativ/x")), None);
    cat.shutdown();
}

/// Quelle, deren zweite Abfrage haengt (wie `stat` auf einem haengenden
/// Netz-Mount), bis der Test endet.
struct HaengendeQuelle {
    scans: usize,
    _halt: std::sync::mpsc::Receiver<()>,
}

impl lumen_catalog::VolumeSource for HaengendeQuelle {
    fn scan(&mut self) -> Vec<VolumeInfo> {
        self.scans += 1;
        if self.scans > 1 {
            std::thread::sleep(Duration::from_secs(20));
        }
        Vec::new()
    }

    fn wait_change(&mut self, _timeout: Duration) -> bool {
        true
    }
}

/// Review Task 5: Beenden wartet nicht unbegrenzt auf `lumen-volumes`.
#[test]
fn beenden_trotz_haengender_volume_abfrage() {
    let t = TempDir::new("haengt");
    let (_tx, rx) = std::sync::mpsc::channel();
    let quelle = HaengendeQuelle {
        scans: 0,
        _halt: rx,
    };
    let cat = Catalog::new_with_volumes(t.paths(), still(), Box::new(quelle));
    let mut rest = Vec::new();
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::Opened(_) => Some(()),
        CatalogEvent::OpenFailed(err) => panic!("{err:?}"),
        _ => None,
    });
    // Zeit fuer die zweite (haengende) Abfrage.
    std::thread::sleep(Duration::from_millis(300));
    let start = std::time::Instant::now();
    cat.shutdown();
    let dauer = start.elapsed();
    assert!(dauer < Duration::from_secs(3), "Beenden dauerte {dauer:?}");
    // Katalog sauber geschlossen: Sperre frei, neu oeffnen geht.
    drop(oeffnen(&t.paths()));
}
