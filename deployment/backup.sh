#!/usr/bin/env bash
# Lumen · light — Backup (Postgres lumen + keycloak DB).
# Auf dem VPS:  bash deployment/backup.sh    (taeglich per cron, deploy.sh
# legt einen Eintrag an, falls keiner existiert):
#
#   45 2 * * *  cd /opt/lumen && bash deployment/backup.sh >> /opt/lumen/backup.log 2>&1
#
# Verschluesselung (in dieser Reihenfolge, die erste gesetzte gewinnt):
#   1. BACKUP_GPG_RECIPIENT_FILE  Public-Key-Datei (gpg --recipient-file)  EMPFOHLEN
#   2. BACKUP_GPG_RECIPIENT       Key-ID/Fingerprint im gpg-Keyring des Users
#   3. BACKUP_PASSPHRASE_FILE     symmetrisch (AES256), Passphrase liegt auf dem Host
# Asymmetrisch: der private Schluessel liegt NUR offline (Passwortmanager/
# Restore-Rechner) — ein kompromittierter Host kann seine Backups nicht lesen.
# Liegt er doch im Keyring des Hosts, gibt es WARN + Alarm.
#
# Offsite: rsync nach BACKUP_REMOTE. Leer -> WARN + Alarm, mit
# BACKUP_REQUIRE_REMOTE=1 zusaetzlich Exit != 0. Restore + Offsite-Einrichtung:
# infra/deployment-runbook.md, Abschnitt Backup.
#
# Aufbewahrung (so auch in der Datenschutzerklaerung genannt):
#   - lokal: je Klasse (lumen-db, keycloak-db) Archive aelter als
#     RETENTION_DAYS (Default 14) loeschen — aber NUR, wenn diese Klasse im
#     aktuellen Lauf erfolgreich war, und immer die BACKUP_KEEP_MIN (Default 3)
#     neuesten Archive der Klasse behalten. Ein dauerhaft ausfallender Export
#     raeumt so nie das letzte gute Archiv ab.
#   - Altlasten: seit N9 gibt es keinen Bucket mehr (Garage entfernt). Alte
#     bucket-<zeit>.tar.gz[.gpg]-Archive fasst dieses Skript nicht mehr an;
#     sie gehen zusammen mit den Garage-Volumes nach Manuels Freigabe
#     (deployment/runbook-n9.md). MinIO-Reste laufen nach RETENTION_DAYS aus.
#   - offsite: 30 Tage, ausgefuehrt AM ZIEL per Cron des Backup-Users (dieses
#     Script loescht dort bewusst nichts, rsync ohne --delete):
#       15 4 * * *  find /srv/lumen -maxdepth 1 -type f -name '*.gpg' -mtime +30 -delete
#
# Exit-Code: != 0, wenn IRGENDEINE Klasse oder die Offsite-Kopie fehlschlaegt;
# die uebrigen Klassen laufen trotzdem und gehen offsite. Jeder Exit != 0
# alarmiert (ALERT_CMD, siehe deployment/lib/ops.sh). Abgebrochene Laeufe
# hinterlassen KEINE unverschluesselten Teil-Dateien (trap unten).
set -euo pipefail
# Dumps enthalten Passwort-Hashes (Keycloak) + personenbezogene Daten ->
# nur fuer den ausfuehrenden User lesbar.
umask 077

# Ohne REPO_DIR (Cron) das eigene Checkout, nicht fest /opt/lumen.
REPO_DIR="${REPO_DIR:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
# Aufrufer-Env schlaegt .env (load_dotenv ueberschreibt sonst).
_BACKUP_DIR_ENV="${BACKUP_DIR:-}"

cd "$REPO_DIR"
# shellcheck source=lib/env.sh
. deployment/lib/env.sh
# shellcheck source=lib/ops.sh
. deployment/lib/ops.sh

TS="$(date +%Y%m%d-%H%M%S)"
EXT=""
CURRENT=""
BACKUP_DIR=""
SUMMARY="Abbruch vor dem ersten Archiv"

