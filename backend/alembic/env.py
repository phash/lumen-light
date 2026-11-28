"""Alembic environment configuration (async).

DB-URL: MIGRATION_DATABASE_URL (Rolle lumen_migrator = Schema-Owner, setzt
deploy.sh fuer den Migrationslauf), sonst settings.database_url (Dev, Tests).
Die Laufzeit-Rolle lumen_app hat in Prod nur DML-Rechte.
"""
import asyncio
import os
from logging.config import fileConfig

from alembic import context
from sqlalchemy import pool
from sqlalchemy.engine import Connection
from sqlalchemy.ext.asyncio import async_engine_from_config

from app.config import settings
from app.database import Base
from app import models  # noqa: F401  (Modelle laden, damit metadata sie kennt)


config = context.config
database_url = os.environ.get("MIGRATION_DATABASE_URL") or settings.database_url
# ConfigParser-Interpolation: % in Passwoertern verdoppeln.
config.set_main_option("sqlalchemy.url", database_url.replace("%", "%%"))

if config.config_file_name is not None:
    # Bestehende Logger (app.*) nicht abschalten, wenn Alembic im selben
    # Prozess laeuft (Tests, eingebettete Migration).
    fileConfig(config.config_file_name, disable_existing_loggers=False)

target_metadata = Base.metadata


def run_migrations_offline() -> None:
    context.configure(
        url=database_url,
        target_metadata=target_metadata,
        literal_binds=True,
        dialect_opts={"paramstyle": "named"},
    )
    with context.begin_transaction():
        context.run_migrations()


def do_run_migrations(connection: Connection) -> None:
    context.configure(connection=connection, target_metadata=target_metadata)
    with context.begin_transaction():
        context.run_migrations()


async def run_migrations_online() -> None:
    connectable = async_engine_from_config(
        config.get_section(config.config_ini_section, {}),
        prefix="sqlalchemy.",
        poolclass=pool.NullPool,
    )
    async with connectable.connect() as connection:
        await connection.run_sync(do_run_migrations)
    await connectable.dispose()


if context.is_offline_mode():
    run_migrations_offline()
else:
    asyncio.run(run_migrations_online())
