"""Review 2026-11 r3: Email-Spiegel ohne Unique, Untergrenze der Publish-Sperre.

- users.email verliert den Unique-Constraint aus 001: die Spalte ist nur ein
  Anzeige-Spiegel des Keycloak-Claims, Identitaet ist keycloak_sub. Mit
  Unique blockierte eine wiederverwendete Adresse (KC-Account in der
  Konsole geloescht und neu registriert, oder Adresswechsel auf eine im
  Spiegel noch belegte Adresse) jeden Request des Accounts mit 500.
- users.publish_block_floor: Sperrzeitpunkt, der nach dem Loeschen eines
  noch auto-versteckten Presets nicht mehr per clear-reports aufgehoben
  werden kann.

Downgrade: Spalte weg; der Unique-Constraint kommt nur zurueck, wenn keine
doppelten Adressen bestehen (sonst schlaegt das Downgrade bewusst fehl).

Revision ID: 016_review_2026_11_r3
Revises: 015_edit_revisions
Create Date: 2026-11-29 12:00:00

"""
from alembic import op
import sqlalchemy as sa


revision = "016_review_2026_11_r3"
down_revision = "015_edit_revisions"
branch_labels = None
depends_on = None


def upgrade() -> None:
    # Postgres-Standardname aus 001 (create_table mit unique=True).
    op.execute("ALTER TABLE users DROP CONSTRAINT IF EXISTS users_email_key")
    op.add_column(
        "users",
        sa.Column("publish_block_floor", sa.DateTime(timezone=True), nullable=True),
    )


def downgrade() -> None:
    op.drop_column("users", "publish_block_floor")
    op.create_unique_constraint("users_email_key", "users", ["email"])
