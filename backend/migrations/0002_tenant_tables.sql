-- Tenant-owned tables. Every table has tenant_id (defaults to the transaction's tenant context).
-- Cross-table references use composite (tenant_id, id) keys so a row can never point at another tenant's row.

CREATE TABLE doc_counters (
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  kind text NOT NULL,
  last_no bigint NOT NULL DEFAULT 0,
  PRIMARY KEY (tenant_id, kind)
);
CREATE FUNCTION next_doc_no(p_kind text, p_prefix text) RETURNS text LANGUAGE plpgsql AS $$
DECLARE n bigint;
BEGIN
  INSERT INTO doc_counters (tenant_id, kind, last_no) VALUES (app_tenant(), p_kind, 1)
  ON CONFLICT (tenant_id, kind) DO UPDATE SET last_no = doc_counters.last_no + 1
  RETURNING last_no INTO n;
  RETURN p_prefix || '-' || lpad(n::text, 6, '0');
END $$;

CREATE TABLE tenant_settings (
  tenant_id uuid PRIMARY KEY DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  currency text NOT NULL DEFAULT 'PHP' CHECK (currency ~ '^[A-Z]{3}$'),
  tax_name text NOT NULL DEFAULT 'Tax',
  tax_rate numeric(5,2) NOT NULL DEFAULT 0 CHECK (tax_rate >= 0 AND tax_rate <= 100),
  tax_inclusive boolean NOT NULL DEFAULT true,
  fiscal_year_start_month int NOT NULL DEFAULT 1 CHECK (fiscal_year_start_month BETWEEN 1 AND 12),
  payment_terms_days int NOT NULL DEFAULT 30 CHECK (payment_terms_days >= 0),
  low_stock_default int NOT NULL DEFAULT 5 CHECK (low_stock_default >= 0),
  out_of_stock_behavior text NOT NULL DEFAULT 'show_unavailable' CHECK (out_of_stock_behavior IN ('hide','show_unavailable','backorder')),
  reservation_rule text NOT NULL DEFAULT 'on_order' CHECK (reservation_rule IN ('on_order','on_payment')),
  auto_confirm_orders boolean NOT NULL DEFAULT false,
  loyalty_points_per_peso numeric(8,4) NOT NULL DEFAULT 0.01 CHECK (loyalty_points_per_peso >= 0),
  loyalty_peso_per_point numeric(8,4) NOT NULL DEFAULT 1 CHECK (loyalty_peso_per_point >= 0),
  enabled_payment_methods text[] NOT NULL DEFAULT ARRAY['cod','gcash','maya','card','bank_transfer'],
  bank_transfer_instructions text,
  notify_prefs jsonb NOT NULL DEFAULT '{"new_order":true,"payment":true,"low_stock":true,"purchase_order":true,"shipment":true,"refund":true}',
  updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE roles (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE CASCADE,
  name text NOT NULL,
  description text,
  permissions text[] NOT NULL DEFAULT '{}',
  is_template boolean NOT NULL DEFAULT false,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX roles_tenant_name_uq ON roles (tenant_id, lower(name)) WHERE tenant_id IS NOT NULL;
CREATE UNIQUE INDEX roles_template_name_uq ON roles (lower(name)) WHERE tenant_id IS NULL;
CREATE TRIGGER roles_upd BEFORE UPDATE ON roles FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE tenant_memberships (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  kind text NOT NULL CHECK (kind IN ('owner','staff')),
  role_id uuid REFERENCES roles(id) ON DELETE RESTRICT,
  status text NOT NULL DEFAULT 'active' CHECK (status IN ('active','disabled')),
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, user_id)
);
CREATE INDEX memberships_user_idx ON tenant_memberships (user_id);

CREATE TABLE stores (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL UNIQUE DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  name text NOT NULL,
  tagline text,
  logo_url text,
  banner_url text,
  description text,
  contact_email text,
  phone text,
  address text,
  policies text,
  theme_color text NOT NULL DEFAULT '#0f766e' CHECK (theme_color ~ '^#[0-9a-fA-F]{6}$'),
  is_published boolean NOT NULL DEFAULT false,
  updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE categories (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  parent_id uuid,
  name text NOT NULL,
  slug text NOT NULL CHECK (slug ~ '^[a-z0-9][a-z0-9-]*$'),
  sort_order int NOT NULL DEFAULT 0,
  active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, slug),
  FOREIGN KEY (tenant_id, parent_id) REFERENCES categories (tenant_id, id)
);

CREATE TABLE products (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  category_id uuid,
  name text NOT NULL,
  slug text NOT NULL CHECK (slug ~ '^[a-z0-9][a-z0-9-]*$'),
  description text,
  image_urls text[] NOT NULL DEFAULT '{}',
  attributes jsonb NOT NULL DEFAULT '{}',
  status text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','active','archived')),
  is_featured boolean NOT NULL DEFAULT false,
  inventory_method text NOT NULL DEFAULT 'supplier' CHECK (inventory_method IN ('merchant','supplier','none')),
  pricing_method text NOT NULL DEFAULT 'manual' CHECK (pricing_method IN ('manual','fixed_markup','percent_markup')),
  markup_value numeric(14,2) NOT NULL DEFAULT 0 CHECK (markup_value >= 0),
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, slug),
  FOREIGN KEY (tenant_id, category_id) REFERENCES categories (tenant_id, id)
);
CREATE INDEX products_cat_idx ON products (tenant_id, category_id);
CREATE INDEX products_status_idx ON products (tenant_id, status);
CREATE TRIGGER products_upd BEFORE UPDATE ON products FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE product_variants (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  product_id uuid NOT NULL,
  sku text NOT NULL,
  name text NOT NULL DEFAULT 'Default',
  options jsonb NOT NULL DEFAULT '{}',
  selling_price numeric(14,2) NOT NULL CHECK (selling_price >= 0),
  cost_price numeric(14,2) NOT NULL DEFAULT 0 CHECK (cost_price >= 0),
  low_stock_threshold int CHECK (low_stock_threshold >= 0),
  image_url text,
  active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, sku),
  FOREIGN KEY (tenant_id, product_id) REFERENCES products (tenant_id, id)
);
CREATE INDEX variants_product_idx ON product_variants (tenant_id, product_id);
CREATE TRIGGER variants_upd BEFORE UPDATE ON product_variants FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE merchant_suppliers (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  supplier_id uuid NOT NULL REFERENCES supplier_profiles(id) ON DELETE RESTRICT,
  nickname text,
  payment_terms_days int NOT NULL DEFAULT 30 CHECK (payment_terms_days >= 0),
  is_active boolean NOT NULL DEFAULT true,
  notes text,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, supplier_id)
);

