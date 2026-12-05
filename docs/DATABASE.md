# Database design

PostgreSQL, 4 SQL migrations (`backend/migrations`), 67 tables. Created from a clean database by running the migrations in order (verified).

## ERD (main relationships)
```mermaid
erDiagram
  users ||--o{ sessions : has
  users ||--o{ tenant_memberships : "belongs to"
  tenants ||--o{ tenant_memberships : has
  tenants ||--|| tenant_settings : configures
  tenants ||--|| stores : runs
  roles ||--o{ tenant_memberships : grants
  tenants ||--o{ products : owns
  categories ||--o{ products : groups
  products ||--o{ product_variants : has
  product_variants ||--o{ product_supplier_links : "costed by"
  supplier_profiles ||--o{ product_supplier_links : supplies
  supplier_profiles ||--o{ supplier_products : lists
  tenants ||--o{ merchant_suppliers : uses
  supplier_profiles ||--o{ merchant_suppliers : "used by"
  product_variants ||--o{ inventory : "stocked at"
  warehouse_locations ||--o{ inventory : holds
  inventory ||--o{ stock_movements : "history"
  customers ||--o{ customer_orders : places
  customer_orders ||--|{ customer_order_items : contains
  customer_orders ||--o{ payments : "paid by"
  payments ||--o{ refunds : "refunded by"
  customer_orders ||--o{ order_returns : "returned via"
  customer_orders ||--o{ purchase_orders : "fulfilled through"
  purchase_orders ||--|{ purchase_order_items : contains
  customer_order_items ||--o{ order_item_po_links : "ordered via"
  purchase_order_items ||--o{ order_item_po_links : covers
  purchase_orders ||--o{ shipments : ships
  customer_orders ||--o{ shipments : "delivered by"
  shipments ||--o{ shipment_events : tracks
  purchase_orders ||--o| payables : "owed as"
  payables ||--o{ payable_payments : "settled by"
  purchase_orders ||--o{ goods_receipts : "received as"
  customers ||--o{ support_threads : opens
  customers ||--o{ loyalty_ledger : earns
  pos_sales ||--|{ pos_sale_items : contains
```

## Tenant-owned vs global
| Kind | Tables |
|---|---|
| **Global** (no `tenant_id`) | users, sessions, mfa_recovery_codes, login_attempts, subscription_plans, platform_settings, platform_backups, supplier_profiles, supplier_products, notifications, user_addresses, audit_logs (nullable tenant) |
| **Tenant-owned** (`tenant_id NOT NULL`, default from the transaction context) | everything else: tenants' stores, products, variants, inventory, orders, purchase orders, shipments, payments, refunds, returns, POS, WMS, CRM, accounting, memberships, roles (templates have `tenant_id NULL`) |

Suppliers are global because one supplier serves many merchants. A merchant's relationship to a supplier (terms, preferred status, cost per variant) is tenant-owned (`merchant_suppliers`, `product_supplier_links`).

## Key design decisions
- **Customer order ≠ supplier purchase order.** `order_item_po_links` ties order lines to PO lines with quantities, so one order can produce several POs (partial fulfilment, multiple suppliers) and an item cannot be ordered twice.
- **Historical amounts.** `customer_order_items`, `purchase_order_items` and `pos_sale_items` snapshot product name, SKU, price and cost at the time of sale. Products with history cannot be deleted (RESTRICT foreign keys); archive them instead.
- **Money** is `numeric(14,2)` everywhere and calculated in PostgreSQL or `rust_decimal`. No floats in calculations. JSON responses keep exact decimal text (`serde_json` `arbitrary_precision`).
- **Cross-tenant references are impossible.** Every foreign key between tenant tables is composite `(tenant_id, id)`, so a row can never point at another tenant's row, even for a superuser.
- **Status values** are constrained with CHECK constraints; allowed transitions are enforced in the backend (orders, payments, purchase orders, shipments, returns, refunds).
- **Numbering** per tenant and document type uses `doc_counters` with an atomic upsert (`ORD-000001`, `PO-000001`, ...).
- **Permissions** are stored as `text[]` on `roles` (`resource.action` codes). The catalogue of valid codes lives in `backend/src/rbac.rs` and is validated on every role change. A separate permissions table was not needed.
- **Append-only:** audit_logs, stock_movements, loyalty_ledger, shipment_events (no UPDATE/DELETE for the application role). Orders, payments, refunds, purchase orders, payables and income entries cannot be deleted by the application role.
- **Soft deletion:** products are archived (`status = 'archived'`); variants, customers and others use `active` flags. No `deleted_at` columns were needed.

## Row-Level Security
Every tenant table has RLS enabled and forced. The API runs each request in one transaction and sets transaction-local settings (`app.tenant_id`, `app.user_id`, `app.role`, `app.supplier_id`) with `set_config(..., true)`, so they disappear at commit/rollback and cannot leak to the next request on a pooled connection (tested).
- Merchant roles: full access to their tenant only.
- Customers: only their own customer profile, orders, payments, shipments and support threads.
- Suppliers: only purchase orders addressed to them (not drafts), the shipments, order lines, payables and payouts that belong to those, and their own catalogue.
- Platform administrator: read-only on selected tables, writes only to platform tables; every admin read of transactions is audited.
- `service` is an internal role used by backend code for fixed, tenant-scoped workflow steps (checkout, supplier shipping side effects). It is never taken from a request.
- With no context, tenant tables return no rows.
