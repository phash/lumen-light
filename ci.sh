#!/usr/bin/env bash
# Pruefschritte fuer tb-ci (ersetzt .github/workflows/ci.yml) plus Desktop-Workspace.
# Laeuft alle Gates durch und meldet am Ende, welche rot waren (Exit != 0, wenn eines rot ist).
# Aufruf auf testbox: tb-run 'lumen:ci (...)' -- bash -lc 'cd ~/work/lumen && ./ci.sh'
# Bewusst ohne -e: jedes Gate laeuft, Fehler werden in FAILED gesammelt.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
FAILED=()

gate() {
    local name="$1"
    shift
    echo "=== ${name}"
    if "$@"; then
        echo "=== ${name}: ok"
    else
        echo "=== ${name}: FEHLER"
        FAILED+=("${name}")
    fi
}

desktop_ci() {
    # Ohne Debuginfo und Inkrement: target/debug ~2,4 GB statt ~20 GB (geteilte testbox-Platte;
    # der tb-ci-Lauf auf 52012c1 lief daran voll). Prueft dasselbe.
    export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
    export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
    export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"
    # LibRaw kommt als Submodule; ein frischer Clone (tb-ci) hat es noch nicht.
    if [ ! -f "$ROOT/desktop/crates/libraw-sys/vendor/LibRaw/libraw/libraw.h" ]; then
        git -C "$ROOT" submodule update --init || return 1
    fi
    # Decode-Tests duerfen in CI nicht still SKIPpen: Korpus holen (idempotent), Pflicht setzen.
    # Entscheidung F4: auf testbox liegt der Korpus auf /srv/tbdata, nie auf der Systemplatte
    # (tb-ci-Checkouts verlieren raw-samples bei jedem `git clean -x`; das Skript legt den Symlink an).
    bash "$ROOT/scripts/tests/test-fetch-test-images.sh" || return 1
    if [ "$(hostname)" = testbox ] && [ -z "${LUMEN_CORPUS_DIR:-}" ]; then
        export LUMEN_CORPUS_DIR=/srv/tbdata/archive/work/lumen-raw-samples
    fi
    # testbox (i5-9400) hat F16C/FMA/AVX2: der Half-Upload-Test darf dort nicht SKIPpen
    # (Abschluss-Review N7 R1 gpu-raw).
    if [ "$(hostname)" = testbox ]; then
        export LUMEN_REQUIRE_F16C=1
    fi
    bash "$ROOT/scripts/fetch-test-images.sh" || return 1
    # Aufraeum-Test von n6-loopfs.sh mit Fake-sudo/-mount (Review r2 EXPORTBENCH-4), ohne Root.
    (cd "$ROOT/desktop" && bash scripts/n6-loopfs-test.sh) || return 1
    LUMEN_REQUIRE_FIXTURES=1 make -C "$ROOT/desktop" ci || return 1
    # Leistungs-Gate (Ruling 12, Profil testbox = UHD 630); fehlt die Datei, ist das Gate rot.
    # Ein rotes Frame-Gate wird einmal wiederholt und zaehlt nur rot, wenn auch die
    # Wiederholung rot ist (Manuel 2026-12-09, 4C; wie die Regel der Serien).
    if [ "$(hostname)" = testbox ]; then
        (cd "$ROOT/desktop" && LUMEN_REQUIRE_FIXTURES=1 cargo run --release -p lumen-bench -- \
            --gate testbox --retry-red-frames --runs 5 \
            ../tests-fixtures/raw-samples/Nikon_Z6III_lossless.NEF) || return 1
        # N11 (Task 14): Schaerfe-Lauf je Bild (judge_file: Decode, Rauschmodell, Messung, Urteil)
        # nach den Lupen-Gates, nur BERICHT sharp_batch_ms_p50/p95 + vmhwm_mb (Ziel < 850 MB),
        # nie rot wegen eines Grenzwerts; fehlt die Messung (Exit != 0), ist das Gate rot.
        local sharp_json
        sharp_json="$(mktemp "${TMPDIR:-/tmp}/lumen-sharp-batch.XXXXXXXX.json")" || return 1
        (cd "$ROOT/desktop" && cargo run --release -p lumen-bench -- sharp-batch \
            ../tests-fixtures/raw-samples/Nikon_Z6III_lossless.NEF --runs 5 --out "$sharp_json")
        local sharp_rc=$?
        rm -f "$sharp_json"
        [ "$sharp_rc" -eq 0 ] || return 1
        # Katalog-Gates G1-G10 (N6 Task 21), --quick: G5 mit 1 000 Bildern; Bench-Daten
        # unter ~/work/lumen-bench-data (idempotent, nie tmpfs), lumen-bench startet das
        # Release-Binary lumen je App-Phase (LUMEN_DIAG=library, ohne Fenster).
        # Ergebnisdatei per mktemp (parallele tb-ci-Laeufe, Review r1 EB-9), danach weg.
        bash "$ROOT/desktop/scripts/catalog-corpus.sh" || return 1
        local katalog_json
        katalog_json="$(mktemp "${TMPDIR:-/tmp}/lumen-catalog-bench.XXXXXXXX.json")" || return 1
        (cd "$ROOT/desktop" && cargo build --release -p lumen -p lumen-bench &&
            cargo run --release -p lumen-bench -- catalog --gate testbox --quick \
                --out "$katalog_json")
        local rc=$?
        rm -f "$katalog_json"
        [ "$rc" -eq 0 ] || return 1
        # Batch-Apply-Gate (N7 Task 16, Ruling 13): 1 000 Bilder mit Standard-Gruppen,
        # Transaktion inkl. pending_writes, ohne Dateien zu schreiben.
        local batch_json
        batch_json="$(mktemp "${TMPDIR:-/tmp}/lumen-catalog-batch.XXXXXXXX.json")" || return 1
        (cd "$ROOT/desktop" && cargo run --release -p lumen-bench -- catalog-batch \
            --gate testbox --out "$batch_json")
        rc=$?
        rm -f "$batch_json"
        [ "$rc" -eq 0 ] || return 1
        # Kamera-Import und Export gegen ein echtes volles Dateisystem (Loop-ext4, sudo;
        # Review r1 EB-11, r2 EXPORTBENCH-5): `platte_voll*` duerfen hier nicht SKIPpen.
        (cd "$ROOT/desktop" && bash scripts/n6-card-tests.sh) || return 1
        # Haertung der ausgelieferten Binary (Review r2 RAW-4, RAW-8-Rest): LibRaw mit
        # Stack-Schutz und _FORTIFY_SOURCE, geprueft an den gelinkten Symbolen.
        local syms
        syms="$(readelf -Ws "$ROOT/desktop/target/release/lumen")" || return 1
        grep -q '__stack_chk_fail' <<<"$syms" &&
            grep -qE '__(memcpy|memmove|memset|sprintf|snprintf|vsnprintf|fprintf|strcpy|strncpy|strcat|fread)_chk' <<<"$syms" ||
            { echo "lumen: Haertung fehlt (readelf: __stack_chk_fail / __*_chk)" >&2; return 1; }
    fi
}