CREATE TABLE product_supplier_links (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  variant_id uuid NOT NULL,
  supplier_id uuid NOT NULL,
  supplier_product_id uuid REFERENCES supplier_products(id) ON DELETE SET NULL,
  supplier_sku text,
  supplier_cost numeric(14,2) NOT NULL CHECK (supplier_cost >= 0),
  supplier_stock int CHECK (supplier_stock >= 0),
  is_preferred boolean NOT NULL DEFAULT false,
  lead_days int CHECK (lead_days >= 0),
  active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, variant_id, supplier_id),
  FOREIGN KEY (tenant_id, variant_id) REFERENCES product_variants (tenant_id, id),
  FOREIGN KEY (tenant_id, supplier_id) REFERENCES merchant_suppliers (tenant_id, supplier_id)
);
CREATE UNIQUE INDEX one_preferred_supplier_uq ON product_supplier_links (tenant_id, variant_id) WHERE is_preferred;
CREATE TRIGGER psl_upd BEFORE UPDATE ON product_supplier_links FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE warehouse_locations (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  code text NOT NULL,
  name text NOT NULL,
  kind text NOT NULL DEFAULT 'storage' CHECK (kind IN ('storage','receiving','packing','staging')),
  active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, code)
);

CREATE TABLE inventory (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  variant_id uuid NOT NULL,
  location_id uuid NOT NULL,
  on_hand int NOT NULL DEFAULT 0 CHECK (on_hand >= 0),
  reserved int NOT NULL DEFAULT 0 CHECK (reserved >= 0),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, variant_id, location_id),
  FOREIGN KEY (tenant_id, variant_id) REFERENCES product_variants (tenant_id, id),
  FOREIGN KEY (tenant_id, location_id) REFERENCES warehouse_locations (tenant_id, id)
);

CREATE TABLE stock_movements (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  variant_id uuid NOT NULL,
  location_id uuid NOT NULL,
  qty_delta int NOT NULL CHECK (qty_delta <> 0),
  reason text NOT NULL CHECK (reason IN ('receiving','putaway','shipment','pos_sale','pos_void','transfer','adjustment','cycle_count','return','initial')),
  ref_type text,
  ref_id uuid,
  note text,
  created_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  FOREIGN KEY (tenant_id, variant_id) REFERENCES product_variants (tenant_id, id),
  FOREIGN KEY (tenant_id, location_id) REFERENCES warehouse_locations (tenant_id, id)
);
CREATE INDEX stock_movements_idx ON stock_movements (tenant_id, variant_id, created_at DESC);