# Aufraeumen + Alarm bei Abbruch/Fehler (pg_dump, gzip, gpg, Signal): die
# gerade geschriebene Datei ($CURRENT) ist unvollstaendig -> samt evtl. halbem
# .gpg weg. Im Verschluesselungs-Modus zusaetzlich JEDE unversiegelte
# Klartext-Datei dieses Laufs entfernen — Klartext-Dumps duerfen nie liegen bleiben.
on_exit() {
  local rc=$?
  if [ -n "$CURRENT" ]; then
    rm -f -- "$CURRENT" "$CURRENT.gpg"
  fi
  if [ "$EXT" = ".gpg" ] && [ -n "$BACKUP_DIR" ]; then
    rm -f -- "$BACKUP_DIR"/*-"$TS".sql.gz
  fi
  if [ "$rc" != 0 ]; then
    alert "Backup $TS fehlgeschlagen (rc=$rc): $SUMMARY"
  fi
  return "$rc"
}
trap on_exit EXIT
trap 'exit 130' INT TERM

# .env als Daten laden, nicht als Shell-Code sourcen; Secrets nur fuer den
# ausfuehrenden User lesbar (Review L10/L11).
ensure_private_file deployment/.env || exit 1
load_dotenv deployment/.env || exit 1
BACKUP_DIR="$(resolve_backup_dir "$_BACKUP_DIR_ENV")"
RETENTION_DAYS="${RETENTION_DAYS:-14}"
BACKUP_KEEP_MIN="${BACKUP_KEEP_MIN:-3}"
[[ "$RETENTION_DAYS" =~ ^[0-9]+$ ]] || { SUMMARY="RETENTION_DAYS ungueltig"; echo "FEHLER: $SUMMARY"; exit 1; }
[[ "$BACKUP_KEEP_MIN" =~ ^[1-9][0-9]*$ ]] || { SUMMARY="BACKUP_KEEP_MIN muss >= 1 sein"; echo "FEHLER: $SUMMARY"; exit 1; }
mkdir -p "$BACKUP_DIR"
chmod 700 "$BACKUP_DIR"

# --- Verschluesselung waehlen ---
RCPT_FILE="${BACKUP_GPG_RECIPIENT_FILE:-}"
RCPT="${BACKUP_GPG_RECIPIENT:-}"
PASSFILE="${BACKUP_PASSPHRASE_FILE:-}"
GPG_ENC=()
FPRS=()
if [ -n "$RCPT_FILE" ]; then
  [ -r "$RCPT_FILE" ] || { SUMMARY="BACKUP_GPG_RECIPIENT_FILE $RCPT_FILE nicht lesbar"; echo "FEHLER: $SUMMARY"; exit 1; }
  mapfile -t FPRS < <(gpg --batch --with-colons --import-options show-only --import "$RCPT_FILE" 2>/dev/null \
                        | awk -F: '$1 == "fpr" {print $10}')
  [ "${#FPRS[@]}" -gt 0 ] || { SUMMARY="$RCPT_FILE enthaelt keinen gpg-Public-Key"; echo "FEHLER: $SUMMARY"; exit 1; }
  GPG_ENC=(--encrypt --recipient-file "$RCPT_FILE")
  echo "   Verschluesselung: asymmetrisch (Public-Key-Datei, ${FPRS[0]})"
elif [ -n "$RCPT" ]; then
  gpg --batch --list-keys "$RCPT" >/dev/null 2>&1 \
    || { SUMMARY="BACKUP_GPG_RECIPIENT $RCPT nicht im gpg-Keyring"; echo "FEHLER: $SUMMARY"; exit 1; }
  mapfile -t FPRS < <(gpg --batch --with-colons --list-keys "$RCPT" 2>/dev/null | awk -F: '$1 == "fpr" {print $10}')
  GPG_ENC=(--encrypt --trust-model always --recipient "$RCPT")
  echo "   Verschluesselung: asymmetrisch (Keyring, $RCPT)"
elif [ -n "$PASSFILE" ] && [ -r "$PASSFILE" ]; then
  ensure_private_file "$PASSFILE" || exit 1
  GPG_ENC=(--symmetric --cipher-algo AES256 --passphrase-file "$PASSFILE")
  echo "   Verschluesselung: symmetrisch (Passphrase liegt auf dem Host; empfohlen: BACKUP_GPG_RECIPIENT_FILE)"
elif [ "${BACKUP_ALLOW_PLAINTEXT:-0}" = "1" ]; then
  # Bewusst unverschluesselt (z.B. lokaler Test) — dann auch KEIN Offsite.
  echo "   WARN: BACKUP_ALLOW_PLAINTEXT=1 — Backup UNVERSCHLUESSELT, kein Offsite"
else
  SUMMARY="keine Verschluesselung konfiguriert (BACKUP_GPG_RECIPIENT_FILE oder BACKUP_PASSPHRASE_FILE)"
  echo "FEHLER: $SUMMARY (siehe infra/deployment-runbook.md)"
  exit 1
fi
if [ "${#GPG_ENC[@]}" -gt 0 ]; then
  EXT=".gpg"
  seal() { gpg --batch --yes --quiet "${GPG_ENC[@]}" -o "$1.gpg" "$1" && rm -f -- "$1"; }
else
  seal() { :; }
fi
# Asymmetrisch hat nur Sinn, wenn der private Schluessel NICHT hier liegt.
for fpr in "${FPRS[@]}"; do
  if gpg --batch --list-secret-keys "$fpr" >/dev/null 2>&1; then
    echo "   WARN: privater Schluessel $fpr liegt im gpg-Keyring dieses Hosts — offline verwahren und hier loeschen"
    alert "Backup: privater Schluessel $fpr liegt auf dem Host (gpg --delete-secret-keys, nur offline aufbewahren)"
    break
  fi
done
if [ "${#FPRS[@]}" -gt 0 ] && [ -n "$PASSFILE" ] && [ -e "$PASSFILE" ]; then
  echo "   HINWEIS: $PASSFILE wird nicht mehr genutzt — offline sichern (Altbackups), dann vom Host loeschen"
fi

OK_CLASSES=()
FAILED_CLASSES=()

# Eine Backup-Klasse: Befehl -> gzip -> Datei -> seal. Fehler beenden das
# Script NICHT (die anderen Klassen sollen trotzdem laufen und offsite gehen),
# fuehren aber am Ende zu Exit 1. $CURRENT im Haupt-Shell setzen (nicht in einer
# Subshell), damit der EXIT-Trap die offene Datei kennt. Im if-Kontext greift
# set -e nicht -> Status per pipefail + && verketten.
run_class() { # klasse endung befehl...
  local cls="$1" suffix="$2"
  shift 2
  CURRENT="$BACKUP_DIR/$cls-$TS$suffix"
  if "$@" | gzip > "$CURRENT" && seal "$CURRENT"; then
    CURRENT=""
    OK_CLASSES+=("$cls")
    echo "   $cls -> $cls-$TS$suffix$EXT"
  else
    rm -f -- "$CURRENT" "$CURRENT.gpg"
    CURRENT=""
    FAILED_CLASSES+=("$cls")
    echo "   FEHLER: $cls fehlgeschlagen (alte $cls-Archive bleiben unangetastet)"
  fi
}

# Retention einer Klasse: nur Laufarchive "<klasse>-YYYYMMDD-HHMMSS.sql.gz[.gpg]"
# (der Zeitstempel im Namen sortiert chronologisch). Die BACKUP_KEEP_MIN
# neuesten bleiben immer, von den uebrigen gehen die aelter als RETENTION_DAYS.
prune_class() {
  local cls="$1" f i=0
  while IFS= read -r f; do
    i=$((i + 1))
    [ "$i" -le "$BACKUP_KEEP_MIN" ] && continue
    if [ -n "$(find "$BACKUP_DIR/$f" -maxdepth 0 -mtime "+$RETENTION_DAYS")" ]; then
      rm -f -- "${BACKUP_DIR:?}/$f"
      echo "   Retention: $f entfernt"
    fi
  done < <(find "$BACKUP_DIR" -maxdepth 1 -type f -regextype posix-extended \
             -regex ".*/$cls-[0-9]{8}-[0-9]{6}\\.sql\\.gz(\\.gpg)?" -printf '%f\n' \
           | LC_ALL=C sort -r)
}

