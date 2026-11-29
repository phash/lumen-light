"""SQLAlchemy ORM-Modelle."""
from datetime import date, datetime
from uuid import UUID, uuid4

from sqlalchemy import (
    BigInteger,
    Boolean,
    CheckConstraint,
    Date,
    DateTime,
    ForeignKey,
    Index,
    Integer,
    SmallInteger,
    String,
    Text,
    UniqueConstraint,
    func,
    literal_column,
    text,
)
from sqlalchemy.dialects.postgresql import JSONB, UUID as PG_UUID
from sqlalchemy.orm import Mapped, mapped_column, relationship

from app.database import Base


class User(Base):
    __tablename__ = "users"

    id: Mapped[UUID] = mapped_column(PG_UUID(as_uuid=True), primary_key=True, default=uuid4)
    keycloak_sub: Mapped[str] = mapped_column(String(255), unique=True, nullable=False, index=True)
    # Nur Anzeige-Spiegel des KC-Claims (Identitaet = keycloak_sub), bewusst
    # NICHT unique (Migration 016): eine wiederverwendete Adresse darf weder
    # JIT-Provisioning noch den Spiegel mit 500 blockieren.
    email: Mapped[str] = mapped_column(String(255), nullable=False)
    handle: Mapped[str | None] = mapped_column(String(40), unique=True, nullable=True)
    bio: Mapped[str | None] = mapped_column(Text, nullable=True)
    is_disabled: Mapped[bool] = mapped_column(
        Boolean, nullable=False, server_default=text("false"), default=False
    )
    created_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), server_default=func.now(), nullable=False
    )
    # Veroeffentlichungs-Sperre (Migration 012): gesetzt, wenn ein eigenes
    # Preset per Auto-Hide zurueckgezogen wurde; Admin-clear-reports hebt sie
    # auf. Solange in der Zukunft -> kein Publish.
    publish_blocked_until: Mapped[datetime | None] = mapped_column(
        DateTime(timezone=True), nullable=True
    )
    # Untergrenze der Sperre (Migration 016): loescht der Creator ein noch
    # auto-verstecktes Preset, kann kein Admin dessen Meldungen mehr
    # verwerfen — der bis dahin geltende Sperrzeitpunkt bleibt dann auch
    # nach clear-reports anderer Presets bestehen.
    publish_block_floor: Mapped[datetime | None] = mapped_column(
        DateTime(timezone=True), nullable=True
    )

    presets: Mapped[list["Preset"]] = relationship(
        back_populates="user", cascade="all, delete-orphan"
    )
    images: Mapped[list["Image"]] = relationship(
        back_populates="user", cascade="all, delete-orphan"
    )


class Preset(Base):
    __tablename__ = "presets"
    __table_args__ = (
        UniqueConstraint("user_id", "name", name="uq_presets_user_name"),
        CheckConstraint(
            "visibility IN ('private','public')",
            name="ck_presets_visibility",
        ),
        # In Migration 001 angelegt — hier gespiegelt, damit Modell == Schema
        # und `alembic revision --autogenerate` den Index nicht faelschlich
        # als "zu droppen" erkennt.
        Index("idx_presets_user_id", "user_id"),
    )

    id: Mapped[UUID] = mapped_column(PG_UUID(as_uuid=True), primary_key=True, default=uuid4)
    user_id: Mapped[UUID] = mapped_column(
        PG_UUID(as_uuid=True), ForeignKey("users.id", ondelete="CASCADE"), nullable=False
    )
    name: Mapped[str] = mapped_column(String(80), nullable=False)
    adjustments: Mapped[dict] = mapped_column(JSONB, nullable=False)
    masks: Mapped[list] = mapped_column(
        JSONB,
        nullable=False,
        server_default=text("'[]'::jsonb"),
        default=list,
    )
    geometry: Mapped[dict | None] = mapped_column(JSONB, nullable=True)
    visibility: Mapped[str] = mapped_column(
        String(20), nullable=False, server_default=text("'private'"), default="private"
    )
    genre: Mapped[str | None] = mapped_column(String(40), nullable=True)
    description: Mapped[str | None] = mapped_column(Text, nullable=True)
    preview_image_id: Mapped[UUID | None] = mapped_column(
        PG_UUID(as_uuid=True),
        ForeignKey("images.id", ondelete="SET NULL"),
        nullable=True,
    )
    # Serverseitig erzeugtes, metadatenfreies Vorschau-JPEG (Migration 011).
    # Nur dieser Key wird im Marketplace ausgeliefert, nie das Original.
    preview_key: Mapped[str | None] = mapped_column(Text, nullable=True)
    published_at: Mapped[datetime | None] = mapped_column(
        DateTime(timezone=True), nullable=True
    )
    apply_count: Mapped[int] = mapped_column(
        Integer, nullable=False, server_default=text("0"), default=0
    )
    report_count: Mapped[int] = mapped_column(
        Integer, nullable=False, server_default=text("0"), default=0
    )
    created_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), server_default=func.now(), nullable=False
    )
    updated_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True),
        server_default=func.now(),
        onupdate=func.now(),
        nullable=False,
    )

    user: Mapped[User] = relationship(back_populates="presets")