CREATE TABLE customers (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  user_id uuid REFERENCES users(id) ON DELETE SET NULL,
  name text NOT NULL,
  email text,
  phone text,
  address text,
  notes text,
  tags text[] NOT NULL DEFAULT '{}',
  source text NOT NULL DEFAULT 'manual' CHECK (source IN ('manual','storefront','pos')),
  is_active boolean NOT NULL DEFAULT true,
  loyalty_points int NOT NULL DEFAULT 0 CHECK (loyalty_points >= 0),
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX customers_email_uq ON customers (tenant_id, lower(email)) WHERE email IS NOT NULL;
CREATE UNIQUE INDEX customers_user_uq ON customers (tenant_id, user_id) WHERE user_id IS NOT NULL;
CREATE TRIGGER customers_upd BEFORE UPDATE ON customers FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE segments (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  name text NOT NULL,
  description text,
  criteria jsonb NOT NULL DEFAULT '{}',
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, name)
);

CREATE TABLE carts (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE CASCADE,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, user_id)
);
CREATE TABLE cart_items (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE CASCADE,
  cart_id uuid NOT NULL,
  variant_id uuid NOT NULL,
  qty int NOT NULL CHECK (qty > 0 AND qty <= 999),
  UNIQUE (cart_id, variant_id),
  FOREIGN KEY (tenant_id, cart_id) REFERENCES carts (tenant_id, id) ON DELETE CASCADE,
  FOREIGN KEY (tenant_id, variant_id) REFERENCES product_variants (tenant_id, id) ON DELETE CASCADE
);

CREATE TABLE shipping_options (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  name text NOT NULL,
  kind text NOT NULL DEFAULT 'standard' CHECK (kind IN ('standard','express','same_day','local','pickup','custom')),
  fee numeric(14,2) NOT NULL DEFAULT 0 CHECK (fee >= 0),
  free_over numeric(14,2) CHECK (free_over >= 0),
  provinces text[] NOT NULL DEFAULT '{}',
  provider text,
  est_days int CHECK (est_days >= 0),
  active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id)
);

CREATE TABLE discounts (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  code text NOT NULL,
  name text NOT NULL,
  kind text NOT NULL CHECK (kind IN ('percent','fixed','free_shipping')),
  value numeric(14,2) NOT NULL DEFAULT 0 CHECK (value >= 0),
  min_purchase numeric(14,2) NOT NULL DEFAULT 0 CHECK (min_purchase >= 0),
  starts_at timestamptz,
  ends_at timestamptz,
  usage_limit int CHECK (usage_limit > 0),
  used_count int NOT NULL DEFAULT 0,
  product_id uuid,
  category_id uuid,
  active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  CHECK (kind <> 'percent' OR value <= 100),
  FOREIGN KEY (tenant_id, product_id) REFERENCES products (tenant_id, id),
  FOREIGN KEY (tenant_id, category_id) REFERENCES categories (tenant_id, id)
);
CREATE UNIQUE INDEX discounts_code_uq ON discounts (tenant_id, upper(code));

