# Security architecture and test results

## Controls implemented
| Area | What is implemented |
|---|---|
| Passwords | Argon2id, per-password salt, policy (10+ chars, letter and number, not containing the email name), hashing off the async runtime, dummy hash for unknown emails to flatten timing |
| Sessions | Server-side. 256-bit random token, only its SHA-256 is stored. Cookie `HttpOnly`, `SameSite=Lax`, `Secure` + `__Host-` prefix in production. Absolute (8 h) and idle (2 h) expiry. New id on login, MFA and password change; rotated every 15 min with a 60 s grace for in-flight requests. Revoke one or all (password change). Logout revokes server-side. Nothing sensitive in localStorage/sessionStorage |
| CSRF | Session-bound token required in `X-CSRF-Token` on every unsafe request, plus `Origin` check against the allowlist or same host |
| Brute force | 5 failed logins lock the account for 15 min; per-IP limiter on login, registration, MFA verify and password change; generic error message |
| MFA | TOTP (RFC 6238, tested against the RFC vector). Secret encrypted at rest with AES-256-GCM. Replay protection (a time step can be used once), 8 hashed one-time recovery codes. Required for the platform administrator (can be switched off for local development only) |
| Authorization | Backend role checks + permission codes (`resource.action`) on every endpoint, owner = all permissions, staff = their role. Staff cannot grant permissions they do not hold. Tenant comes from the session's membership, never from the request |
| Tenant isolation | Transaction-scoped RLS (see DATABASE.md), composite foreign keys, API refuses to start with a superuser/BYPASSRLS database role |
| Input | Parameterized SQL only. Column and sort names come from static allowlists. Unknown JSON fields are rejected (no mass assignment). Request body limit 6 MB. Strings capped |
| XSS | React escapes output; strict CSP (`script-src 'self'`), `nosniff`, `X-Frame-Options: DENY`, referrer policy, permissions policy, HSTS in production |
| Uploads | Images only, type decided from file signature, 2 MB limit, random file names, stored outside the web root and served with fixed content type |
| CORS | Origin allowlist with credentials |
| Audit | Login success/failure, logout, MFA events, session revocation, staff/role/permission changes, merchant/supplier approval and suspension, product/inventory/order/payment/refund/PO/shipment changes, admin views of platform transactions. Secrets are redacted before storage. Audit rows cannot be changed by the app |
| Dependencies | Locked via `Cargo.lock` / `package-lock.json`. `npm audit` is clean. `cargo audit` was not run (see limitations) |

## Test results (this build)
| Suite | Result |
|---|---|
| `cargo test` unit tests (TOTP vector, password policy, crypto round-trip, Argon2id, CSV injection, permission catalogue) | 9 passed |
| `cargo test` database tests (`backend/tests/rls.rs`: no-context = no rows, cross-tenant read/write blocked, context does not leak between pooled uses, customers blind to merchant tables, composite FK blocks cross-tenant references, append-only audit, exact decimals) | 9 passed |
| `scripts/e2e.py` full workflow + access control against the running API (registration, approval, products, suppliers, checkout, PO, supplier shipping, payments, refunds, returns, POS, WMS, reports, audit, staff permissions, two merchants A/B cross-access attempts, customer-to-customer access, supplier-to-supplier access, CSRF, foreign Origin, SQL-injection strings, session revocation, brute force, suspension) | 185 / 185 checks passed (includes admin-assisted password resets) |
| `scripts/security_extra.py` (admin MFA enrolment and enforcement, wrong/replayed/recovery codes, expired and idle sessions, session rotation, no fixation, security headers, cookie flags, rate limiting) | 23 / 23 checks passed |
| `frontend` Vitest component tests | 10 passed |
| `scripts/browser_qa.py` real-browser run (headless Firefox, desktop and phone width, every role's pages) | 90 / 90 checks passed |
| `scripts/browser_flows.py` feature flows through the UI (registration + approval, product form, POS, full dropship order with supplier shipping and customer tracking, password change, keyboard login) | 17 / 17 checks passed |
| `scripts/a11y_qa.py` axe-core WCAG 2.0/2.1 A + AA on 29 pages and dialogs across all roles | 29 / 29 clean |
| `npm audit --omit=dev` | 0 vulnerabilities (after upgrading react-router-dom 7, echarts 6, zod 4) |
| `tsc --noEmit` and `vite build` | clean |

## Known limitations (not hidden)
- `cargo audit` was not run (the tool was not available in the build environment); run it before deployment.
- Not tested: behaviour under load, Chrome/Safari and real-device passes, a third-party penetration test, TLS termination.
- Login rate limiting is in-memory per API process; run behind a shared limiter if you run several instances.
- Uploaded files are not tied to an owner record and are publicly readable by their unguessable URL (they are product/store images).
- WebAuthn/passkeys are not implemented. Refresh-token flows are not implemented because the browser app uses sessions only.
- No self-service password reset by email (no email service). Instead a business owner resets staff passwords, and the platform administrator resets business owners' and suppliers' passwords (temporary password, sessions revoked, audited). A customer who forgot a password currently has no recovery route.
- Permissions and tenant status are re-read on every request, so role changes, staff disabling and merchant suspension take effect immediately (tested). There is no push logout of an already-open browser tab beyond the next request failing.