class Image(Base):
    __tablename__ = "images"
    __table_args__ = (
        CheckConstraint(
            "upload_state IN ('pending','ready','failed')",
            name="ck_images_upload_state",
        ),
        # In Migration 003 angelegt — hier gespiegelt (Modell == Schema).
        Index("idx_images_user_id", "user_id"),
        Index("idx_images_state", "upload_state"),
        # H2b (Migration 014)
        CheckConstraint("rating BETWEEN 0 AND 5", name="ck_images_rating"),
        CheckConstraint(
            "color_label IN ('red','yellow','green','blue','purple')",
            name="ck_images_color_label",
        ),
        CheckConstraint("flag IN ('none','pick','reject')", name="ck_images_flag"),
        Index("ix_images_user_rating", "user_id", "rating"),
    )

    id: Mapped[UUID] = mapped_column(
        PG_UUID(as_uuid=True), primary_key=True, default=uuid4
    )
    user_id: Mapped[UUID] = mapped_column(
        PG_UUID(as_uuid=True),
        ForeignKey("users.id", ondelete="CASCADE"),
        nullable=False,
    )
    bucket_key: Mapped[str] = mapped_column(Text, nullable=False, unique=True)
    original_filename: Mapped[str] = mapped_column(Text, nullable=False)
    content_type: Mapped[str] = mapped_column(String(100), nullable=False)
    size_bytes: Mapped[int | None] = mapped_column(BigInteger, nullable=True)
    upload_state: Mapped[str] = mapped_column(String(20), nullable=False)
    created_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), server_default=func.now(), nullable=False
    )
    confirmed_at: Mapped[datetime | None] = mapped_column(
        DateTime(timezone=True), nullable=True
    )
    # H2a: serverseitig neu kodierte Vorschaubilder (Migration 013), beide
    # unter <uid>/thumbs/. None = noch keine Vorschau vorhanden.
    thumb_key: Mapped[str | None] = mapped_column(Text, nullable=True)
    preview_key: Mapped[str | None] = mapped_column(Text, nullable=True)
    # H2b: Lighttable-Metadaten (Migration 014). rating 0 = unbewertet,
    # color_label None = kein Label, flag 'none' = keine Markierung.
    rating: Mapped[int] = mapped_column(
        SmallInteger, nullable=False, default=0, server_default="0"
    )
    color_label: Mapped[str | None] = mapped_column(Text, nullable=True)
    flag: Mapped[str] = mapped_column(
        Text, nullable=False, default="none", server_default="none"
    )

    user: Mapped[User] = relationship(back_populates="images")