CREATE TABLE customer_orders (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  order_no text NOT NULL,
  customer_id uuid NOT NULL,
  user_id uuid REFERENCES users(id) ON DELETE SET NULL,
  status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','confirmed','processing','partially_shipped','shipped','delivered','completed','cancelled','returned')),
  payment_status text NOT NULL DEFAULT 'unpaid' CHECK (payment_status IN ('unpaid','cod_pending','pending','paid','failed','partially_refunded','refunded')),
  subtotal numeric(14,2) NOT NULL CHECK (subtotal >= 0),
  discount_total numeric(14,2) NOT NULL DEFAULT 0 CHECK (discount_total >= 0),
  shipping_fee numeric(14,2) NOT NULL DEFAULT 0 CHECK (shipping_fee >= 0),
  tax_total numeric(14,2) NOT NULL DEFAULT 0 CHECK (tax_total >= 0),
  grand_total numeric(14,2) NOT NULL CHECK (grand_total >= 0),
  discount_id uuid,
  discount_code text,
  shipping_option_id uuid,
  shipping_option_name text,
  payment_method text NOT NULL CHECK (payment_method IN ('cod','gcash','maya','card','bank_transfer','cash')),
  ship_name text NOT NULL,
  ship_phone text NOT NULL,
  ship_address jsonb NOT NULL DEFAULT '{}',
  notes text,
  source text NOT NULL DEFAULT 'storefront' CHECK (source IN ('storefront','manual')),
  placed_at timestamptz NOT NULL DEFAULT now(),
  confirmed_at timestamptz,
  cancelled_at timestamptz,
  completed_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, order_no),
  FOREIGN KEY (tenant_id, customer_id) REFERENCES customers (tenant_id, id),
  FOREIGN KEY (tenant_id, discount_id) REFERENCES discounts (tenant_id, id),
  FOREIGN KEY (tenant_id, shipping_option_id) REFERENCES shipping_options (tenant_id, id)
);
CREATE INDEX orders_status_idx ON customer_orders (tenant_id, status, placed_at DESC);
CREATE INDEX orders_user_idx ON customer_orders (user_id);
CREATE INDEX orders_customer_idx ON customer_orders (tenant_id, customer_id);
CREATE TRIGGER orders_upd BEFORE UPDATE ON customer_orders FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE customer_order_items (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  order_id uuid NOT NULL,
  variant_id uuid NOT NULL,
  product_name text NOT NULL,
  variant_name text NOT NULL,
  sku text NOT NULL,
  qty int NOT NULL CHECK (qty > 0),
  unit_price numeric(14,2) NOT NULL CHECK (unit_price >= 0),
  unit_cost numeric(14,2) NOT NULL DEFAULT 0 CHECK (unit_cost >= 0),
  line_total numeric(14,2) NOT NULL CHECK (line_total >= 0),
  reserved_qty int NOT NULL DEFAULT 0 CHECK (reserved_qty >= 0),
  shipped_qty int NOT NULL DEFAULT 0 CHECK (shipped_qty >= 0),
  UNIQUE (tenant_id, id),
  CHECK (shipped_qty <= qty),
  FOREIGN KEY (tenant_id, order_id) REFERENCES customer_orders (tenant_id, id),
  FOREIGN KEY (tenant_id, variant_id) REFERENCES product_variants (tenant_id, id)
);
CREATE INDEX order_items_order_idx ON customer_order_items (tenant_id, order_id);

CREATE TABLE purchase_orders (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  po_no text NOT NULL,
  supplier_id uuid NOT NULL REFERENCES supplier_profiles(id) ON DELETE RESTRICT,
  order_id uuid,
  fulfillment_type text NOT NULL DEFAULT 'dropship' CHECK (fulfillment_type IN ('dropship','stock')),
  status text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','sent','accepted','rejected','shipped','received','closed','cancelled')),
  submission_method text NOT NULL DEFAULT 'platform' CHECK (submission_method IN ('platform','manual')),
  total_cost numeric(14,2) NOT NULL DEFAULT 0 CHECK (total_cost >= 0),
  payment_terms_days int NOT NULL DEFAULT 30 CHECK (payment_terms_days >= 0),
  expected_date date,
  ship_to jsonb NOT NULL DEFAULT '{}',
  notes text,
  rejected_reason text,
  sent_at timestamptz,
  accepted_at timestamptz,
  shipped_at timestamptz,
  received_at timestamptz,
  created_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, po_no),
  FOREIGN KEY (tenant_id, order_id) REFERENCES customer_orders (tenant_id, id),
  FOREIGN KEY (tenant_id, supplier_id) REFERENCES merchant_suppliers (tenant_id, supplier_id)
);
CREATE INDEX po_supplier_idx ON purchase_orders (supplier_id, status);
CREATE INDEX po_order_idx ON purchase_orders (tenant_id, order_id);
CREATE TRIGGER po_upd BEFORE UPDATE ON purchase_orders FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE purchase_order_items (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  po_id uuid NOT NULL,
  variant_id uuid NOT NULL,
  supplier_product_id uuid REFERENCES supplier_products(id) ON DELETE SET NULL,
  product_name text NOT NULL,
  sku text NOT NULL,
  qty int NOT NULL CHECK (qty > 0),
  unit_cost numeric(14,2) NOT NULL CHECK (unit_cost >= 0),
  line_total numeric(14,2) NOT NULL CHECK (line_total >= 0),
  received_qty int NOT NULL DEFAULT 0 CHECK (received_qty >= 0),
  UNIQUE (tenant_id, id),
  FOREIGN KEY (tenant_id, po_id) REFERENCES purchase_orders (tenant_id, id),
  FOREIGN KEY (tenant_id, variant_id) REFERENCES product_variants (tenant_id, id)
);

