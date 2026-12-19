"""N9 Desktop-Split: Server nur noch Marketplace und App-Download.

- Weg: images, image_edits, storage_purges, preset_applies, feedbacks.
- presets: ALLE Zeilen werden geloescht (oeffentliche Vorschauen lagen in
  Garage und lassen sich hier nicht nach Postgres kopieren; Prod ist leer).
  Danach neue Form: status (public/hidden/withdrawn) statt visibility,
  body JSONB + schema_version statt adjustments/masks/geometry,
  groups text[], download_count; preview_image_id, preview_key und
  apply_count entfallen. Name eindeutig je Konto nur unter nicht
  zurueckgezogenen Presets (partieller Unique-Index).
- Neu: preset_previews (JPEG in Postgres), preset_downloads (Zaehl-Dedupe
  je Preset, Client-Hash und Tag).
- users: bleibt unveraendert. Geprueft: keine Spalte dient nur Bildern oder
  Bild-Kontingenten (id, keycloak_sub, email, handle, bio, is_disabled,
  created_at, publish_blocked_until, publish_block_floor sind Konto-,
  Marketplace- oder Sperrdaten). Kontingente waren Settings, keine Spalten.

Nicht umkehrbar: downgrade() wirft NotImplementedError.

Revision ID: 017_desktop_split
Revises: 016_review_2026_11_r3
Create Date: 2026-12-18 12:00:00

"""
from alembic import op
import sqlalchemy as sa
from sqlalchemy.dialects import postgresql


revision = "017_desktop_split"
down_revision = "016_review_2026_11_r3"
branch_labels = None
depends_on = None


def upgrade() -> None:
    # Bild-/Feedback-Tabellen weg (abhaengige zuerst).
    op.drop_table("image_edits")
    op.drop_table("preset_applies")
    op.drop_table("storage_purges")
    op.drop_table("feedbacks")

    # Alle Presets weg (Meldungen haengen per CASCADE daran).
    op.execute("DELETE FROM presets")

    # Alte Indizes/Constraints der Preset-Form.
    op.drop_index("ix_presets_marketplace", table_name="presets")
    op.drop_index("idx_presets_adjustments", table_name="presets")
    op.drop_constraint("uq_presets_user_name", "presets", type_="unique")
    op.drop_constraint("ck_presets_visibility", "presets", type_="check")
    # FK presets.preview_image_id -> images faellt mit der Spalte.
    for col in (
        "visibility",
        "preview_image_id",
        "preview_key",
        "apply_count",
        "adjustments",
        "masks",
        "geometry",
    ):
        op.drop_column("presets", col)
    op.drop_table("images")

    op.add_column(
        "presets",
        sa.Column(
            "status", sa.String(20), nullable=False, server_default=sa.text("'public'")
        ),
    )
    op.create_check_constraint(
        "ck_presets_status", "presets", "status IN ('public','hidden','withdrawn')"
    )
    op.add_column(
        "presets", sa.Column("body", postgresql.JSONB(), nullable=False)
    )
    op.add_column(
        "presets",
        sa.Column(
            "schema_version", sa.Integer(), nullable=False, server_default=sa.text("1")
        ),
    )
    op.add_column(
        "presets",
        sa.Column(
            "groups",
            postgresql.ARRAY(sa.Text()),
            nullable=False,
            server_default=sa.text("'{}'::text[]"),
        ),
    )
    op.add_column(
        "presets",
        sa.Column(
            "download_count", sa.Integer(), nullable=False, server_default=sa.text("0")
        ),
    )
    op.alter_column("presets", "published_at", nullable=False)
    op.create_index(
        "uq_presets_user_name_active",
        "presets",
        ["user_id", "name"],
        unique=True,
        postgresql_where=sa.text("status <> 'withdrawn'"),
    )
    op.create_index(
        "ix_presets_marketplace",
        "presets",
        ["status", sa.text("published_at DESC")],
    )

    op.create_table(
        "preset_previews",
        sa.Column(
            "preset_id",
            postgresql.UUID(as_uuid=True),
            sa.ForeignKey("presets.id", ondelete="CASCADE"),
            primary_key=True,
        ),
        sa.Column("jpeg", sa.LargeBinary(), nullable=False),
        sa.Column("sha256", sa.LargeBinary(32), nullable=False),
        sa.Column("width", sa.Integer(), nullable=False),
        sa.Column("height", sa.Integer(), nullable=False),
        sa.Column(
            "created_at",
            sa.DateTime(timezone=True),
            server_default=sa.func.now(),
            nullable=False,
        ),
    )
    op.create_table(
        "preset_downloads",
        sa.Column(
            "preset_id",
            postgresql.UUID(as_uuid=True),
            sa.ForeignKey("presets.id", ondelete="CASCADE"),
            nullable=False,
        ),
        sa.Column("client_hash", sa.LargeBinary(32), nullable=False),
        sa.Column("day", sa.Date(), nullable=False),
        sa.PrimaryKeyConstraint(
            "preset_id", "client_hash", "day", name="pk_preset_downloads"
        ),
    )


def downgrade() -> None:
    raise NotImplementedError(
        "017_desktop_split ist nicht umkehrbar (Bilder, Edits, Feedback und "
        "Presets sind geloescht)."
    )
