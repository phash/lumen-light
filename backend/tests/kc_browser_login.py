"""Authorization-Code-Flow (PKCE) gegen den Test-Keycloak ohne Browser.

Direct-Grant-Tokens (ROPC) tragen kein `auth_time` — Keycloak setzt die
Session-Note AUTH_TIME nur im Browser-Login. DELETE /me verlangt aber eine
frische Anmeldung (auth_time), deshalb holen die Test-User ihre Tokens so,
wie es die SPA tut: Login-Formular abschicken, Code gegen Token tauschen.
"""
from __future__ import annotations

import base64
import hashlib
import html
import re
import secrets
from urllib.parse import parse_qs, urlparse

import httpx


REDIRECT_URI = "http://localhost:5173/callback"
_FORM_ACTION = re.compile(r'<form[^>]*id="kc-form-login"[^>]*action="([^"]+)"', re.S)
_ANY_FORM_ACTION = re.compile(r'<form[^>]*action="([^"]+)"', re.S)


def browser_login_tokens(
    keycloak_url: str,
    realm: str,
    client_id: str,
    username: str,
    password: str,
    *,
    force_login: bool = True,
) -> dict:
    """Liefert die Token-Response (access_token, refresh_token, id_token)."""
    verifier = secrets.token_urlsafe(48)
    challenge = (
        base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest())
        .rstrip(b"=")
        .decode()
    )
    base = f"{keycloak_url.rstrip('/')}/realms/{realm}/protocol/openid-connect"
    params = {
        "client_id": client_id,
        "redirect_uri": REDIRECT_URI,
        "response_type": "code",
        "scope": "openid profile email",
        "state": secrets.token_urlsafe(16),
        "nonce": secrets.token_urlsafe(16),
        "code_challenge": challenge,
        "code_challenge_method": "S256",
    }
    if force_login:
        params["prompt"] = "login"
        params["max_age"] = "0"
    with httpx.Client(follow_redirects=False, timeout=15.0) as client:
        page = client.get(f"{base}/auth", params=params)
        page.raise_for_status()
        match = _FORM_ACTION.search(page.text) or _ANY_FORM_ACTION.search(page.text)
        if match is None:
            raise RuntimeError("Keycloak-Login-Formular nicht gefunden")
        action = html.unescape(match.group(1))
        # KC setzt die Login-Cookies mit `Secure`; httpx schickt solche
        # Cookies ueber http (Testcontainer) nicht mit -> von Hand senden.
        cookie_header = "; ".join(f"{c.name}={c.value}" for c in client.cookies.jar)
        sent = client.post(
            action,
            data={"username": username, "password": password, "credentialId": ""},
            headers={"Cookie": cookie_header},
        )
        if sent.status_code not in (302, 303):
            raise RuntimeError(f"Keycloak-Login fehlgeschlagen: HTTP {sent.status_code}")
        location = sent.headers["location"]
        query = parse_qs(urlparse(location).query)
        if "code" not in query:
            raise RuntimeError(f"Kein Code im Redirect: {location}")
        token = client.post(
            f"{base}/token",
            data={
                "grant_type": "authorization_code",
                "client_id": client_id,
                "code": query["code"][0],
                "redirect_uri": REDIRECT_URI,
                "code_verifier": verifier,
            },
        )
        token.raise_for_status()
        return token.json()