echo "==> Postgres-Dumps ($TS)"
# pg_dump als Superuser (POSTGRES_USER, lokaler Socket). Die Dumps enthalten
# die Owner (lumen_migrator / keycloak) — Restore siehe Runbook.
run_class lumen-db .sql.gz docker exec lumen-db pg_dump -U "$POSTGRES_USER" "$POSTGRES_DB"
run_class keycloak-db .sql.gz docker exec lumen-db pg_dump -U "$POSTGRES_USER" keycloak

echo "==> Retention: aelter als ${RETENTION_DAYS} Tage, je Klasse mind. ${BACKUP_KEEP_MIN} behalten"
for cls in lumen-db keycloak-db; do
  if [[ " ${OK_CLASSES[*]} " == *" $cls "* ]]; then
    prune_class "$cls"
  else
    echo "   $cls: Lauf fehlgeschlagen -> keine Retention"
  fi
done
# Altlasten: Einmal-Archiv der MinIO-Migration und MinIO-Spiegel-Verzeichnisse
# (bis 2026-10) laufen nach Alter aus. bucket-<zeit>-Archive (Garage bis N9)
# bleiben bis zur Freigabe im Runbook.
find "$BACKUP_DIR" -maxdepth 1 -type f -name "bucket-minio-migration-*" -mtime "+${RETENTION_DAYS}" -delete
find "$BACKUP_DIR" -maxdepth 1 -type d -name "minio-*" -mtime "+${RETENTION_DAYS}" -exec rm -rf {} +

