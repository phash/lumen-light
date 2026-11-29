#!/usr/bin/env bash
# Tests fuer deployment/backup.sh: Verschluesselung (asymmetrisch/symmetrisch),
# Retention pro Klasse (nur nach Erfolg, immer die N neuesten behalten),
# Offsite-Pflicht und Alarm bei Exit != 0.
# docker ist ein Fake im PATH (pg_dump/s3_archive), gpg + rsync sind echt.
#   bash deployment/tests/test-backup.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
T="$(mktemp -d)"; trap 'gpgconf --homedir "$T/gnupg-keys" --kill all 2>/dev/null || true; gpgconf --homedir "$T/gnupg-host" --kill all 2>/dev/null || true; rm -rf "$T"' EXIT
FAIL=0
eq() { if [ "$2" == "$3" ]; then echo "ok   $1"; else echo "FAIL $1: erwartet [$3], bekommen [$2]"; FAIL=1; fi; }
for tool in gpg rsync; do command -v "$tool" >/dev/null || { echo "skip $tool fehlt"; exit 0; }; done

# --- Schluessel: privater Schluessel NUR in gnupg-keys (Offline-Rechner),
# der Host (gnupg-host) kennt nur die Public-Key-Datei. ---
mkdir -p "$T/gnupg-keys" "$T/gnupg-host"; chmod 700 "$T/gnupg-keys" "$T/gnupg-host"
GNUPGHOME="$T/gnupg-keys" gpg --batch --quiet --pinentry-mode loopback --passphrase '' \
  --quick-gen-key "Lumen Backup Test <backup@test.invalid>" ed25519 cert,sign never 2>/dev/null
FPR="$(GNUPGHOME="$T/gnupg-keys" gpg --batch --with-colons --list-keys backup@test.invalid | awk -F: '/^fpr/{print $10; exit}')"
GNUPGHOME="$T/gnupg-keys" gpg --batch --quiet --pinentry-mode loopback --passphrase '' \
  --quick-add-key "$FPR" cv25519 encr never 2>/dev/null
GNUPGHOME="$T/gnupg-keys" gpg --batch --armor --export "$FPR" > "$T/backup.pub.asc"
openssl rand -base64 32 > "$T/passphrase"; chmod 600 "$T/passphrase"

# --- Repo-Attrappe + Fake-docker ---
mkdir -p "$T/repo/deployment" "$T/bin"
ln -s "$ROOT/deployment/lib" "$T/repo/deployment/lib"
cat > "$T/bin/docker" <<EOF
#!/usr/bin/env bash
case "\$*" in
  "exec lumen-db pg_dump -U lumen lumen")    [ "\${FAKE_DB_FAIL:-0}" = 1 ] && exit 1; echo "-- dump lumen" ;;
  "exec lumen-db pg_dump -U lumen keycloak") echo "-- dump keycloak" ;;
  "exec lumen-api python -m scripts.s3_archive export")
     [ "\${FAKE_BUCKET_FAIL:-0}" = 1 ] && { echo "S3 kaputt" >&2; exit 1; }; echo "bucket-daten"
     echo "s3_archive export: 7 Objekte, 0 Staging uebersprungen, \${FAKE_VANISHED:-0} verschwunden, Bucket lumen-images, 0.1s" >&2 ;;
  *) echo "fake docker: unerwartet: \$*" >&2; exit 2 ;;
esac
EOF
chmod +x "$T/bin/docker"
# Fake-df: FAKE_DF_AVAIL_KB gesetzt -> so viel frei (POSIX-Format, KiB),
# sonst das echte df.
REAL_DF="$(command -v df)"
cat > "$T/bin/df" <<EOF
#!/usr/bin/env bash
if [ -n "\${FAKE_DF_AVAIL_KB:-}" ]; then
  echo "Filesystem 1024-blocks Used Available Capacity Mounted on"
  echo "fake 100000000 99000000 \$FAKE_DF_AVAIL_KB 99% /"
  exit 0
