# Build-Stage
# WICHTIG: Build-Context ist das REPO-ROOT (nicht frontend/), weil
# src/editor/lensProfile.ts `../../../infra/lensfun/profiles.json` importiert.
# frontend/ und infra/ muessen daher als Geschwister im Image liegen.
# -> compose: build.context = .. , build.dockerfile = frontend/Dockerfile
# Basis-Images per Tag UND Digest gepinnt (Audit 2026-11-28, A08).
# Aktualisieren: docker buildx imagetools inspect <image>:<tag> \
#   --format '{{json .Manifest.Digest}}'  -> Tag + Digest gemeinsam ersetzen.
FROM node:22.23.5-alpine@sha256:1314fb30ec37592d5845e5a160d522c0e680972aa534549940b8d73bde88481a AS build
WORKDIR /app/frontend

# Projekt nutzt pnpm (pnpm-lock.yaml ist Single Source of Truth, npm-Lockfile
# wurde entfernt). pnpm 9 passt zur Lockfile-Version 9.0; exakte Version
# gepinnt (npm view pnpm@9 version).
RUN npm install -g pnpm@9.15.9
COPY frontend/package.json frontend/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile

COPY frontend/ ./
# infra/ als Geschwister fuer den lensfun-Profiles-Import (../../../infra/...).
COPY infra/ /app/infra/
# edit-groups.json als Geschwister: profileGroups.ts importiert beim Vite-Build
# ../../../backend/schemas/edit-groups.json. Nur diese eine Datei (per
# .dockerignore-Ausnahme im Context), nicht das ganze backend/.
COPY backend/schemas/edit-groups.json /app/backend/schemas/edit-groups.json

# Vite-Build mit Build-Time-Vars als Fallback. Production-Run-Time nutzt
# /config.js, das per Volume-Mount ueberschrieben wird (siehe
# deployment/docker-compose.prod.yml).
ARG VITE_KEYCLOAK_AUTHORITY=https://auth.example.invalid/realms/lumen
ARG VITE_KEYCLOAK_CLIENT_ID=lumen-frontend
ARG VITE_API_BASE=/api/v1
ENV VITE_KEYCLOAK_AUTHORITY=$VITE_KEYCLOAK_AUTHORITY \
    VITE_KEYCLOAK_CLIENT_ID=$VITE_KEYCLOAK_CLIENT_ID \
    VITE_API_BASE=$VITE_API_BASE

RUN pnpm build

# Run-Stage: nginx-unprivileged (Review L8) — Master + Worker laufen als
# uid 101, Listen-Port 8080 (kein Port < 1024 -> keine Capabilities noetig,
# compose: cap_drop ALL ohne cap_add). Caddy routet auf lumen-web:8080.
# read_only-Rootfs in Prod: nginx-unprivileged schreibt PID + Temp-Dateien
# nach /tmp (compose: tmpfs).
FROM nginxinc/nginx-unprivileged:1.30.6-alpine@sha256:f5116ed4606f3eb015dd4a8e28cb9b351476dc0ad4bc6e9f93b19cec130cdf03

COPY --from=build /app/frontend/dist /usr/share/nginx/html
COPY frontend/nginx.conf /etc/nginx/conf.d/default.conf

EXPOSE 8080
# 127.0.0.1 statt localhost: nginx bindet IPv4; localhost loest in alpine teils
# auf ::1 (IPv6) auf -> falsches "unhealthy" trotz funktionierendem Server.
HEALTHCHECK --interval=30s --timeout=3s --retries=3 \
    CMD wget -q -O - http://127.0.0.1:8080/ > /dev/null || exit 1

CMD ["nginx", "-g", "daemon off;"]
