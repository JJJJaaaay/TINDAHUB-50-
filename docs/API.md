# API reference (summary)

Base path `/api/v1`. JSON in and out. Errors: `{"error": {"code": "...", "message": "..."}}` with 400, 401, 403, 404, 409 (conflict / invalid transition), 422 (validation), 429.

**Authentication:** cookie session. Every non-GET request needs `X-CSRF-Token` (returned by `POST /auth/login` and `GET /auth/me`). The full endpoint list is in `openapi.json`.

**Lists** return `{ data, page, per_page, total }` and accept `page`, `per_page` (max 200), `q`, `sort`, `dir`, plus per-resource filters.

| Prefix | Who | Highlights |
|---|---|---|
| `/auth/*` | public / any logged-in | register-merchant, register-supplier, register-customer, login, logout, me, sessions, change-password, switch-tenant, mfa/setup, mfa/enable, mfa/verify, mfa/disable |
| `/store/{slug}/*` | public + customer | store info, products, product detail, cart, quote, checkout, support |
| `/me/*`, `/c/r/addresses` | customer | orders, order detail with tracking, cancel, sandbox pay, return request, support, profile, notifications |
| `/m/r/{resource}` | merchant owner / staff (permission per resource) | generic permission-checked CRUD: categories, products, variants, supplier-links, locations, customers, segments, shipping-options, discounts, campaigns, automations, expenses, receivables, income, bank-lines |
| `/m/orders`, `/m/payments`, `/m/refunds`, `/m/returns`, `/m/purchase-orders`, `/m/shipments` | merchant | order processing, status transitions, POs, refunds, returns |
| `/m/pos/*`, `/m/wms/*`, `/m/crm/*`, `/m/accounting/*`, `/m/bank/*`, `/m/reports/{name}` | merchant | point of sale, warehouse, CRM actions, accounting actions, bank matching, reports (`?format=csv`) |
| `/m/store`, `/m/settings`, `/m/staff`, `/m/roles`, `/m/permissions`, `/m/suppliers*`, `/m/inventory*`, `/m/dashboard`, `/m/audit` | merchant | configuration and inquiry |
| `/s/*`, `/s/r/products` | supplier | dashboard, profile, purchase orders (accept/reject/ship), shipments, payouts, inventory, catalogue |
| `/admin/*`, `/a/r/plans` | platform administrator | dashboard, tenants (approve, reject, suspend, reactivate, deactivate), suppliers, subscriptions, transactions, marketplace, audit, settings, reports, backups |
| `/uploads`, `/files/{name}` | merchant, supplier / public | image upload (2 MB, PNG/JPEG/GIF/WebP) and serving |

## Status flows enforced by the backend
- **Order:** pending → confirmed → processing → partially_shipped → shipped → delivered → completed; cancel from pending/confirmed/processing (not after anything shipped); returned via returns.
- **Payment:** pending → paid / failed / cancelled; paid → partially_refunded → refunded.
- **Purchase order:** draft → sent → accepted / rejected → shipped → received / closed; cancel before shipping.
- **Shipment:** pending → packed → shipped → in_transit → delivered / failed; failed → shipped.
- **Return:** requested → approved / rejected → received → closed. **Refund:** pending → processed / rejected.
