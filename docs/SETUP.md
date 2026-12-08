# Setup

## Requirements
Rust (stable, 1.80+), Node.js 20+, PostgreSQL 14+ (16 tested), `pg_dump` on the PATH for backups.

## 1. Database
Run `docs/create_roles.sql` as a superuser. Two roles are used on purpose:
- `tindahub_owner` owns the tables and runs migrations. It needs `BYPASSRLS` (or superuser) because a few `SECURITY DEFINER` lookup functions read across tenants; the migration stops with a clear message if it is missing. Not used by the running API. On a managed database without `BYPASSRLS`, run the migrations once as the provider's admin role.
- `tindahub_app` is what the API connects as. It must not be a superuser and must not have `BYPASSRLS`, or row-level security would not apply. The API refuses to start if it is.

The migrations grant the application role only what it needs and make audit and stock history append-only.

## 2. Backend
```bash
cd backend
cp .env.example .env     # edit values
cargo run --bin tindahub-api
```
With `MIGRATION_DATABASE_URL` set, pending migrations run at startup. Otherwise run them yourself with `sqlx migrate run` using the owner URL.

Environment variables (see `.env.example`): `DATABASE_URL`, `MIGRATION_DATABASE_URL`, `BIND_ADDR`, `ALLOWED_ORIGINS` (CORS allowlist), `COOKIE_SECURE`, `TRUST_PROXY`, `REQUIRE_ADMIN_MFA`, `MFA_ENC_KEY` (64 hex chars, required in production), `UPLOAD_DIR`, `BACKUP_DIR`, `BACKUP_DATABASE_URL`, `PG_DUMP_PATH`, `FRONTEND_DIST`, `SESSION_TTL_HOURS`, `SESSION_IDLE_MINUTES`, `LOGIN_RATE_PER_MIN`, `API_RATE_PER_MIN`, `APP_ENV=production`.

Create the platform administrator (there is no public admin sign-up):
```bash
SEED_ADMIN_EMAIL=admin@example.com SEED_ADMIN_PASSWORD='a-long-password-1' cargo run --bin seed
```
In production the administrator must enrol in TOTP two-factor authentication on first login.

## 3. Frontend
```bash
cd frontend
npm install
npm run dev        # development, proxies /api to http://127.0.0.1:8080
npm run build      # production bundle in frontend/dist
```
To serve the built app from the API itself (single origin, recommended), set `FRONTEND_DIST=/path/to/frontend/dist`.

## 4. First run walkthrough
1. Register a business at `/register?as=merchant`, then log in as the administrator and approve it under Merchants.
2. Register a supplier and approve it under Suppliers.
3. As the merchant: Settings > Store (publish), Products > add a product and variant, link the supplier cost, then visit `/s/<your-store-link>`.
4. Register a customer, order from the storefront, and follow the order through Orders > Send to suppliers > supplier ships > delivered.

## Production notes
Terminate TLS in front of the API, set `APP_ENV=production` (enables HSTS and Secure/`__Host-` cookies), set `TRUST_PROXY=true` only behind a trusted proxy, use real secrets, and keep `ALLOWED_ORIGINS` to your own origins.