CREATE TABLE order_item_po_links (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  order_item_id uuid NOT NULL,
  po_item_id uuid NOT NULL,
  qty int NOT NULL CHECK (qty > 0),
  FOREIGN KEY (tenant_id, order_item_id) REFERENCES customer_order_items (tenant_id, id),
  FOREIGN KEY (tenant_id, po_item_id) REFERENCES purchase_order_items (tenant_id, id)
);
CREATE INDEX oipl_item_idx ON order_item_po_links (tenant_id, order_item_id);

CREATE TABLE shipments (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  shipment_no text NOT NULL,
  direction text NOT NULL DEFAULT 'outbound' CHECK (direction IN ('outbound','inbound')),
  order_id uuid,
  po_id uuid,
  supplier_id uuid REFERENCES supplier_profiles(id) ON DELETE RESTRICT,
  carrier text,
  tracking_no text,
  status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','packed','shipped','in_transit','delivered','failed','returned')),
  ship_to jsonb NOT NULL DEFAULT '{}',
  shipped_at timestamptz,
  delivered_at timestamptz,
  notes text,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, shipment_no),
  FOREIGN KEY (tenant_id, order_id) REFERENCES customer_orders (tenant_id, id),
  FOREIGN KEY (tenant_id, po_id) REFERENCES purchase_orders (tenant_id, id)
);
CREATE INDEX shipments_order_idx ON shipments (tenant_id, order_id);
CREATE INDEX shipments_supplier_idx ON shipments (supplier_id);
CREATE TRIGGER shipments_upd BEFORE UPDATE ON shipments FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE shipment_items (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  shipment_id uuid NOT NULL,
  order_item_id uuid NOT NULL,
  qty int NOT NULL CHECK (qty > 0),
  FOREIGN KEY (tenant_id, shipment_id) REFERENCES shipments (tenant_id, id),
  FOREIGN KEY (tenant_id, order_item_id) REFERENCES customer_order_items (tenant_id, id)
);

CREATE TABLE shipment_events (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  shipment_id uuid NOT NULL,
  status text NOT NULL,
  note text,
  created_by uuid,
  at timestamptz NOT NULL DEFAULT now(),
  FOREIGN KEY (tenant_id, shipment_id) REFERENCES shipments (tenant_id, id)
);
CREATE INDEX shipment_events_idx ON shipment_events (tenant_id, shipment_id, at);

CREATE TABLE pos_sales (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  receipt_no text NOT NULL,
  cashier_user_id uuid,
  customer_id uuid,
  subtotal numeric(14,2) NOT NULL CHECK (subtotal >= 0),
  discount_total numeric(14,2) NOT NULL DEFAULT 0 CHECK (discount_total >= 0),
  tax_total numeric(14,2) NOT NULL DEFAULT 0 CHECK (tax_total >= 0),
  grand_total numeric(14,2) NOT NULL CHECK (grand_total >= 0),
  payment_method text NOT NULL CHECK (payment_method IN ('cash','gcash','maya','card','bank_transfer')),
  amount_tendered numeric(14,2) NOT NULL CHECK (amount_tendered >= 0),
  change_due numeric(14,2) NOT NULL DEFAULT 0 CHECK (change_due >= 0),
  status text NOT NULL DEFAULT 'completed' CHECK (status IN ('completed','voided')),
  voided_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, receipt_no),
  FOREIGN KEY (tenant_id, customer_id) REFERENCES customers (tenant_id, id)
);
CREATE TABLE pos_sale_items (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  sale_id uuid NOT NULL,
  variant_id uuid NOT NULL,
  location_id uuid,
  product_name text NOT NULL,
  sku text NOT NULL,
  qty int NOT NULL CHECK (qty > 0),
  unit_price numeric(14,2) NOT NULL CHECK (unit_price >= 0),
  unit_cost numeric(14,2) NOT NULL DEFAULT 0 CHECK (unit_cost >= 0),
  line_total numeric(14,2) NOT NULL CHECK (line_total >= 0),
  FOREIGN KEY (tenant_id, sale_id) REFERENCES pos_sales (tenant_id, id),
  FOREIGN KEY (tenant_id, variant_id) REFERENCES product_variants (tenant_id, id)
);