class ImageEdit(Base):
    """Persistierter Bearbeitungsstand pro Bild (C1, Multi-Device).

    Genau ein State pro Bild (PK = image_id), Cascade-Delete mit dem Bild.
    `state` ist der komplette Editor-Snapshot als JSONB (adjustments, masks,
    crop, straightenAngle, lensCorrection, ...) im camelCase-Wireformat —
    der Pixel-Pfad ist client-seitig, das Backend persistiert nur."""
    __tablename__ = "image_edits"

    image_id: Mapped[UUID] = mapped_column(
        PG_UUID(as_uuid=True),
        ForeignKey("images.id", ondelete="CASCADE"),
        primary_key=True,
    )
    state: Mapped[dict] = mapped_column(JSONB, nullable=False)
    # Optimistisches Locking (Security-Audit 2026-11): beginnt bei 1, jede
    # Aenderung zaehlt hoch — PUT und Batch-Apply setzen sie explizit (mit
    # erwarteter Revision im WHERE), sonstige ORM-Updates per onupdate.
    revision: Mapped[int] = mapped_column(
        Integer,
        nullable=False,
        server_default=text("1"),
        onupdate=literal_column("image_edits.revision") + 1,
    )
    updated_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True),
        server_default=func.now(),
        onupdate=func.now(),
        nullable=False,
    )


class PresetReport(Base):
    """Eine Meldung pro reporter+preset. Auto-Hide bei >=3 Meldungen
    setzt das Preset auf visibility='private' zurueck."""
    __tablename__ = "preset_reports"
    __table_args__ = (
        UniqueConstraint(
            "preset_id", "reporter_user_id", name="uq_preset_reports_user_preset",
        ),
    )

    id: Mapped[UUID] = mapped_column(
        PG_UUID(as_uuid=True), primary_key=True, default=uuid4
    )
    preset_id: Mapped[UUID] = mapped_column(
        PG_UUID(as_uuid=True),
        ForeignKey("presets.id", ondelete="CASCADE"),
        nullable=False,
    )
    # Nullable + ON DELETE SET NULL: laesst Reports nach User-Loeschung
    # bestehen, aber anonymisiert (DSGVO Art. 17 + Erhalt der
    # Moderationshistorie fuer den gemeldeten Creator).
    reporter_user_id: Mapped[UUID | None] = mapped_column(
        PG_UUID(as_uuid=True),
        ForeignKey("users.id", ondelete="SET NULL"),
        nullable=True,
    )
    reason: Mapped[str] = mapped_column(Text, nullable=False)
    created_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), server_default=func.now(), nullable=False
    )


class Feedback(Base):
    """User-Feedback (bug/idea/other). user_id ist nullable, weil bei
    User-Loeschung (DSGVO Art. 17) die Meldungen anonymisiert bleiben
    sollen — der Inhalt darf bleiben, der Personenbezug nicht."""
    __tablename__ = "feedbacks"
    __table_args__ = (
        CheckConstraint(
            "kind IN ('bug','idea','other')",
            name="ck_feedbacks_kind",
        ),
        CheckConstraint(
            "status IN ('new','triaged','closed')",
            name="ck_feedbacks_status",
        ),
        CheckConstraint(
            "char_length(message) BETWEEN 10 AND 2000",
            name="ck_feedbacks_message_length",
        ),
        Index("ix_feedbacks_status_created", "status", "created_at"),
    )

    id: Mapped[UUID] = mapped_column(
        PG_UUID(as_uuid=True), primary_key=True, default=uuid4
    )
    user_id: Mapped[UUID | None] = mapped_column(
        PG_UUID(as_uuid=True),
        ForeignKey("users.id", ondelete="SET NULL"),
        nullable=True,
    )
    kind: Mapped[str] = mapped_column(String(20), nullable=False)
    message: Mapped[str] = mapped_column(Text, nullable=False)
    page: Mapped[str | None] = mapped_column(Text, nullable=True)
    status: Mapped[str] = mapped_column(
        String(20), nullable=False, server_default=text("'new'"), default="new"
    )
    admin_notes: Mapped[str | None] = mapped_column(Text, nullable=True)
    created_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), server_default=func.now(), nullable=False
    )
    updated_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True),
        server_default=func.now(),
        onupdate=func.now(),
        nullable=False,
    )


