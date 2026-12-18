#!/usr/bin/env bash
# Tests fuer deployment/backup.sh: Verschluesselung (asymmetrisch/symmetrisch),
# Retention pro Klasse (nur nach Erfolg, immer die N neuesten behalten),
# Offsite-Pflicht und Alarm bei Exit != 0. Seit N9 ohne Bucket-Klasse.
# docker ist ein Fake im PATH (nur pg_dump; jeder andere Aufruf, z. B. ein
# alter s3_archive-Export, ist ein Fehler), gpg + rsync sind echt.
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
  "exec lumen-db pg_dump -U lumen keycloak") [ "\${FAKE_KC_FAIL:-0}" = 1 ] && exit 1; echo "-- dump keycloak" ;;
  *) echo "fake docker: unerwartet: \$*" >&2; echo "\$*" >> "$T/docker-unerwartet"; exit 2 ;;
esac
EOF
chmod +x "$T/bin/docker"
write_env() { # weitere KEY=WERT-Zeilen als Argumente
  {
    echo "POSTGRES_USER=lumen"
    echo "POSTGRES_DB=lumen"
    echo "ALERT_CMD='cat >> $T/alerts'"
    printf '%s\n' "$@"
  } > "$T/repo/deployment/.env"
  chmod 600 "$T/repo/deployment/.env"
}

BK="$T/backups"
reset_dir() { rm -rf "$BK" "$T/remote"; mkdir -p "$BK" "$T/remote"; : > "$T/alerts"; rm -f "$T/docker-unerwartet"; }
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
eq "asymmetrisch: 2 verschluesselte Archive (nur DBs)" "$(count '*.gpg')" 2
eq "asymmetrisch: kein Bucket-Archiv" "$(count 'bucket-*')" 0
eq "kein docker-Aufruf ausser pg_dump" "$(cat "$T/docker-unerwartet" 2>/dev/null || true)" ""
eq "asymmetrisch: kein Klartext liegt herum" "$(find "$BK" -maxdepth 1 -type f ! -name '*.gpg' | wc -l | tr -d ' ')" 0
F="$(find "$BK" -maxdepth 1 -name 'lumen-db-*.sql.gz.gpg' | head -1)"
eq "mit privatem Schluessel entschluesselbar" \
  "$(GNUPGHOME="$T/gnupg-keys" gpg --batch --quiet -d "$F" 2>/dev/null | gunzip)" "-- dump lumen"
if GNUPGHOME="$T/gnupg-host" gpg --batch --quiet -d "$F" >/dev/null 2>&1; then
  echo "FAIL Host kann ohne privaten Schluessel entschluesseln"; FAIL=1
else echo "ok   Host kann nicht entschluesseln (kein privater Schluessel)"; fi
eq "Offsite-Kopie: 2 Dateien" "$(find "$T/remote" -type f -name '*.gpg' | wc -l | tr -d ' ')" 2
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
eq "Remote-Pflicht: lokale Archive trotzdem da" "$(count '*.gpg')" 2
[ "$(alerts)" -ge 1 ] && echo "ok   Remote-Pflicht: Alarm" || { echo "FAIL Remote-Pflicht: kein Alarm"; FAIL=1; }

# ===== 4) Keycloak-Dump faellt aus: alte KC-Dumps bleiben ALLE =====
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote"
seed lumen-db .sql.gz.gpg 20 25 30 40 50
seed keycloak-db .sql.gz.gpg 20 25 30 40 50
if FAKE_KC_FAIL=1 run_backup; then echo "FAIL KC-Ausfall: Exit 0"; FAIL=1
else echo "ok   KC-Ausfall -> Exit != 0"; fi
eq "KC-Ausfall: alle 5 alten KC-Dumps bleiben" "$(count 'keycloak-db-*')" 5
# lumen-db lief erfolgreich -> Retention: neuestes (heute) + 2 alte = 3.
eq "DB-Klasse erfolgreich: N=3 neueste bleiben" "$(count 'lumen-db-*')" 3
eq "neuester lumen-db-Dump ist der von heute" \
  "$(find "$BK" -maxdepth 1 -name "lumen-db-$(date +%Y%m%d)-*" | wc -l | tr -d ' ')" 1
