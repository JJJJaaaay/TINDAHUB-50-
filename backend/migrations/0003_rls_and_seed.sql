-- Row-Level Security, grants, append-only protection, and required reference data.
-- Context comes from transaction-local settings: app.tenant_id, app.user_id, app.role, app.supplier_id.
-- 'service' is an internal role used only by backend code for fixed, tenant-scoped workflow steps.

-- The SECURITY DEFINER lookups below must read across tenants, so the role that owns them has to bypass row-level security.
DO $$ BEGIN
  IF NOT (SELECT rolsuper OR rolbypassrls FROM pg_roles WHERE rolname = current_user) THEN
    RAISE EXCEPTION 'Run migrations as a role with BYPASSRLS or SUPERUSER (see docs/create_roles.sql). The running API must NOT use that role.';
  END IF;
END $$;

-- Resolve a public store link to a tenant id (only published stores of active tenants).
CREATE FUNCTION resolve_store(p_slug text) RETURNS uuid LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public AS $$
  SELECT t.id FROM tenants t JOIN stores s ON s.tenant_id = t.id
  WHERE t.slug = lower(p_slug) AND t.status = 'active' AND s.is_published
$$;
REVOKE ALL ON FUNCTION resolve_store(text) FROM PUBLIC;

DO $$
DECLARE t text;
BEGIN
  -- Tenant data only the merchant side may touch.
  FOREACH t IN ARRAY ARRAY[
    'doc_counters','merchant_suppliers','product_supplier_links','warehouse_locations','stock_movements','segments',
    'order_item_po_links','shipment_items','pos_sales','pos_sale_items','order_returns','order_return_items','refunds',
    'goods_receipts','goods_receipt_items','putaways','pick_lists','pick_list_items','stock_transfers','stock_transfer_items',
    'cycle_counts','cycle_count_lines','campaigns','loyalty_ledger','automation_rules','expenses','receivables',
    'income_entries','bank_statement_lines','discounts']
  LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
    EXECUTE format('CREATE POLICY merchant_all ON %I FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant())', t);
  END LOOP;

  -- Storefront-readable catalogue data: any role may read the current store's rows, only the merchant side writes.
  FOREACH t IN ARRAY ARRAY['stores','categories','products','product_variants','inventory','shipping_options','tenant_settings']
  LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
    EXECUTE format('CREATE POLICY tenant_read ON %I FOR SELECT USING (tenant_id = app_tenant())', t);
    EXECUTE format('CREATE POLICY merchant_write ON %I FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant())', t);
  END LOOP;

  -- Platform administrator: explicit read-only access for monitoring.
  FOREACH t IN ARRAY ARRAY['stores','categories','products','product_variants','customer_orders','customer_order_items',
    'payments','pos_sales','purchase_orders','purchase_order_items','merchant_suppliers','shipments','payables','tenant_memberships',
    'tenant_settings','inventory']
  LOOP
    EXECUTE format('CREATE POLICY admin_read ON %I FOR SELECT USING (app_is_admin())', t);
  END LOOP;
END $$;

-- customers: merchant side sees the tenant; a customer sees only their own profile.
ALTER TABLE customers ENABLE ROW LEVEL SECURITY; ALTER TABLE customers FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON customers FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY own_read ON customers FOR SELECT USING (user_id = app_user() AND app_role() = 'customer');

ALTER TABLE carts ENABLE ROW LEVEL SECURITY; ALTER TABLE carts FORCE ROW LEVEL SECURITY;
CREATE POLICY cart_access ON carts FOR ALL USING (tenant_id = app_tenant() AND user_id = app_user() AND app_role() IN ('customer','service'))
  WITH CHECK (tenant_id = app_tenant() AND user_id = app_user() AND app_role() IN ('customer','service'));
ALTER TABLE cart_items ENABLE ROW LEVEL SECURITY; ALTER TABLE cart_items FORCE ROW LEVEL SECURITY;
CREATE POLICY cart_items_access ON cart_items FOR ALL USING (tenant_id = app_tenant() AND cart_id IN (SELECT id FROM carts))
  WITH CHECK (tenant_id = app_tenant() AND cart_id IN (SELECT id FROM carts));

-- customer orders
ALTER TABLE customer_orders ENABLE ROW LEVEL SECURITY; ALTER TABLE customer_orders FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON customer_orders FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY own_read ON customer_orders FOR SELECT USING (user_id = app_user() AND app_role() = 'customer');
ALTER TABLE customer_order_items ENABLE ROW LEVEL SECURITY; ALTER TABLE customer_order_items FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON customer_order_items FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY own_read ON customer_order_items FOR SELECT USING (app_role() = 'customer' AND order_id IN (SELECT id FROM customer_orders));
CREATE POLICY supplier_read ON customer_order_items FOR SELECT USING (app_role() = 'supplier' AND id IN (
  SELECT l.order_item_id FROM order_item_po_links l JOIN purchase_order_items pi ON pi.id = l.po_item_id
  WHERE pi.po_id IN (SELECT id FROM purchase_orders)));