fi
exec "$REAL_DF" "\$@"
EOF
chmod +x "$T/bin/df"

write_env() { # weitere KEY=WERT-Zeilen als Argumente
  {
    echo "POSTGRES_USER=lumen"
    echo "POSTGRES_DB=lumen"
    echo "GARAGE_S3_BUCKET=lumen-images"
    echo "ALERT_CMD='cat >> $T/alerts'"
    printf '%s\n' "$@"
  } > "$T/repo/deployment/.env"
  chmod 600 "$T/repo/deployment/.env"
}

BK="$T/backups"
reset_dir() { rm -rf "$BK" "$T/remote"; mkdir -p "$BK" "$T/remote"; : > "$T/alerts"; }
run_backup() { # -> rc; Ausgabe in $T/out
  local rc=0
  REPO_DIR="$T/repo" BACKUP_DIR="$BK" GNUPGHOME="$T/gnupg-host" PATH="$T/bin:$PATH" \
    bash "$ROOT/deployment/backup.sh" > "$T/out" 2>&1 || rc=$?
  return "$rc"
}
# Alte Archive einer Klasse anlegen: Name traegt den Zeitstempel, mtime passt dazu.
seed() { # klasse endung tage...
  local cls="$1" ext="$2" d ts; shift 2
  for d in "$@"; do
    ts="$(date -d "-$d days" +%Y%m%d-%H%M%S)"
    echo alt > "$BK/$cls-$ts$ext"
    touch -d "-$d days" "$BK/$cls-$ts$ext"
  done
}
count() { find "$BK" -maxdepth 1 -type f -name "$1" | wc -l | tr -d ' '; }
alerts() { grep -c . "$T/alerts" || true; }

# ===== 1) Asymmetrisch (Public-Key-Datei), alles ok, Offsite gesetzt =====
reset_dir
write_env "BACKUP_GPG_RECIPIENT_FILE=$T/backup.pub.asc" "BACKUP_REMOTE=$T/remote"
if run_backup; then echo "ok   asymmetrisch: Exit 0"; else echo "FAIL asymmetrisch: Exit != 0"; cat "$T/out"; FAIL=1; fi
eq "asymmetrisch: 3 verschluesselte Archive" "$(count '*.gpg')" 3
eq "asymmetrisch: kein Klartext liegt herum" "$(find "$BK" -maxdepth 1 -type f ! -name '*.gpg' | wc -l | tr -d ' ')" 0
F="$(find "$BK" -maxdepth 1 -name 'lumen-db-*.sql.gz.gpg' | head -1)"
eq "mit privatem Schluessel entschluesselbar" \
  "$(GNUPGHOME="$T/gnupg-keys" gpg --batch --quiet -d "$F" 2>/dev/null | gunzip)" "-- dump lumen"
if GNUPGHOME="$T/gnupg-host" gpg --batch --quiet -d "$F" >/dev/null 2>&1; then
  echo "FAIL Host kann ohne privaten Schluessel entschluesseln"; FAIL=1
else echo "ok   Host kann nicht entschluesseln (kein privater Schluessel)"; fi
eq "Offsite-Kopie: 3 Dateien" "$(find "$T/remote" -type f -name '*.gpg' | wc -l | tr -d ' ')" 3
eq "kein Alarm bei Erfolg" "$(alerts)" 0

# ===== 2) BACKUP_REMOTE leer, Pflicht aus: Exit 0, aber WARN + Alarm =====
reset_dir
write_env "BACKUP_GPG_RECIPIENT_FILE=$T/backup.pub.asc"
if run_backup; then echo "ok   ohne Remote (Pflicht aus): Exit 0"; else echo "FAIL ohne Remote: Exit != 0"; cat "$T/out"; FAIL=1; fi
eq "ohne Remote: WARN im Log" "$(grep -c 'WARN: BACKUP_REMOTE leer' "$T/out")" 1
eq "ohne Remote: Alarm" "$(grep -c 'BACKUP_REMOTE leer' "$T/alerts")" 1