eq "KC-Ausfall: Alarm" "$(grep -c 'keycloak-db' "$T/alerts")" 1
eq "KC-Ausfall: DB-Dumps gehen trotzdem offsite" \
  "$(find "$T/remote" -name 'lumen-db-*' | wc -l | tr -d ' ')" 3

# ===== 5) DB-Dump faellt aus: KC laeuft trotzdem, DB-Retention pausiert =====
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote"
seed lumen-db .sql.gz.gpg 20 25 30 40 50
if FAKE_DB_FAIL=1 run_backup; then echo "FAIL DB-Ausfall: Exit 0"; FAIL=1
else echo "ok   DB-Ausfall -> Exit != 0"; fi
eq "DB-Ausfall: alle 5 alten DB-Dumps bleiben" "$(count 'lumen-db-*')" 5
eq "DB-Ausfall: KC-DB trotzdem gesichert" "$(count 'keycloak-db-*')" 1

# ===== 6) Retention: juenger als RETENTION_DAYS bleibt immer; Altlasten =====
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote"
seed lumen-db .sql.gz.gpg 1 2 3 4 5 20
seed bucket .tar.gz.gpg 1 20 50
seed bucket-minio-migration .tar.gz.gpg 3
seed bucket-minio-migration .tar.gz.gpg 30
run_backup || { echo "FAIL Retention-Lauf: Exit != 0"; cat "$T/out"; FAIL=1; }
# heute + 5 junge bleiben, nur das 20 Tage alte geht (nicht unter den 3 neuesten).
eq "junge Archive bleiben, altes geht" "$(count 'lumen-db-*')" 6
eq "alte Bucket-Archive: nur das junge bleibt (14 Tage, ohne Mindestanzahl)" "$(count 'bucket-2*')" 1
eq "Altlast-Retention im Log" "$(grep -c 'Retention: Altlast bucket-' "$T/out" || true)" 3
eq "kein neues Bucket-Archiv" "$(find "$BK" -maxdepth 1 -name "bucket-$(date +%Y%m%d)-*" | wc -l | tr -d ' ')" 0
eq "Migrationsarchiv: junges bleibt, altes geht" "$(count 'bucket-minio-migration-*')" 1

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

# ===== 9) deploy.sh: Vor-Deploy-Backup ohne Bucket-Schalter =====
eq "deploy.sh: Vor-Deploy-Backup" \
  "$(grep -c '^[[:space:]]*bash deployment/backup.sh' "$ROOT/deployment/deploy.sh" || true)" 1
eq "deploy.sh: kein BACKUP_SKIP_BUCKET mehr" \
  "$(grep -c 'BACKUP_SKIP_BUCKET' "$ROOT/deployment/deploy.sh" || true)" 0

# ===== 13) Ohne REPO_DIR (Cron): Skript nimmt sein eigenes Checkout =====
reset_dir
write_env "BACKUP_PASSPHRASE_FILE=$T/passphrase" "BACKUP_REMOTE=$T/remote"
cp "$ROOT/deployment/backup.sh" "$T/repo/deployment/backup.sh"
rc=0
( cd / && env -u REPO_DIR BACKUP_DIR="$BK" GNUPGHOME="$T/gnupg-host" PATH="$T/bin:$PATH" \
    bash "$T/repo/deployment/backup.sh" > "$T/out" 2>&1 ) || rc=$?
eq "ohne REPO_DIR: Exit 0" "$rc" 0
[ "$rc" = 0 ] || cat "$T/out"
eq "ohne REPO_DIR: 2 Archive" "$(count '*.gpg')" 2
rm -f "$T/repo/deployment/backup.sh"

[ "$FAIL" = 0 ] && echo "ALLE TESTS OK" || { echo "TESTS FEHLGESCHLAGEN"; exit 1; }
