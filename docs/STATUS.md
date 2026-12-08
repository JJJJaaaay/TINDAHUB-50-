# Implementation status

Honest assessment, based on what was actually built and run in this repository.

## Implemented and tested through the API
**File maintenance:** merchants and approval/suspension/deactivation, platform settings (payment methods, shipping kinds, supplier approval, notice), subscription plans; products, variants, custom attributes, categories, pricing methods (manual, fixed markup, percent markup with recalculation); suppliers (registered or manual, individual or business), supplier cost per variant, preferred supplier; customers/contacts; staff accounts with editable role templates and a permission matrix; store, business, accounting (tax, currency, fiscal month, terms), CRM (loyalty rates), WMS (locations) settings; supplier catalogue and profile; customer registration, addresses.

**Transactions:** orders (stock check, reservation, auto-confirm option, status machine, manual orders); payments (COD, bank transfer, GCash/Maya/card in a **test-mode sandbox**); refunds and returns (restock option); purchasing (per-order dropship POs, stock POs, partial and multi-supplier, manual-supplier coordination); supplier PO accept/reject/ship with tracking; shipments with events; POS with void; WMS receiving, put-away, picking and packing, transfers, cycle counts; CRM campaigns (in-app), support inbox (both sides), loyalty ledger, automations (rule triggers and manual run); accounting income, expenses, payables, receivables, bank statement import and matching; subscriptions; shopping cart and checkout with coupons, shipping options and tax.

**Inquiry:** dashboards (admin, merchant, supplier), order inquiry filters, product and stock inquiry with low-stock filter, customer purchase history, supplier payable inquiry, admin suppliers/marketplace/transactions/audit search, storefront catalogue, product details, order tracking.

**Reports:** sales, profit and loss, supplier payables, inventory, tax summary, supplier analytics, platform report. Date filters, summaries, CSV export.

**Utilities and security:** see SECURITY.md. Includes a security page for every role (change password, active sessions with revoke, TOTP setup and turn-off) and admin-assisted password resets.

## Added beyond the approved proposal (from the master prompt; confirm or remove in your documents)
Coupons/discounts, in-app notifications and per-merchant notification preferences, bank transfer payment method, merchant-defined shipping options (fees, free-shipping thresholds, province limits), in-app database backup (restore is a documented command-line step), TOTP MFA for all users, loyalty points, automations.

## Not implemented or only partly implemented
- **Real payment provider.** GCash, Maya and card use a built-in sandbox, clearly labelled TEST MODE. A provider (for example a PH payments gateway with a test mode) would replace `my_pay` in `backend/src/modules/storefront.rs`; this was not attempted or verified.
- **Email.** No email service: no email notifications, no email campaigns, no password reset email. Email campaigns are blocked with a clear message.
- **Typed OpenAPI.** Swagger UI is served at `/api-docs/` from the same origin, but `openapi.json` is an endpoint catalogue generated from the route tables (135 paths, 169 operations) without request/response schemas. Request and response shapes are in `docs/API.md` and the code. Swagger's "Try it out" needs the CSRF header, so use the app or the scripts for real calls.
- **WebAuthn/passkeys**, **supplier API integrations**, **live courier tracking** (excluded by the proposal), **tax filing** (excluded by the proposal).
- **Accessibility.** axe-core (WCAG 2.0/2.1 A and AA) is clean on 29 pages and dialogs. A manual screen-reader pass was not done.
- **Customer password recovery.** No email, so a customer who forgets a password cannot recover the account yet.
- **Frontend QA (partial).** `scripts/browser_qa.py` drives the real UI in headless Firefox (90 checks: customer order and test payment, every merchant, supplier and admin page) at desktop size and at a phone-width viewport of about 370 CSS px (Firefox headless cannot go below 500 px, so the phone run scales the page). Screenshots were reviewed. Also covered by `browser_flows.py` (17 real UI flows) and a keyboard-only login check. Not done: Chrome/Safari, real phones and tablets, a full keyboard-only and screen-reader pass, visual polish pass on every dialog.
- **Frontend test depth.** 10 component/unit tests plus the Firefox script above. No Playwright-style per-feature browser suite (for example POS, WMS, bank matching are covered through the API scripts, and only page loads in the browser).
- **Supplier stock** is whatever the supplier or merchant entered; it is never synced live and the UI says so.
- Partial-quantity picking of the same order item across several pick lists, multi-currency, multiple stores per business, tax per product, and fractional quantities are out of scope.
- No data export for customers (privacy request), no scheduled backups, no background job runner (automations run on events and on demand).

## Rough completion
Against the master prompt: database, backend business logic, security controls, the role-based web interface and documentation are in place and tested at API level. Remaining work is mostly polish and verification: cross-browser and device QA, accessibility audit, a real payment gateway, email, typed API schemas, deeper frontend tests, `cargo audit`, and performance checks.
