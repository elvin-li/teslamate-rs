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

-- Pre-install contrib extensions as postgres superuser so the runtime `teslamate` role never needs SUPERUSER
CREATE EXTENSION IF NOT EXISTS cube;
CREATE EXTENSION IF NOT EXISTS earthdistance;

-- Verify contrib extensions required by Ecto migrations
SELECT name, default_version, installed_version
FROM pg_available_extensions
WHERE name IN ('cube', 'earthdistance')
ORDER BY name;

-- Optional post-migration hardening on shared PostgreSQL hosts after TeslaMate-RS first boot:
-- ALTER ROLE teslamate NOSUPERUSER;
