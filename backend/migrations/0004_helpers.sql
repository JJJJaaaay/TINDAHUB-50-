-- Shared availability rule (NULL = not tracked or unknown, so treated as sellable) and public store info lookup.
CREATE FUNCTION variant_available(p_variant uuid) RETURNS bigint LANGUAGE sql STABLE AS $$
  SELECT CASE p.inventory_method
    WHEN 'merchant' THEN (SELECT coalesce(sum(i.on_hand - i.reserved), 0)::bigint FROM inventory i
                          JOIN warehouse_locations l ON l.id = i.location_id AND l.tenant_id = i.tenant_id
                          WHERE i.variant_id = v.id AND l.kind = 'storage')
    WHEN 'supplier' THEN (SELECT CASE WHEN count(*) = 0 THEN 0::bigint ELSE max(x.s)::bigint END FROM (
                            SELECT coalesce(l.supplier_stock, sp.stock_qty) AS s
                            FROM product_supplier_links l LEFT JOIN supplier_products sp ON sp.id = l.supplier_product_id
                            WHERE l.variant_id = v.id AND l.active ORDER BY l.is_preferred DESC, l.supplier_cost LIMIT 1) x)
    ELSE NULL END
  FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE v.id = p_variant
$$;

CREATE FUNCTION store_public_info(p_tenant uuid) RETURNS TABLE (name text, slug text) LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public AS $$
  SELECT s.name, t.slug FROM stores s JOIN tenants t ON t.id = s.tenant_id WHERE t.id = p_tenant
$$;
REVOKE ALL ON FUNCTION store_public_info(uuid) FROM PUBLIC;
DO $$ BEGIN
  IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'tindahub_app') THEN
    GRANT EXECUTE ON FUNCTION store_public_info(uuid), variant_available(uuid) TO tindahub_app;
  END IF;
END $$;
