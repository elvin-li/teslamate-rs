-- Standalone PostgreSQL database initialization script for TeslaMate-RS
-- Use on existing PostgreSQL 15-19 servers (Synology, QNAP, Unraid, 1Panel, PVE, external DB)
-- Usage:
--   psql -U postgres -v teslamate_pass='change_me_strong_password' -f deploy/init-teslamate-db.sql

\set ON_ERROR_STOP on

\if :{?teslamate_pass}
\else
  \warn 'ERROR: pass -v teslamate_pass=<strong_password>'
  \quit
\endif

SELECT set_config('tm.pass', :'teslamate_pass', false);

DO $$
DECLARE
  v_pass text := current_setting('tm.pass');
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'teslamate') THEN
    EXECUTE format('CREATE ROLE teslamate WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE PASSWORD %L', v_pass);
  ELSE
    EXECUTE format('ALTER ROLE teslamate WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE PASSWORD %L', v_pass);
  END IF;
END
$$;

SELECT set_config('tm.pass', '', false);

SELECT 'CREATE DATABASE teslamate OWNER teslamate ENCODING ''UTF8'''
WHERE NOT EXISTS (SELECT 1 FROM pg_database WHERE datname = 'teslamate')\gexec

\connect teslamate

ALTER SCHEMA public OWNER TO teslamate;

-- Pre-install contrib extensions as postgres superuser so already-migrated databases never need SUPERUSER
CREATE EXTENSION IF NOT EXISTS cube;
CREATE EXTENSION IF NOT EXISTS earthdistance;

-- NOTE: On a brand-new EMPTY database, Ecto migrations 20240929084639_recreate_geo_extensions
-- and 20250407155134_upgrade_earthdistance run DROP/CREATE/ALTER EXTENSION as `teslamate`.
-- Grant SUPERUSER temporarily for the very first boot, then revoke it immediately after startup:
--   ALTER ROLE teslamate SUPERUSER;
--   (start TeslaMate-RS once until schema_migrations reaches 20250407155134+)
--   ALTER ROLE teslamate NOSUPERUSER;

-- Verify contrib extensions required by Ecto migrations
SELECT name, default_version, installed_version
FROM pg_available_extensions
WHERE name IN ('cube', 'earthdistance')
ORDER BY name;

-- Optional post-migration hardening on shared PostgreSQL hosts after TeslaMate-RS first boot:
-- ALTER ROLE teslamate NOSUPERUSER;