ALTER TABLE payments ENABLE ROW LEVEL SECURITY; ALTER TABLE payments FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON payments FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY own_read ON payments FOR SELECT USING (app_role() = 'customer' AND order_id IN (SELECT id FROM customer_orders));

-- purchase orders, shared with the supplier they are addressed to
ALTER TABLE purchase_orders ENABLE ROW LEVEL SECURITY; ALTER TABLE purchase_orders FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON purchase_orders FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY supplier_read ON purchase_orders FOR SELECT USING (app_role() = 'supplier' AND supplier_id = app_supplier() AND status <> 'draft');
CREATE POLICY supplier_update ON purchase_orders FOR UPDATE USING (app_role() = 'supplier' AND supplier_id = app_supplier() AND status <> 'draft')
  WITH CHECK (app_role() = 'supplier' AND supplier_id = app_supplier() AND status <> 'draft');
ALTER TABLE purchase_order_items ENABLE ROW LEVEL SECURITY; ALTER TABLE purchase_order_items FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON purchase_order_items FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY supplier_read ON purchase_order_items FOR SELECT USING (app_role() = 'supplier' AND po_id IN (SELECT id FROM purchase_orders));

-- shipments
ALTER TABLE shipments ENABLE ROW LEVEL SECURITY; ALTER TABLE shipments FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON shipments FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY supplier_read ON shipments FOR SELECT USING (app_role() = 'supplier' AND supplier_id = app_supplier());
CREATE POLICY own_read ON shipments FOR SELECT USING (app_role() = 'customer' AND order_id IN (SELECT id FROM customer_orders));
ALTER TABLE shipment_events ENABLE ROW LEVEL SECURITY; ALTER TABLE shipment_events FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON shipment_events FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY supplier_read ON shipment_events FOR SELECT USING (app_role() = 'supplier' AND shipment_id IN (SELECT id FROM shipments));
CREATE POLICY own_read ON shipment_events FOR SELECT USING (app_role() = 'customer' AND shipment_id IN (SELECT id FROM shipments));

-- payables and payouts
ALTER TABLE payables ENABLE ROW LEVEL SECURITY; ALTER TABLE payables FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON payables FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY supplier_read ON payables FOR SELECT USING (app_role() = 'supplier' AND supplier_id = app_supplier());
ALTER TABLE payable_payments ENABLE ROW LEVEL SECURITY; ALTER TABLE payable_payments FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON payable_payments FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY supplier_read ON payable_payments FOR SELECT USING (app_role() = 'supplier' AND supplier_id = app_supplier());
CREATE POLICY admin_read ON payable_payments FOR SELECT USING (app_is_admin());

-- support inbox
ALTER TABLE support_threads ENABLE ROW LEVEL SECURITY; ALTER TABLE support_threads FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON support_threads FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY own_read ON support_threads FOR SELECT USING (app_role() = 'customer' AND user_id = app_user());
ALTER TABLE support_messages ENABLE ROW LEVEL SECURITY; ALTER TABLE support_messages FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON support_messages FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY own_read ON support_messages FOR SELECT USING (app_role() = 'customer' AND thread_id IN (SELECT id FROM support_threads));

-- tenancy, staff, roles
ALTER TABLE tenants ENABLE ROW LEVEL SECURITY; ALTER TABLE tenants FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_read ON tenants FOR SELECT USING (id = app_tenant() OR app_is_admin() OR owner_user_id = app_user()
  OR id IN (SELECT tenant_id FROM tenant_memberships WHERE user_id = app_user()));
CREATE POLICY tenant_insert ON tenants FOR INSERT WITH CHECK (owner_user_id = app_user() AND app_role() = 'merchant_owner');
CREATE POLICY tenant_update ON tenants FOR UPDATE USING (app_is_admin() OR (id = app_tenant() AND app_role() = 'merchant_owner'))
  WITH CHECK (app_is_admin() OR (id = app_tenant() AND app_role() = 'merchant_owner'));
ALTER TABLE tenant_memberships ENABLE ROW LEVEL SECURITY; ALTER TABLE tenant_memberships FORCE ROW LEVEL SECURITY;
CREATE POLICY merchant_all ON tenant_memberships FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
CREATE POLICY own_read ON tenant_memberships FOR SELECT USING (user_id = app_user());
ALTER TABLE roles ENABLE ROW LEVEL SECURITY; ALTER TABLE roles FORCE ROW LEVEL SECURITY;
CREATE POLICY roles_read ON roles FOR SELECT USING (tenant_id = app_tenant() OR tenant_id IS NULL);
CREATE POLICY roles_write ON roles FOR ALL USING (tenant_id = app_tenant() AND app_is_merchant()) WITH CHECK (tenant_id = app_tenant() AND app_is_merchant());
ALTER TABLE subscriptions ENABLE ROW LEVEL SECURITY; ALTER TABLE subscriptions FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_read ON subscriptions FOR SELECT USING (tenant_id = app_tenant());
CREATE POLICY admin_all ON subscriptions FOR ALL USING (app_is_admin()) WITH CHECK (app_is_admin());