# ===== 3) BACKUP_REMOTE leer, BACKUP_REQUIRE_REMOTE=1: Exit != 0 + Alarm =====
reset_dir
write_env "BACKUP_GPG_RECIPIENT_FILE=$T/backup.pub.asc" "BACKUP_REQUIRE_REMOTE=1"
if run_backup; then echo "FAIL Remote-Pflicht: haette Exit != 0 liefern muessen"; FAIL=1
else echo "ok   Remote-Pflicht ohne Remote -> Exit != 0"; fi
eq "Remote-Pflicht: lokale Archive trotzdem da" "$(count '*.gpg')" 3
[ "$(alerts)" -ge 1 ] && echo "ok   Remote-Pflicht: Alarm" || { echo "FAIL Remote-Pflicht: kein Alarm"; FAIL=1; }

# ===== 4) Bucket-Export faellt aus: alte Bucket-Archive bleiben ALLE =====
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote"
seed bucket .tar.gz.gpg 20 25 30 40 50
seed lumen-db .sql.gz.gpg 20 25 30 40 50
seed keycloak-db .sql.gz.gpg 20 25 30 40 50
if FAKE_BUCKET_FAIL=1 run_backup; then echo "FAIL Bucket-Ausfall: Exit 0"; FAIL=1
else echo "ok   Bucket-Ausfall -> Exit != 0"; fi
eq "Bucket-Ausfall: alle 5 alten Bucket-Archive bleiben" "$(count 'bucket-*')" 5
# DB-Klassen liefen erfolgreich -> Retention: neuestes (heute) + 2 alte = 3.
eq "DB-Klasse erfolgreich: N=3 neueste bleiben" "$(count 'lumen-db-*')" 3
eq "KC-DB-Klasse erfolgreich: N=3 neueste bleiben" "$(count 'keycloak-db-*')" 3
eq "neuester lumen-db-Dump ist der von heute" \
  "$(find "$BK" -maxdepth 1 -name "lumen-db-$(date +%Y%m%d)-*" | wc -l | tr -d ' ')" 1
eq "Bucket-Ausfall: Alarm" "$(grep -c 'bucket' "$T/alerts")" 1
eq "Bucket-Ausfall: DB-Dumps gehen trotzdem offsite" \
  "$(find "$T/remote" -name 'lumen-db-*' | wc -l | tr -d ' ')" 3

# ===== 5) DB-Dump faellt aus: Bucket laeuft trotzdem, DB-Retention pausiert =====
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote"
seed lumen-db .sql.gz.gpg 20 25 30 40 50
seed bucket .tar.gz.gpg 20 25 30 40 50
if FAKE_DB_FAIL=1 run_backup; then echo "FAIL DB-Ausfall: Exit 0"; FAIL=1
else echo "ok   DB-Ausfall -> Exit != 0"; fi
eq "DB-Ausfall: alle 5 alten DB-Dumps bleiben" "$(count 'lumen-db-*')" 5
eq "DB-Ausfall: Bucket trotzdem gesichert + Retention" "$(count 'bucket-*')" 3
eq "DB-Ausfall: KC-DB trotzdem gesichert" "$(count 'keycloak-db-*')" 1

# ===== 6) Retention: juenger als RETENTION_DAYS bleibt immer =====
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote" "BACKUP_BUCKET_KEEP=0"
seed bucket .tar.gz.gpg 1 2 3 4 5 20
seed bucket-minio-migration .tar.gz.gpg 3
run_backup || { echo "FAIL Retention-Lauf: Exit != 0"; cat "$T/out"; FAIL=1; }
# heute + 5 junge bleiben, nur das 20 Tage alte geht (nicht unter den 3 neuesten).
eq "junge Archive bleiben, altes geht" "$(count 'bucket-2*')" 6
eq "Migrationsarchiv (eigene Klasse, jung) bleibt" "$(count 'bucket-minio-migration-*')" 1