frontend_ci() {
    cd "$ROOT/frontend" || return 1
    pnpm install --frozen-lockfile &&
        pnpm lint &&
        pnpm exec tsc -b --noEmit &&
        pnpm run test:coverage &&
        VITE_KEYCLOAK_AUTHORITY=http://placeholder \
            VITE_KEYCLOAK_CLIENT_ID=placeholder \
            VITE_API_BASE=http://placeholder/api/v1 \
            pnpm build
}

backend_ci() {
    cd "$ROOT/backend" || return 1
    if [ ! -x .venv/bin/pytest ]; then
        python3 -m venv .venv || return 1
    fi
    .venv/bin/pip install -q --upgrade pip &&
        .venv/bin/pip install -q -r requirements.txt -r requirements-dev.txt &&
        TESTCONTAINERS_RYUK_DISABLED=true .venv/bin/pytest -q --cov=app --cov-report=term-missing
}

# Abhaengigkeits-Audit (Security-Audit 2026-11, B-1): rot bei bekannten
# Schwachstellen in Laufzeit-Abhaengigkeiten.
# - Backend: pip-audit (Version gepinnt in backend/requirements-audit.txt,
#   eigene venv ausserhalb des Repos) gegen backend/requirements.txt.
#   Ausnahmen: ID in backend/pip-audit-ignore.txt (mit Begruendung).
# - Frontend: pnpm audit --prod --audit-level=high. Ausnahmen ueber
#   "pnpm": {"auditConfig": {"ignoreGhsas": ["GHSA-..."]}} in
#   frontend/package.json (mit Begruendung im PR).
audit_ci() {
    local venv="${XDG_CACHE_HOME:-$HOME/.cache}/lumen-ci/pip-audit-venv"
    if [ ! -x "$venv/bin/pip-audit" ]; then
        python3 -m venv "$venv" || return 1
    fi
    "$venv/bin/pip" install -q -r "$ROOT/backend/requirements-audit.txt" || return 1
    local ignore=() id rest
    if [ -f "$ROOT/backend/pip-audit-ignore.txt" ]; then
        while read -r id rest; do
            case "$id" in '' | '#'*) continue ;; esac
            ignore+=(--ignore-vuln "$id")
        done <"$ROOT/backend/pip-audit-ignore.txt"
    fi
    "$venv/bin/pip-audit" --progress-spinner off -r "$ROOT/backend/requirements.txt" \
        "${ignore[@]}" || return 1
    cd "$ROOT/frontend" || return 1
    pnpm audit --prod --audit-level=high
}