CREATE TABLE payments (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  order_id uuid,
  pos_sale_id uuid,
  method text NOT NULL CHECK (method IN ('cod','gcash','maya','card','bank_transfer','cash')),
  status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','paid','failed','cancelled','partially_refunded','refunded')),
  amount numeric(14,2) NOT NULL CHECK (amount >= 0),
  refunded_amount numeric(14,2) NOT NULL DEFAULT 0 CHECK (refunded_amount >= 0),
  provider text NOT NULL DEFAULT 'manual' CHECK (provider IN ('manual','sandbox')),
  provider_ref text,
  test_mode boolean NOT NULL DEFAULT true,
  paid_at timestamptz,
  notes text,
  recorded_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  CHECK (order_id IS NOT NULL OR pos_sale_id IS NOT NULL),
  CHECK (refunded_amount <= amount),
  FOREIGN KEY (tenant_id, order_id) REFERENCES customer_orders (tenant_id, id),
  FOREIGN KEY (tenant_id, pos_sale_id) REFERENCES pos_sales (tenant_id, id)
);
CREATE INDEX payments_order_idx ON payments (tenant_id, order_id);
CREATE TRIGGER payments_upd BEFORE UPDATE ON payments FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE order_returns (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  return_no text NOT NULL,
  order_id uuid NOT NULL,
  status text NOT NULL DEFAULT 'requested' CHECK (status IN ('requested','approved','received','rejected','closed')),
  reason text NOT NULL,
  restock boolean NOT NULL DEFAULT false,
  restock_location_id uuid,
  created_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, return_no),
  FOREIGN KEY (tenant_id, order_id) REFERENCES customer_orders (tenant_id, id),
  FOREIGN KEY (tenant_id, restock_location_id) REFERENCES warehouse_locations (tenant_id, id)
);
CREATE TRIGGER returns_upd BEFORE UPDATE ON order_returns FOR EACH ROW EXECUTE FUNCTION set_updated_at();
CREATE TABLE order_return_items (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  return_id uuid NOT NULL,
  order_item_id uuid NOT NULL,
  qty int NOT NULL CHECK (qty > 0),
  FOREIGN KEY (tenant_id, return_id) REFERENCES order_returns (tenant_id, id),
  FOREIGN KEY (tenant_id, order_item_id) REFERENCES customer_order_items (tenant_id, id)
);

CREATE TABLE refunds (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  payment_id uuid NOT NULL,
  order_id uuid,
  return_id uuid,
  amount numeric(14,2) NOT NULL CHECK (amount > 0),
  reason text,
  status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','processed','rejected')),
  processed_at timestamptz,
  created_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  FOREIGN KEY (tenant_id, payment_id) REFERENCES payments (tenant_id, id),
  FOREIGN KEY (tenant_id, order_id) REFERENCES customer_orders (tenant_id, id),
  FOREIGN KEY (tenant_id, return_id) REFERENCES order_returns (tenant_id, id)
);

CREATE TABLE goods_receipts (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  receipt_no text NOT NULL,
  po_id uuid NOT NULL,
  location_id uuid NOT NULL,
  status text NOT NULL DEFAULT 'received' CHECK (status IN ('received','put_away')),
  notes text,
  received_by uuid,
  received_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, receipt_no),
  FOREIGN KEY (tenant_id, po_id) REFERENCES purchase_orders (tenant_id, id),
  FOREIGN KEY (tenant_id, location_id) REFERENCES warehouse_locations (tenant_id, id)
);
CREATE TABLE goods_receipt_items (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  receipt_id uuid NOT NULL,
  po_item_id uuid NOT NULL,
  variant_id uuid NOT NULL,
  qty int NOT NULL CHECK (qty > 0),
  putaway_qty int NOT NULL DEFAULT 0 CHECK (putaway_qty >= 0),
  UNIQUE (tenant_id, id),
  CHECK (putaway_qty <= qty),
  FOREIGN KEY (tenant_id, receipt_id) REFERENCES goods_receipts (tenant_id, id),
  FOREIGN KEY (tenant_id, po_item_id) REFERENCES purchase_order_items (tenant_id, id),
  FOREIGN KEY (tenant_id, variant_id) REFERENCES product_variants (tenant_id, id)
);
CREATE TABLE putaways (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  receipt_item_id uuid NOT NULL,
  to_location_id uuid NOT NULL,
  qty int NOT NULL CHECK (qty > 0),
  created_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  FOREIGN KEY (tenant_id, receipt_item_id) REFERENCES goods_receipt_items (tenant_id, id),
  FOREIGN KEY (tenant_id, to_location_id) REFERENCES warehouse_locations (tenant_id, id)
);

