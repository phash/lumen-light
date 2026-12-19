"""SQLAlchemy ORM-Modelle."""
from datetime import date, datetime
from uuid import UUID, uuid4

from sqlalchemy import (
    Boolean,
    CheckConstraint,
    Date,
    DateTime,
    ForeignKey,
    Index,
    Integer,
    LargeBinary,
    String,
    Text,
    UniqueConstraint,
    func,
    text,
)
from sqlalchemy.dialects.postgresql import ARRAY, JSONB, UUID as PG_UUID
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


class Preset(Base):
    """Marketplace-Preset (Migration 017). Der Server haelt nur noch
    veroeffentlichte Presets: public (sichtbar), hidden (per Auto-Hide
    versteckt, Moderation steht aus) oder withdrawn (vom Autor
    zurueckgezogen, endgueltig). body hat die Form von
    lumen_core::presets::PresetBody (adjustments, masks, geometry)."""
    __tablename__ = "presets"
    __table_args__ = (
        CheckConstraint(
            "status IN ('public','hidden','withdrawn')",
            name="ck_presets_status",
        ),
        # Name eindeutig je Konto, aber nur unter nicht zurueckgezogenen
        # Presets: nach dem Zurueckziehen ist der Name wieder frei.
        Index(
            "uq_presets_user_name_active",
            "user_id",
            "name",
            unique=True,
            postgresql_where=text("status <> 'withdrawn'"),
        ),
        Index("ix_presets_marketplace", "status", text("published_at DESC")),
        # In Migration 001 angelegt — hier gespiegelt (Modell == Schema).
        Index("idx_presets_user_id", "user_id"),
    )

    id: Mapped[UUID] = mapped_column(PG_UUID(as_uuid=True), primary_key=True, default=uuid4)
    user_id: Mapped[UUID] = mapped_column(
        PG_UUID(as_uuid=True), ForeignKey("users.id", ondelete="CASCADE"), nullable=False
    )
    name: Mapped[str] = mapped_column(String(80), nullable=False)
    status: Mapped[str] = mapped_column(
        String(20), nullable=False, server_default=text("'public'"), default="public"
    )
    body: Mapped[dict] = mapped_column(JSONB, nullable=False)
    schema_version: Mapped[int] = mapped_column(
        Integer, nullable=False, server_default=text("1"), default=1
    )
    groups: Mapped[list[str]] = mapped_column(
        ARRAY(Text), nullable=False, server_default=text("'{}'::text[]"), default=list
    )
    download_count: Mapped[int] = mapped_column(
        Integer, nullable=False, server_default=text("0"), default=0
    )
    genre: Mapped[str | None] = mapped_column(String(40), nullable=True)
    description: Mapped[str | None] = mapped_column(Text, nullable=True)
    published_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), nullable=False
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


class PresetPreview(Base):
    """Vorschau-JPEG eines Marketplace-Presets (Migration 017): serverseitig
    neu kodiert (max. 1600 px, ohne Metadaten), liegt in Postgres."""
    __tablename__ = "preset_previews"

    preset_id: Mapped[UUID] = mapped_column(
        PG_UUID(as_uuid=True),
        ForeignKey("presets.id", ondelete="CASCADE"),
        primary_key=True,
    )
    jpeg: Mapped[bytes] = mapped_column(LargeBinary, nullable=False)
    sha256: Mapped[bytes] = mapped_column(LargeBinary(32), nullable=False)
    width: Mapped[int] = mapped_column(Integer, nullable=False)
    height: Mapped[int] = mapped_column(Integer, nullable=False)
    created_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), server_default=func.now(), nullable=False
    )


class PresetDownload(Base):
    """Download-Dedupe (Migration 017): eine Zeile je Preset, Client-Hash
    (SHA-256 aus IP und Tagessalz) und Tag. download_count steigt nur bei
    neu eingefuegter Zeile."""
    __tablename__ = "preset_downloads"

    preset_id: Mapped[UUID] = mapped_column(
        PG_UUID(as_uuid=True),
        ForeignKey("presets.id", ondelete="CASCADE"),
        primary_key=True,
    )
    client_hash: Mapped[bytes] = mapped_column(LargeBinary(32), primary_key=True)
    day: Mapped[date] = mapped_column(Date, primary_key=True)


class PresetReport(Base):
    """Eine Meldung pro reporter+preset. Auto-Hide bei >=3 Meldungen
    setzt das Preset auf status='hidden'."""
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
