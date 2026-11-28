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
    bash "$ROOT/scripts/fetch-test-images.sh" || return 1
    LUMEN_REQUIRE_FIXTURES=1 make -C "$ROOT/desktop" ci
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

gate desktop desktop_ci
gate frontend frontend_ci
gate backend backend_ci
gate audit audit_ci

if [ "${#FAILED[@]}" -gt 0 ]; then
    echo "CI rot: ${FAILED[*]}"
    exit 1
fi
echo "CI gruen"