CREATE TABLE pick_lists (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  pick_no text NOT NULL,
  order_id uuid NOT NULL,
  status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','picking','picked','packed')),
  assigned_to uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, pick_no),
  FOREIGN KEY (tenant_id, order_id) REFERENCES customer_orders (tenant_id, id)
);
CREATE TRIGGER pick_lists_upd BEFORE UPDATE ON pick_lists FOR EACH ROW EXECUTE FUNCTION set_updated_at();
CREATE TABLE pick_list_items (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  pick_list_id uuid NOT NULL,
  order_item_id uuid NOT NULL,
  variant_id uuid NOT NULL,
  location_id uuid NOT NULL,
  qty int NOT NULL CHECK (qty > 0),
  picked_qty int NOT NULL DEFAULT 0 CHECK (picked_qty >= 0),
  CHECK (picked_qty <= qty),
  FOREIGN KEY (tenant_id, pick_list_id) REFERENCES pick_lists (tenant_id, id),
  FOREIGN KEY (tenant_id, order_item_id) REFERENCES customer_order_items (tenant_id, id),
  FOREIGN KEY (tenant_id, variant_id) REFERENCES product_variants (tenant_id, id),
  FOREIGN KEY (tenant_id, location_id) REFERENCES warehouse_locations (tenant_id, id)
);

CREATE TABLE stock_transfers (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  transfer_no text NOT NULL,
  from_location_id uuid NOT NULL,
  to_location_id uuid NOT NULL,
  status text NOT NULL DEFAULT 'completed' CHECK (status IN ('completed')),
  notes text,
  created_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, transfer_no),
  CHECK (from_location_id <> to_location_id),
  FOREIGN KEY (tenant_id, from_location_id) REFERENCES warehouse_locations (tenant_id, id),
  FOREIGN KEY (tenant_id, to_location_id) REFERENCES warehouse_locations (tenant_id, id)
);
CREATE TABLE stock_transfer_items (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  transfer_id uuid NOT NULL,
  variant_id uuid NOT NULL,
  qty int NOT NULL CHECK (qty > 0),
  FOREIGN KEY (tenant_id, transfer_id) REFERENCES stock_transfers (tenant_id, id),
  FOREIGN KEY (tenant_id, variant_id) REFERENCES product_variants (tenant_id, id)
);

CREATE TABLE cycle_counts (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  count_no text NOT NULL,
  location_id uuid NOT NULL,
  status text NOT NULL DEFAULT 'open' CHECK (status IN ('open','completed')),
  notes text,
  started_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  completed_at timestamptz,
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, count_no),
  FOREIGN KEY (tenant_id, location_id) REFERENCES warehouse_locations (tenant_id, id)
);
CREATE TABLE cycle_count_lines (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  count_id uuid NOT NULL,
  variant_id uuid NOT NULL,
  system_qty int NOT NULL,
  counted_qty int CHECK (counted_qty >= 0),
  UNIQUE (count_id, variant_id),
  FOREIGN KEY (tenant_id, count_id) REFERENCES cycle_counts (tenant_id, id),
  FOREIGN KEY (tenant_id, variant_id) REFERENCES product_variants (tenant_id, id)
);

CREATE TABLE campaigns (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  name text NOT NULL,
  segment_id uuid,
  channel text NOT NULL DEFAULT 'in_app' CHECK (channel IN ('in_app','email','manual')),
  subject text NOT NULL,
  body text NOT NULL,
  status text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','sent')),
  recipients_count int NOT NULL DEFAULT 0,
  sent_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  FOREIGN KEY (tenant_id, segment_id) REFERENCES segments (tenant_id, id)
);

CREATE TABLE support_threads (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  customer_id uuid NOT NULL,
  user_id uuid REFERENCES users(id) ON DELETE SET NULL,
  order_id uuid,
  subject text NOT NULL,
  status text NOT NULL DEFAULT 'open' CHECK (status IN ('open','pending','closed')),
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  FOREIGN KEY (tenant_id, customer_id) REFERENCES customers (tenant_id, id),
  FOREIGN KEY (tenant_id, order_id) REFERENCES customer_orders (tenant_id, id)
);
CREATE TABLE support_messages (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  thread_id uuid NOT NULL,
  sender_kind text NOT NULL CHECK (sender_kind IN ('customer','staff')),
  sender_user_id uuid,
  body text NOT NULL CHECK (length(body) BETWEEN 1 AND 4000),
  at timestamptz NOT NULL DEFAULT now(),
  FOREIGN KEY (tenant_id, thread_id) REFERENCES support_threads (tenant_id, id)
);