# ===== 7) Ohne jede Verschluesselung: Abbruch + Alarm =====
reset_dir
write_env
if run_backup; then echo "FAIL ohne Verschluesselung: Exit 0"; FAIL=1
else echo "ok   ohne Verschluesselung -> Abbruch"; fi
eq "ohne Verschluesselung: keine Archive" "$(find "$BK" -maxdepth 1 -type f | wc -l | tr -d ' ')" 0
[ "$(alerts)" -ge 1 ] && echo "ok   ohne Verschluesselung: Alarm" || { echo "FAIL ohne Verschluesselung: kein Alarm"; FAIL=1; }

# ===== 8) Privater Schluessel liegt auf dem Host: Warnung + Alarm =====
reset_dir
GNUPGHOME="$T/gnupg-keys" gpg --batch --quiet --pinentry-mode loopback --passphrase '' \
  --export-secret-keys "$FPR" | GNUPGHOME="$T/gnupg-host" gpg --batch --quiet --import 2>/dev/null
write_env "BACKUP_GPG_RECIPIENT_FILE=$T/backup.pub.asc" "BACKUP_REMOTE=$T/remote"
run_backup || { echo "FAIL privater Schluessel: Exit != 0"; cat "$T/out"; FAIL=1; }
eq "privater Schluessel auf dem Host: WARN" "$(grep -c 'WARN: privater Schluessel' "$T/out")" 1
eq "privater Schluessel auf dem Host: Alarm" "$(grep -c 'privater Schluessel' "$T/alerts")" 1

# ===== 9) Zu wenig Platz fuer den Bucket-Export: Bucket-Klasse faellt aus,
# DB-Dumps laufen trotzdem, keine halbe Bucket-Datei, Alarm, Exit 1 =====
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote" "BACKUP_FREE_MARGIN_MB=0"
OLD_TS="$(date -d '-2 days' +%Y%m%d-%H%M%S)"
head -c 2097152 /dev/zero > "$BK/bucket-$OLD_TS.tar.gz.gpg"   # 2 MiB letztes Archiv
touch -d '-2 days' "$BK/bucket-$OLD_TS.tar.gz.gpg"
if FAKE_DF_AVAIL_KB=1024 run_backup; then echo "FAIL Platzmangel: Exit 0"; FAIL=1
else echo "ok   Platzmangel -> Exit != 0"; fi
eq "Platzmangel: kein neues Bucket-Archiv" "$(find "$BK" -maxdepth 1 -name "bucket-$(date +%Y%m%d)-*" | wc -l | tr -d ' ')" 0
eq "Platzmangel: altes Bucket-Archiv bleibt" "$(count 'bucket-*')" 1
eq "Platzmangel: lumen-db-Dump trotzdem da" "$(count 'lumen-db-*')" 1
eq "Platzmangel: keycloak-db-Dump trotzdem da" "$(count 'keycloak-db-*')" 1
eq "Platzmangel: Alarm nennt den Platz" "$(grep -c 'Platz' "$T/alerts" || true)" 1
eq "Platzmangel: Bucket als fehlgeschlagen gemeldet" "$(grep -c 'fehlgeschlagen: bucket' "$T/alerts" || true)" 1
# Gegenprobe: genug Platz -> Export laeuft.
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote" "BACKUP_FREE_MARGIN_MB=0"
head -c 2097152 /dev/zero > "$BK/bucket-$OLD_TS.tar.gz.gpg"
touch -d '-2 days' "$BK/bucket-$OLD_TS.tar.gz.gpg"
if FAKE_DF_AVAIL_KB=100000000 run_backup; then echo "ok   genug Platz -> Exit 0"; else echo "FAIL genug Platz: Exit != 0"; cat "$T/out"; FAIL=1; fi
eq "genug Platz: neues Bucket-Archiv" "$(find "$BK" -maxdepth 1 -name "bucket-$(date +%Y%m%d)-*" | wc -l | tr -d ' ')" 1
eq "genug Platz: kein Alarm" "$(alerts)" 0

