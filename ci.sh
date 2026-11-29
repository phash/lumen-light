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
    bash "$ROOT/scripts/fetch-test-images.sh" || return 1
    LUMEN_REQUIRE_FIXTURES=1 make -C "$ROOT/desktop" ci || return 1
    # Leistungs-Gate (Ruling 12, Profil testbox = UHD 630); fehlt die Datei, ist das Gate rot.
    if [ "$(hostname)" = testbox ]; then
        (cd "$ROOT/desktop" && LUMEN_REQUIRE_FIXTURES=1 cargo run --release -p lumen-bench -- \
            --gate testbox --runs 5 ../tests-fixtures/raw-samples/Nikon_Z6III_lossless.NEF) || return 1
    fi
}

frontend_ci() {
    cd "$ROOT/frontend" || return 1
    pnpm install --frozen-lockfile &&
        pnpm lint &&
        pnpm exec tsc -b --noEmit &&
        LUMEN_VECTORS_CHECK=1 pnpm vectors &&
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

gate desktop desktop_ci
gate frontend frontend_ci
gate backend backend_ci

if [ "${#FAILED[@]}" -gt 0 ]; then
    echo "CI rot: ${FAILED[*]}"
    exit 1
fi
echo "CI gruen"