# Shell-Skripte (Security-Audit 2026-11): shellcheck im gepinnten Image ueber
# Deploy-/Ops-Skripte, ci.sh, frontend/scripts und desktop/scripts. Severity "warning" (Info/
# Style bleiben Hinweise); Ausnahmen inline per "# shellcheck disable=SCxxxx"
# mit Begruendung.
SHELLCHECK_IMAGE="koalaman/shellcheck:v0.10.0@sha256:2097951f02e735b613f4a34de20c40f937a6c8f18ecb170612c88c34517221fb"
shellcheck_ci() {
    local files=()
    mapfile -t files < <(cd "$ROOT" && {
        find deployment -name '*.sh' -type f
        echo ci.sh
        find frontend/scripts -maxdepth 1 -name '*.sh' -type f
        find desktop/scripts -maxdepth 1 -name '*.sh' -type f
        echo desktop/packaging/linux/AppRun
    } | sort)
    [ "${#files[@]}" -gt 0 ] || return 1
    docker run --rm --network none -v "$ROOT:/mnt:ro" -w /mnt "$SHELLCHECK_IMAGE" \
        --severity=warning --external-sources "${files[@]}"
}

# nginx-Konfiguration des Web-Containers von aussen pruefen (braucht Docker).
nginx_ci() {
    bash "$ROOT/frontend/scripts/nginx-smoke.sh"
}

# Ops-Tests (deploy.sh-Helfer, Janitor-/Backup-Wrapper, Keycloak-Realm gegen
# echtes KC, DB-Rollen). Docker-Tests ueberspringen sich ohne Docker selbst.
ops_ci() {
    bash "$ROOT/deployment/tests/run.sh" || return 1
    # N10: Release-Skripte (ohne Docker/Netz; release-common-test ueberspringt Lizenzteile ohne cargo-about)
    bash "$ROOT/desktop/scripts/release-common-test.sh" || return 1
    # N11: Windows-Installer (Regeln + Probe-Kompilat mit makensis -WX)
    bash "$ROOT/desktop/scripts/nsis-test.sh" || return 1
    bash "$ROOT/desktop/scripts/release-test.sh"
}

# N9 Ende-zu-Ende (Task 15): Postgres + Keycloak unter /auth + nginx (Docker, network_mode host,
# nur 127.0.0.1, Ports 18480-18482/5443) und das Backend aus backend/.venv, dazu der lumen-net-Test
# e2e_echter_stack. ~20 s mit gezogenen Images (Messung im N9-Ledger), raeumt selbst auf.
e2e_ci() {
    (cd "$ROOT/desktop" &&
        CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}" \
            CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}" \
            CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}" \
            bash scripts/n9-e2e.sh)
}

gate desktop desktop_ci
gate frontend frontend_ci
gate backend backend_ci
gate e2e e2e_ci
gate audit audit_ci
gate shellcheck shellcheck_ci
gate nginx nginx_ci
gate ops ops_ci

if [ "${#FAILED[@]}" -gt 0 ]; then
    echo "CI rot: ${FAILED[*]}"
    exit 1
fi
echo "CI gruen"