class StoragePurge(Base):
    """Offener S3-Prefix-Purge (Migration 010). DELETE /me loescht alle
    Objekte unter <user_id>/; schlaegt das fehl, landet der Prefix hier und
    der Janitor wiederholt den Purge, bis er erfolgreich war. Keine FK auf
    users — der User ist zu diesem Zeitpunkt bereits geloescht."""
    __tablename__ = "storage_purges"

    prefix: Mapped[str] = mapped_column(Text, primary_key=True)
    attempts: Mapped[int] = mapped_column(
        Integer, nullable=False, server_default=text("0"), default=0
    )
    last_error: Mapped[str | None] = mapped_column(Text, nullable=True)
    created_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), server_default=func.now(), nullable=False
    )
    # Frueheste Ausfuehrung (Migration 011): DELETE /me merkt den Prefix
    # immer vor, ausgefuehrt erst nach Ablauf der Pre-Signed-POST-Gueltigkeit,
    # damit auch spaete Staging-Uploads mit weggeraeumt werden.
    not_before: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), server_default=func.now(), nullable=False
    )


class AccountTombstone(Base):
    """Grabstein eines geloeschten Accounts (Migration 010). Speichert nur
    SHA-256(keycloak_sub) + Loeschzeitpunkt — keinen Klartext-Personenbezug.
    JIT-Provisioning lehnt Tokens ab, deren iat <= deleted_at ist, damit ein
    noch gueltiger Access-Token den geloeschten Account nicht wiederbelebt.
    banned haelt eine Admin-Sperre ueber die Selbstloeschung hinweg."""
    __tablename__ = "account_tombstones"

    sub_hash: Mapped[str] = mapped_column(String(64), primary_key=True)
    deleted_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), nullable=False
    )
    banned: Mapped[bool] = mapped_column(
        Boolean, nullable=False, server_default=text("false"), default=False
    )


class PresetApply(Base):
    """Dedupe fuer den Marketplace-Apply-Zaehler (Migration 011): ein
    Eintrag pro (user, preset, Tag). apply_count steigt nur, wenn der
    Eintrag neu angelegt wurde. Der Janitor loescht Eintraege vor heute
    (Retention) — fuer das Dedupe genuegt der aktuelle Tag."""
    __tablename__ = "preset_applies"
    __table_args__ = (
        Index("ix_preset_applies_preset_id", "preset_id"),
    )

    user_id: Mapped[UUID] = mapped_column(
        PG_UUID(as_uuid=True),
        ForeignKey("users.id", ondelete="CASCADE"),
        primary_key=True,
    )
    preset_id: Mapped[UUID] = mapped_column(
        PG_UUID(as_uuid=True),
        ForeignKey("presets.id", ondelete="CASCADE"),
        primary_key=True,
    )
    day: Mapped[date] = mapped_column(Date, primary_key=True)


class KeycloakDeletion(Base):
    """Ausstehende Keycloak-Account-Loeschung aus DELETE /me (Migration 012).
    Wird in derselben Transaktion wie der Grabstein angelegt; der Janitor
    wiederholt fehlgeschlagene Admin-API-Calls mit Backoff und loescht die
    Row bei Erfolg (204/404). keycloak_sub im Klartext ist noetig, um den
    Account loeschen zu koennen — er lebt nur bis zur erfolgreichen
    Loeschung. Keine FK: der User ist bereits geloescht."""
    __tablename__ = "keycloak_deletions"

    keycloak_sub: Mapped[str] = mapped_column(String(255), primary_key=True)
    attempts: Mapped[int] = mapped_column(
        Integer, nullable=False, server_default=text("0"), default=0
    )
    last_error: Mapped[str | None] = mapped_column(Text, nullable=True)
    created_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), server_default=func.now(), nullable=False
    )
    next_attempt_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), server_default=func.now(), nullable=False
    )