CREATE TABLE loyalty_ledger (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  customer_id uuid NOT NULL,
  points int NOT NULL CHECK (points <> 0),
  reason text NOT NULL,
  ref_type text,
  ref_id uuid,
  created_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  FOREIGN KEY (tenant_id, customer_id) REFERENCES customers (tenant_id, id)
);

CREATE TABLE automation_rules (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  name text NOT NULL,
  trigger_event text NOT NULL CHECK (trigger_event IN ('order_delivered','low_stock','new_customer')),
  action text NOT NULL CHECK (action IN ('award_points','notify_owner','add_tag')),
  config jsonb NOT NULL DEFAULT '{}',
  active boolean NOT NULL DEFAULT true,
  run_count int NOT NULL DEFAULT 0,
  last_run_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE expenses (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  category text NOT NULL,
  description text NOT NULL,
  payee text,
  amount numeric(14,2) NOT NULL CHECK (amount > 0),
  tax_amount numeric(14,2) NOT NULL DEFAULT 0 CHECK (tax_amount >= 0),
  expense_date date NOT NULL DEFAULT current_date,
  recorded_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  CHECK (tax_amount <= amount)
);
CREATE INDEX expenses_date_idx ON expenses (tenant_id, expense_date);

CREATE TABLE payables (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  supplier_id uuid NOT NULL REFERENCES supplier_profiles(id) ON DELETE RESTRICT,
  po_id uuid,
  description text,
  amount numeric(14,2) NOT NULL CHECK (amount >= 0),
  amount_paid numeric(14,2) NOT NULL DEFAULT 0 CHECK (amount_paid >= 0),
  due_date date,
  status text NOT NULL DEFAULT 'open' CHECK (status IN ('open','partial','paid','void')),
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  CHECK (amount_paid <= amount),
  FOREIGN KEY (tenant_id, po_id) REFERENCES purchase_orders (tenant_id, id),
  FOREIGN KEY (tenant_id, supplier_id) REFERENCES merchant_suppliers (tenant_id, supplier_id)
);
CREATE UNIQUE INDEX payables_po_uq ON payables (tenant_id, po_id) WHERE po_id IS NOT NULL;
CREATE TRIGGER payables_upd BEFORE UPDATE ON payables FOR EACH ROW EXECUTE FUNCTION set_updated_at();
CREATE TABLE payable_payments (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  payable_id uuid NOT NULL,
  supplier_id uuid NOT NULL REFERENCES supplier_profiles(id) ON DELETE RESTRICT,
  amount numeric(14,2) NOT NULL CHECK (amount > 0),
  method text NOT NULL DEFAULT 'bank_transfer',
  reference text,
  paid_at date NOT NULL DEFAULT current_date,
  recorded_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  FOREIGN KEY (tenant_id, payable_id) REFERENCES payables (tenant_id, id)
);

CREATE TABLE receivables (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  customer_id uuid NOT NULL,
  order_id uuid,
  description text,
  amount numeric(14,2) NOT NULL CHECK (amount >= 0),
  amount_paid numeric(14,2) NOT NULL DEFAULT 0 CHECK (amount_paid >= 0),
  due_date date,
  status text NOT NULL DEFAULT 'open' CHECK (status IN ('open','partial','paid','void')),
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id),
  CHECK (amount_paid <= amount),
  FOREIGN KEY (tenant_id, customer_id) REFERENCES customers (tenant_id, id),
  FOREIGN KEY (tenant_id, order_id) REFERENCES customer_orders (tenant_id, id)
);
CREATE TRIGGER receivables_upd BEFORE UPDATE ON receivables FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE income_entries (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  source text NOT NULL CHECK (source IN ('order','pos','manual')),
  ref_id uuid,
  description text NOT NULL,
  amount numeric(14,2) NOT NULL,
  tax_amount numeric(14,2) NOT NULL DEFAULT 0,
  entry_date date NOT NULL DEFAULT current_date,
  recorded_by uuid,
  created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX income_date_idx ON income_entries (tenant_id, entry_date);

CREATE TABLE bank_statement_lines (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL DEFAULT app_tenant() REFERENCES tenants(id) ON DELETE RESTRICT,
  bank_account text NOT NULL DEFAULT 'Main',
  txn_date date NOT NULL,
  description text NOT NULL,
  amount numeric(14,2) NOT NULL CHECK (amount <> 0),
  reference text,
  status text NOT NULL DEFAULT 'unmatched' CHECK (status IN ('unmatched','matched','ignored')),
  matched_type text CHECK (matched_type IN ('income','expense','payable_payment')),
  matched_id uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  CHECK ((status = 'matched') = (matched_id IS NOT NULL))
);
