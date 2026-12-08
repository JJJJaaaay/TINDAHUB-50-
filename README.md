# TindaHUB: A Dropshipping Management System

Web-based, multi-tenant dropshipping management system. Platform Administrator, Merchant (owner and staff), Supplier and Customer each get their own experience. Built for a capstone project.

**Stack:** React + TypeScript + Vite + Tailwind + Radix/shadcn-style components + React Router + Zustand + TanStack Query/Table + React Hook Form + Zod + Apache ECharts | Rust + Axum + Tokio + Tower + SQLx | PostgreSQL 16 with Row-Level Security.

## Repository layout
```
backend/    Rust API (Axum), SQL migrations, tests
  migrations/   0001 core, 0002 tenant tables, 0003 RLS and reference data, 0004 helper functions
  src/          auth, crud engine, modules/ (one file per business domain)
  tests/        database and RLS integration tests
frontend/   React app (src/pages by role, src/components shared UI)
scripts/    e2e.py (workflow + access control), security_extra.py (MFA, sessions, rate limit), browser_qa.py (Firefox UI run), run_all_tests.sh
docs/       SETUP, DATABASE (ERD), SECURITY, STATUS, API, OPERATIONS, openapi.json
```

## Quick start
See [docs/SETUP.md](docs/SETUP.md). Short version:
```bash
# 1. PostgreSQL roles and databases (once)
psql -U postgres -f docs/create_roles.sql
# 2. Backend
cd backend && cp .env.example .env && cargo run --bin tindahub-api      # runs migrations on start
SEED_ADMIN_PASSWORD='ChangeMe#12345' cargo run --bin seed                # creates the platform administrator
# 3. Frontend (dev server proxies /api to the backend)
cd ../frontend && npm install && npm run dev                              # http://localhost:5173
```

## Tests
```bash
cd backend && cargo test                 # unit tests + RLS/database tests (needs tindahub_test DB)
cd frontend && npm test                  # component tests
scripts/run_all_tests.sh                 # also runs the API workflow and security scripts
python3 scripts/browser_qa.py            # real-browser run (needs selenium, firefox, geckodriver; API serving frontend/dist)
python3 scripts/browser_flows.py         # UI feature flows
python3 scripts/a11y_qa.py               # axe-core accessibility audit
```
Swagger UI: `/api-docs/` when the API serves the built frontend. Results and known gaps: [docs/SECURITY.md](docs/SECURITY.md) and [docs/STATUS.md](docs/STATUS.md).

## Important limitations (also shown in the UI)
- GCash, Maya and card payments run through a built-in **test-mode sandbox**; no real payment provider is connected and no real money moves.
- Shipment tracking is entered manually by merchants and suppliers. There is no live courier tracking and no live supplier stock sync.
- Tax reports summarise recorded data only. Nothing is filed with any government agency.
- Email is not configured. Notifications are in-app.
