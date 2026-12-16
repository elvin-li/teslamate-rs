-- Standalone PostgreSQL database initialization script for TeslaMate-RS
-- Use on existing PostgreSQL 15-17 servers (Synology, QNAP, Unraid, 1Panel, PVE, external DB)
-- Usage:
--   psql -U postgres -v teslamate_pass="'change_me_strong_password'" -f deploy/init-teslamate-db.sql

\if :{?teslamate_pass}
\else
  \set teslamate_pass '''teslamate'''
\endif

DO $$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'teslamate') THEN
    CREATE ROLE teslamate WITH LOGIN SUPERUSER PASSWORD :'teslamate_pass';
  ELSE
    ALTER ROLE teslamate WITH LOGIN SUPERUSER PASSWORD :'teslamate_pass';
  END IF;
END
$$;

SELECT 'CREATE DATABASE teslamate OWNER teslamate ENCODING ''UTF8'''
WHERE NOT EXISTS (SELECT 1 FROM pg_database WHERE datname = 'teslamate')\gexec

\connect teslamate

ALTER SCHEMA public OWNER TO teslamate;

-- Verify contrib extensions required by Ecto migrations (earthdistance requires SUPERUSER on PG17)
SELECT name, default_version, installed_version
FROM pg_available_extensions
WHERE name IN ('cube', 'earthdistance')
ORDER BY name;

-- Optional post-migration hardening on shared PostgreSQL hosts after TeslaMate-RS first boot:
-- ALTER ROLE teslamate NOSUPERUSER;
