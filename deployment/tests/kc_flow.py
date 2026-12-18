#!/usr/bin/env python3
"""Browser-Login gegen Keycloak ohne Browser (nur stdlib, fuer die Ops-Tests).

  kc_flow.py authorize BASE REALM CLIENT REDIRECT
      Stellt den Authorize-Request (PKCE S256) und druckt
      "accepted" (Login-Formular kommt) oder "rejected <Grund>".
  kc_flow.py login BASE REALM CLIENT REDIRECT USER PASSWORT SCOPE
      Auth-Code-Flow mit PKCE S256 wie eine echte App: Formular abschicken,
      Code aus dem Redirect lesen, gegen Token tauschen. Druckt eine Zeile:
      "typ=<typ des Refresh-Tokens>" bzw. "error=<code>" (Authorize oder Token).

BASE z. B. http://127.0.0.1:8080/auth. Kein ROPC.
"""
from __future__ import annotations

import base64
import hashlib
import html
import json
import re
import secrets
import sys
import urllib.error
import urllib.parse
import urllib.request

_FORM = re.compile(r'<form[^>]*id="kc-form-login"[^>]*action="([^"]+)"', re.S)
_ANY_FORM = re.compile(r'<form[^>]*action="([^"]+)"', re.S)


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):  # noqa: D401
        return None


_OPENER = urllib.request.build_opener(_NoRedirect)


def _request(url: str, data: dict | None = None, cookies: dict | None = None):
    body = urllib.parse.urlencode(data).encode() if data is not None else None
    req = urllib.request.Request(url, data=body)
    if cookies:
        # KC setzt die Login-Cookies mit Secure; ueber http von Hand senden.
        req.add_header("Cookie", "; ".join(f"{k}={v}" for k, v in cookies.items()))
    try:
        resp = _OPENER.open(req, timeout=20)
    except urllib.error.HTTPError as err:
        resp = err
    text = resp.read().decode("utf-8", "replace")
    return resp.status, resp.headers, text


def _cookies(headers) -> dict:
    out = {}
    for line in headers.get_all("Set-Cookie") or []:
        name, _, rest = line.partition("=")
        out[name.strip()] = rest.split(";", 1)[0]
    return out


def _authorize(base, realm, client, redirect, scope):
    verifier = secrets.token_urlsafe(48)
    challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).rstrip(b"=").decode()
    params = {
        "client_id": client,
        "redirect_uri": redirect,
        "response_type": "code",
        "scope": scope,
        "state": secrets.token_urlsafe(16),
        "code_challenge": challenge,
        "code_challenge_method": "S256",
    }
    url = f"{base}/realms/{realm}/protocol/openid-connect/auth?" + urllib.parse.urlencode(params)
    status, headers, text = _request(url)
    return verifier, status, headers, text


def _rejection(status, headers, text):
    """None = Login-Formular; sonst kurzer Grund."""
    if status in (302, 303):
        loc = headers.get("Location", "")
        q = urllib.parse.parse_qs(urllib.parse.urlparse(loc).query)
        if "error" in q:
            return q["error"][0]
        return f"redirect {loc[:80]}"
    if status != 200 or not (_FORM.search(text) or _ANY_FORM.search(text)):
        m = re.search(r'id="kc-error-message".*?<p[^>]*>(.*?)</p>', text, re.S)
        msg = html.unescape(m.group(1)).strip() if m else text[:120]
        return f"http={status} {msg}".replace("\n", " ")
    return None


def cmd_authorize(base, realm, client, redirect):
    _, status, headers, text = _authorize(base, realm, client, redirect, "openid")
    why = _rejection(status, headers, text)
    print("accepted" if why is None else f"rejected {why}")


def cmd_login(base, realm, client, redirect, user, password, scope):
    verifier, status, headers, text = _authorize(base, realm, client, redirect, scope)
    why = _rejection(status, headers, text)
    if why is not None:
        print(f"error={why}")
        return
    action = html.unescape((_FORM.search(text) or _ANY_FORM.search(text)).group(1))
    status, headers, text = _request(
        action, {"username": user, "password": password, "credentialId": ""}, _cookies(headers)
    )
    if status not in (302, 303):
        print(f"error=login_http_{status}")
        return
    q = urllib.parse.parse_qs(urllib.parse.urlparse(headers["Location"]).query)
    if "code" not in q:
        print(f"error={q.get('error', ['kein_code'])[0]}")
        return
    status, _, text = _request(
        f"{base}/realms/{realm}/protocol/openid-connect/token",
        {
            "grant_type": "authorization_code",
            "client_id": client,
            "code": q["code"][0],
            "redirect_uri": redirect,
            "code_verifier": verifier,
        },
    )
    tok = json.loads(text)
    if "refresh_token" not in tok:
        print(f"error={tok.get('error', 'kein_refresh_token')}")
        return
    payload = tok["refresh_token"].split(".")[1]
    payload += "=" * (-len(payload) % 4)
    claims = json.loads(base64.urlsafe_b64decode(payload))
    print(f"typ={claims.get('typ')}")


if __name__ == "__main__":
    a = sys.argv[1:]
    if a[:1] == ["authorize"] and len(a) == 5:
        cmd_authorize(*a[1:])
    elif a[:1] == ["login"] and len(a) == 8:
        cmd_login(*a[1:])
    else:
        sys.exit(__doc__)