# ===== 10) Bucket-Archive: hoechstens BACKUP_BUCKET_KEEP behalten (Default 3) =====
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote"
seed bucket .tar.gz.gpg 1 2 3 4
seed lumen-db .sql.gz.gpg 1 2 3 4
run_backup || { echo "FAIL Bucket-Obergrenze: Exit != 0"; cat "$T/out"; FAIL=1; }
eq "Bucket-Obergrenze Default: 3 neueste bleiben" "$(count 'bucket-2*')" 3
eq "Bucket-Obergrenze gilt nicht fuer DB-Dumps" "$(count 'lumen-db-*')" 5
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote" "BACKUP_BUCKET_KEEP=1"
seed bucket .tar.gz.gpg 1 2
run_backup || { echo "FAIL BACKUP_BUCKET_KEEP=1: Exit != 0"; cat "$T/out"; FAIL=1; }
eq "BACKUP_BUCKET_KEEP=1: nur das heutige bleibt" "$(count 'bucket-2*')" 1
eq "BACKUP_BUCKET_KEEP=1: das heutige ist es" "$(find "$BK" -maxdepth 1 -name "bucket-$(date +%Y%m%d)-*" | wc -l | tr -d ' ')" 1

# ===== 11) BACKUP_SKIP_BUCKET=1 (Vor-Deploy-Backup): nur DB-Dumps, Exit 0 =====
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote"
seed bucket .tar.gz.gpg 20 25 30 40
if BACKUP_SKIP_BUCKET=1 run_backup; then echo "ok   ohne Bucket: Exit 0"; else echo "FAIL ohne Bucket: Exit != 0"; cat "$T/out"; FAIL=1; fi
eq "ohne Bucket: kein neues Bucket-Archiv" "$(find "$BK" -maxdepth 1 -name "bucket-$(date +%Y%m%d)-*" | wc -l | tr -d ' ')" 0
eq "ohne Bucket: alte Bucket-Archive unangetastet" "$(count 'bucket-*')" 4
eq "ohne Bucket: DB-Dumps da" "$(count 'lumen-db-*')" 1
eq "ohne Bucket: kein Alarm" "$(alerts)" 0
eq "deploy.sh: Vor-Deploy-Backup ohne Bucket" \
  "$(grep -c 'BACKUP_SKIP_BUCKET=1 bash deployment/backup.sh' "$ROOT/deployment/deploy.sh" || true)" 1

# ===== 12) Verschwundene Objekte im Bucket-Export: Alarm, Backup bleibt ok =====
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote"
if FAKE_VANISHED=2 run_backup; then echo "ok   verschwundene Objekte: Exit 0"; else echo "FAIL verschwundene Objekte: Exit != 0"; cat "$T/out"; FAIL=1; fi
eq "verschwundene Objekte: Alarm" "$(grep -c '2 Objekte.*verschwunden' "$T/alerts" || true)" 1
eq "verschwundene Objekte: Statistik im Log" "$(grep -c '2 verschwunden' "$T/out" || true)" 1

# ===== 13) Ohne REPO_DIR (Cron): Skript nimmt sein eigenes Checkout =====
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote"
cp "$ROOT/deployment/backup.sh" "$T/repo/deployment/backup.sh"
rc=0
( cd / && env -u REPO_DIR BACKUP_DIR="$BK" GNUPGHOME="$T/gnupg-host" PATH="$T/bin:$PATH" \
    bash "$T/repo/deployment/backup.sh" > "$T/out" 2>&1 ) || rc=$?
eq "ohne REPO_DIR: Exit 0" "$rc" 0
[ "$rc" = 0 ] || cat "$T/out"
eq "ohne REPO_DIR: 3 Archive" "$(count '*.gpg')" 3
rm -f "$T/repo/deployment/backup.sh"

[ "$FAIL" = 0 ] && echo "ALLE TESTS OK" || { echo "TESTS FEHLGESCHLAGEN"; exit 1; }