-- suppliers
ALTER TABLE supplier_profiles ENABLE ROW LEVEL SECURITY; ALTER TABLE supplier_profiles FORCE ROW LEVEL SECURITY;
CREATE POLICY sp_read ON supplier_profiles FOR SELECT USING (
  user_id = app_user() OR app_is_admin()
  OR (created_by_tenant IS NOT NULL AND created_by_tenant = app_tenant())
  OR id IN (SELECT supplier_id FROM merchant_suppliers)
  OR (app_is_merchant() AND user_id IS NOT NULL AND status = 'active'));
CREATE POLICY sp_insert ON supplier_profiles FOR INSERT WITH CHECK (
  (user_id = app_user() AND app_role() = 'supplier')
  OR (created_by_tenant = app_tenant() AND user_id IS NULL AND app_is_merchant()) OR app_is_admin());
CREATE POLICY sp_update ON supplier_profiles FOR UPDATE USING (
  (user_id = app_user() AND app_role() = 'supplier') OR app_is_admin()
  OR (created_by_tenant = app_tenant() AND user_id IS NULL AND app_is_merchant()))
  WITH CHECK ((user_id = app_user() AND app_role() = 'supplier') OR app_is_admin()
  OR (created_by_tenant = app_tenant() AND user_id IS NULL AND app_is_merchant()));
ALTER TABLE supplier_products ENABLE ROW LEVEL SECURITY; ALTER TABLE supplier_products FORCE ROW LEVEL SECURITY;
CREATE POLICY spr_read ON supplier_products FOR SELECT USING (supplier_id IN (SELECT id FROM supplier_profiles));
CREATE POLICY spr_owner ON supplier_products FOR ALL USING (app_role() = 'supplier' AND supplier_id = app_supplier())
  WITH CHECK (app_role() = 'supplier' AND supplier_id = app_supplier());

-- per-user and platform tables
ALTER TABLE user_addresses ENABLE ROW LEVEL SECURITY; ALTER TABLE user_addresses FORCE ROW LEVEL SECURITY;
CREATE POLICY own ON user_addresses FOR ALL USING (user_id = app_user()) WITH CHECK (user_id = app_user());
ALTER TABLE notifications ENABLE ROW LEVEL SECURITY; ALTER TABLE notifications FORCE ROW LEVEL SECURITY;
CREATE POLICY own_read ON notifications FOR SELECT USING (user_id = app_user());
CREATE POLICY own_update ON notifications FOR UPDATE USING (user_id = app_user()) WITH CHECK (user_id = app_user());
CREATE POLICY insert_any ON notifications FOR INSERT WITH CHECK (true);
ALTER TABLE audit_logs ENABLE ROW LEVEL SECURITY; ALTER TABLE audit_logs FORCE ROW LEVEL SECURITY;
CREATE POLICY audit_read ON audit_logs FOR SELECT USING (app_is_admin() OR (tenant_id = app_tenant() AND app_is_merchant()));
CREATE POLICY audit_insert ON audit_logs FOR INSERT WITH CHECK (true);
ALTER TABLE subscription_plans ENABLE ROW LEVEL SECURITY; ALTER TABLE subscription_plans FORCE ROW LEVEL SECURITY;
CREATE POLICY plans_read ON subscription_plans FOR SELECT USING (true);
CREATE POLICY plans_write ON subscription_plans FOR ALL USING (app_is_admin()) WITH CHECK (app_is_admin());
ALTER TABLE platform_settings ENABLE ROW LEVEL SECURITY; ALTER TABLE platform_settings FORCE ROW LEVEL SECURITY;
CREATE POLICY ps_read ON platform_settings FOR SELECT USING (true);
CREATE POLICY ps_write ON platform_settings FOR ALL USING (app_is_admin()) WITH CHECK (app_is_admin());
ALTER TABLE platform_backups ENABLE ROW LEVEL SECURITY; ALTER TABLE platform_backups FORCE ROW LEVEL SECURITY;
CREATE POLICY backups_admin ON platform_backups FOR ALL USING (app_is_admin()) WITH CHECK (app_is_admin());

