"""Tests fuer JIT-User-Provisioning beim ersten Auftauchen eines Keycloak-Users."""
import secrets

from sqlalchemy import select


async def test_first_request_creates_local_user_row(client, make_keycloak_user, db_session):
    """Vor dem ersten /me gibt es keinen lokalen User; danach genau einen."""
    from app.models import User

    info = make_keycloak_user(f"jit-{secrets.token_hex(4)}@example.com")
    sub = info["keycloak_sub"]

    pre = await db_session.execute(select(User).where(User.keycloak_sub == sub))
    assert pre.scalar_one_or_none() is None

    r = await client.get("/api/v1/auth/me", headers=info["headers"])
    assert r.status_code == 200

    # Direkt am Backend-DB-Layer pruefen — neue Session-Instance braucht expire,
    # da der API-Call seine eigene Subtransaktion benutzt hat.
    db_session.expire_all()
    post = await db_session.execute(select(User).where(User.keycloak_sub == sub))
    user = post.scalar_one()
    assert user.email == info["email"]


async def test_erster_request_legt_keine_presets_an(client, make_keycloak_user, db_session):
    """Seit N9 leben die Default-Presets nur in der App; der Server legt beim
    JIT-Provisioning keine Presets an."""
    from sqlalchemy import func

    from app.models import Preset, User

    info = make_keycloak_user(f"presets-{secrets.token_hex(4)}@example.com")
    me = await client.get("/api/v1/auth/me", headers=info["headers"])
    assert me.status_code == 200

    db_session.expire_all()
    user = (
        await db_session.execute(select(User).where(User.keycloak_sub == info["keycloak_sub"]))
    ).scalar_one()
    count = (
        await db_session.execute(
            select(func.count()).select_from(Preset).where(Preset.user_id == user.id)
        )
    ).scalar_one()
    assert count == 0


async def test_concurrent_first_request_does_not_500(database_url, _migrated_db):
    """Zwei parallele Erst-Requests desselben neuen Users duerfen NICHT in
    einen IntegrityError (500) laufen. get-or-create muss die Unique-
    Violation auf keycloak_sub abfangen und beidesmal denselben User
    liefern (Upsert-Semantik)."""
    import asyncio

    from sqlalchemy import delete
    from sqlalchemy.ext.asyncio import AsyncSession, create_async_engine

    from app.auth import _get_or_create_user
    from app.models import User

    sub = f"race-{secrets.token_hex(8)}"
    email = f"{sub}@example.com"
    engine = create_async_engine(database_url)

    async def _attempt() -> str:
        async with AsyncSession(engine, expire_on_commit=False) as session:
            user = await _get_or_create_user(session, sub=sub, email=email)
            return str(user.id)

    try:
        # Echte Nebenlaeufigkeit gegen das reale Postgres — eine der beiden
        # INSERTs trifft die Unique-Constraint.
        id_a, id_b = await asyncio.gather(_attempt(), _attempt())
        assert id_a == id_b
    finally:
        async with AsyncSession(engine) as session:
            await session.execute(delete(User).where(User.keycloak_sub == sub))
            await session.commit()
        await engine.dispose()


async def test_email_change_in_token_is_reflected(client, make_keycloak_user, keycloak_admin, keycloak_oid):
    """Wenn sich die E-Mail im Keycloak-User aendert, spiegelt das Backend
    das beim naechsten Token-Refresh in seine users-Row."""
    info = make_keycloak_user(f"emailchange-{secrets.token_hex(4)}@example.com")
    user_id = info["keycloak_sub"]

    # Erste Anfrage legt User mit alter E-Mail an
    r = await client.get("/api/v1/auth/me", headers=info["headers"])
    assert r.status_code == 200
    assert r.json()["email"] == info["email"]

    # E-Mail in Keycloak aendern
    new_email = f"renamed-{secrets.token_hex(4)}@example.com"
    keycloak_admin.update_user(user_id, {"email": new_email, "username": new_email})

    # Neuen Token holen — enthaelt jetzt die neue E-Mail
    new_token = keycloak_oid.token(username=new_email, password="supersicheresPasswort1")
    new_headers = {"Authorization": f"Bearer {new_token['access_token']}"}

    r2 = await client.get("/api/v1/auth/me", headers=new_headers)
    assert r2.status_code == 200
    assert r2.json()["email"] == new_email


async def test_wiederverwendete_email_eines_alten_users_gibt_kein_500(
    client, make_keycloak_user, db_session
):
    """users.email ist nur ein Anzeige-Spiegel (Identitaet = keycloak_sub):
    eine Lumen-Row mit derselben Email, aber anderem sub (z.B. KC-Account in
    der Admin-Konsole geloescht und neu registriert) darf den JIT-Anlauf des
    neuen Accounts nicht dauerhaft mit 500 blockieren."""
    from app.models import User

    email = f"reuse-{secrets.token_hex(4)}@example.com"
    db_session.add(User(keycloak_sub=f"stale-{secrets.token_hex(8)}", email=email))
    await db_session.commit()

    info = make_keycloak_user(email)
    r = await client.get("/api/v1/auth/me", headers=info["headers"])
    assert r.status_code == 200, r.text
    assert r.json()["email"] == email


async def test_email_spiegel_auf_noch_belegte_adresse_gibt_kein_500(db_session):
    """User A wechselt in KC auf eine Adresse, die im Lumen-Spiegel noch bei
    User B steht (B war seit seinem Wechsel nicht online): der Spiegel von A
    folgt, B bleibt unveraendert."""
    from app.auth import _get_or_create_user
    from app.models import User

    a = User(
        keycloak_sub=f"a-{secrets.token_hex(8)}",
        email=f"a-{secrets.token_hex(4)}@example.com",
    )
    b_email = f"b-{secrets.token_hex(4)}@example.com"
    b = User(keycloak_sub=f"b-{secrets.token_hex(8)}", email=b_email)
    db_session.add_all([a, b])
    await db_session.commit()
    a_id, a_sub, b_id = a.id, a.keycloak_sub, b.id

    user = await _get_or_create_user(db_session, sub=a_sub, email=b_email)
    assert user.id == a_id
    assert user.email == b_email
    db_session.expire_all()
    b_row = (
        await db_session.execute(select(User).where(User.id == b_id))
    ).scalar_one()
    assert b_row.email == b_email