OFFSITE_FAILED=0
if [ -n "${BACKUP_REMOTE:-}" ]; then
  if [ "$EXT" != ".gpg" ]; then
    echo "   WARN: unverschluesselt -> keine Offsite-Kopie"
  else
    echo "==> Offsite-Kopie nach $BACKUP_REMOTE"
    # Nur verschluesselte Dateien. KEIN --delete: wer lokal Backups loescht
    # (Angreifer, Bug), soll die Offsite-Historie nicht mitloeschen koennen —
    # Retention am Ziel: fest 30 Tage per Ziel-Cron (siehe Kopf).
    if rsync -a --include="*.gpg" --exclude="*" "$BACKUP_DIR/" "$BACKUP_REMOTE/"; then
      echo "   Offsite OK"
    else
      echo "   FEHLER: Offsite-Kopie fehlgeschlagen"
      OFFSITE_FAILED=1
    fi
  fi
elif [ "${BACKUP_REQUIRE_REMOTE:-0}" = "1" ]; then
  echo "   FEHLER: BACKUP_REMOTE leer, aber BACKUP_REQUIRE_REMOTE=1 — Backup liegt nur auf diesem Host"
  OFFSITE_FAILED=1
else
  echo "   WARN: BACKUP_REMOTE leer — Backup liegt nur auf diesem Host"
  alert "Backup $TS: BACKUP_REMOTE leer — Backup liegt nur auf diesem Host (kein Offsite)"
fi

if [ "${#FAILED_CLASSES[@]}" -gt 0 ] || [ "$OFFSITE_FAILED" != 0 ]; then
  SUMMARY="fehlgeschlagen: ${FAILED_CLASSES[*]:-}${FAILED_CLASSES[*]:+ }$([ "$OFFSITE_FAILED" != 0 ] && echo offsite)"
  echo "==> Backup UNVOLLSTAENDIG ($TS): $SUMMARY"
  exit 1
fi
echo "==> Backup fertig ($TS) in $BACKUP_DIR"