-- Reference data: permission role templates (copied into each merchant when it registers) and platform defaults.
-- The schema owner is subject to FORCE ROW LEVEL SECURITY too, so it is lifted only while seeding these two tables.
ALTER TABLE roles NO FORCE ROW LEVEL SECURITY;
ALTER TABLE platform_settings NO FORCE ROW LEVEL SECURITY;
INSERT INTO roles (tenant_id, name, description, permissions, is_template) VALUES
 (NULL, 'Manager', 'Runs day-to-day operations', (SELECT array_agg(r || '.' || a) FROM unnest(ARRAY['products','suppliers','inventory','orders','shipments','payments','refunds','purchasing','pos','warehouse','customers','crm','promotions','accounting','reports','settings','audit']) r, unnest(ARRAY['view','create','edit','delete','approve','process']) a), true),
 (NULL, 'Accountant', 'Financial records and reports', ARRAY['accounting.view','accounting.create','accounting.edit','accounting.delete','accounting.approve','accounting.process','payments.view','refunds.view','orders.view','purchasing.view','suppliers.view','reports.view','customers.view'], true),
 (NULL, 'Inventory Staff', 'Products and stock', ARRAY['products.view','products.create','products.edit','inventory.view','inventory.create','inventory.edit','inventory.process','suppliers.view','purchasing.view','purchasing.create','purchasing.edit','warehouse.view'], true),
 (NULL, 'Warehouse Staff', 'Receiving, put-away, picking, shipments', ARRAY['warehouse.view','warehouse.create','warehouse.edit','warehouse.process','inventory.view','orders.view','shipments.view','shipments.create','shipments.edit','shipments.process','purchasing.view'], true),
 (NULL, 'Cashier', 'POS and permitted sales', ARRAY['pos.view','pos.create','pos.process','products.view','inventory.view','customers.view','customers.create'], true),
 (NULL, 'Customer Service', 'Customer and order inquiries', ARRAY['orders.view','orders.edit','customers.view','customers.create','customers.edit','crm.view','crm.create','crm.edit','crm.process','refunds.view','refunds.create','shipments.view'], true),
 (NULL, 'Sales Staff', 'Orders and customers', ARRAY['orders.view','orders.create','orders.edit','orders.process','customers.view','customers.create','customers.edit','products.view','promotions.view','inventory.view'], true);

INSERT INTO platform_settings (key, value) VALUES
 ('payment_methods', '["cod","gcash","maya","card","bank_transfer"]'),
 ('shipping_kinds', '["standard","express","same_day","local","pickup","custom"]'),
 ('platform_name', '"TindaHUB"'),
 ('maintenance_notice', '""'),
 ('require_supplier_approval', 'true');
ALTER TABLE roles FORCE ROW LEVEL SECURITY;
ALTER TABLE platform_settings FORCE ROW LEVEL SECURITY;

-- Grants for the application role (it must NOT be a superuser and must NOT have BYPASSRLS).
DO $$ BEGIN
  IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'tindahub_app') THEN
    GRANT USAGE ON SCHEMA public TO tindahub_app;
    GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO tindahub_app;
    GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO tindahub_app;
    GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA public TO tindahub_app;
    -- append-only records: no update or delete from the application role
    REVOKE UPDATE, DELETE ON audit_logs, stock_movements, loyalty_ledger, shipment_events, login_attempts FROM tindahub_app;
    REVOKE UPDATE ON audit_logs, stock_movements, loyalty_ledger, shipment_events FROM tindahub_app;
    REVOKE DELETE ON tenants, users, customer_orders, customer_order_items, payments, refunds, purchase_orders, purchase_order_items,
      pos_sales, pos_sale_items, payables, payable_payments, income_entries, expenses FROM tindahub_app;
  END IF;
END $$;

-- Authentication helpers: resolve what an already-authenticated user belongs to (called only with the session's user id).
CREATE FUNCTION auth_memberships(p_user uuid)
RETURNS TABLE (tenant_id uuid, tenant_name text, slug text, tenant_status text, kind text, permissions text[])
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public AS $$
  SELECT t.id, t.name, t.slug, t.status, m.kind, coalesce(r.permissions, '{}')
  FROM tenant_memberships m JOIN tenants t ON t.id = m.tenant_id
  LEFT JOIN roles r ON r.id = m.role_id
  WHERE m.user_id = p_user AND m.status = 'active'
  ORDER BY m.created_at
$$;
CREATE FUNCTION auth_supplier(p_user uuid) RETURNS TABLE (id uuid, status text)
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public AS $$
  SELECT sp.id, sp.status FROM supplier_profiles sp WHERE sp.user_id = p_user
$$;
REVOKE ALL ON FUNCTION auth_memberships(uuid), auth_supplier(uuid) FROM PUBLIC;
DO $$ BEGIN
  IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'tindahub_app') THEN
    GRANT EXECUTE ON FUNCTION auth_memberships(uuid), auth_supplier(uuid), resolve_store(text) TO tindahub_app;
  END IF;
END $$;
