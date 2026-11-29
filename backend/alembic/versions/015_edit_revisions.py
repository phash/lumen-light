"""Edit-Revisionen (Security-Audit 2026-11): optimistisches Locking fuer
image_edits.

- image_edits.revision: Integer, beginnt bei 1, jede Aenderung zaehlt hoch
  (PUT /images/{id}/edit mit erwarteter Revision, Batch-Apply per ORM-
  onupdate). Ein veralteter Tab bekommt 409, statt den neueren Stand
  (z.B. aus Batch-Apply) zu ueberschreiben.

Rein additiv mit Server-Default: Bestandszeilen bekommen Revision 1.
Downgrade verwirft die Spalte.

Revision ID: 015_edit_revisions
Revises: 014_h2b_ratings
Create Date: 2026-11-28 22:00:00

"""
from alembic import op
import sqlalchemy as sa


revision = "015_edit_revisions"
down_revision = "014_h2b_ratings"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column(
        "image_edits",
        sa.Column("revision", sa.Integer(), nullable=False, server_default="1"),
    )


def downgrade() -> None:
    op.drop_column("image_edits", "revision")
