-- Run once as a PostgreSQL superuser. Change the passwords for anything except a local demo.
CREATE ROLE tindahub_owner LOGIN PASSWORD 'owner_dev_pw' CREATEDB BYPASSRLS;  -- owns the schema, runs migrations (needs BYPASSRLS for the cross-tenant lookup functions)
CREATE ROLE tindahub_app   LOGIN PASSWORD 'app_dev_pw' NOSUPERUSER NOBYPASSRLS; -- used by the running API
CREATE DATABASE tindahub      OWNER tindahub_owner;
CREATE DATABASE tindahub_test OWNER tindahub_owner;
