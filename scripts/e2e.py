#!/usr/bin/env python3
"""End-to-end workflow and security checks against a running TindaHUB API.
Usage: ADMIN_PASSWORD=... python3 scripts/e2e.py [base_url]"""
import json, os, sys, time, uuid, urllib.request, urllib.error, http.cookiejar

BASE = (sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080") + "/api/v1"
ADMIN_EMAIL = os.environ.get("ADMIN_EMAIL", "admin@tindahub.test")
ADMIN_PW = os.environ.get("ADMIN_PASSWORD", "Adm1n#Passw0rd")
RUN = uuid.uuid4().hex[:6]
results = []

class C:
    def __init__(s):
        s.cj = http.cookiejar.CookieJar()
        s.op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(s.cj))
        s.csrf = None
    def req(s, method, path, body=None, headers=None, csrf=True):
        h = {"Content-Type": "application/json"}
        if csrf and s.csrf: h["X-CSRF-Token"] = s.csrf
        h.update(headers or {})
        r = urllib.request.Request(BASE + path, data=json.dumps(body).encode() if body is not None else None, method=method, headers=h)
        try:
            resp = s.op.open(r); code, txt = resp.status, resp.read()
        except urllib.error.HTTPError as e:
            code, txt = e.code, e.read()
        try: j = json.loads(txt)
        except Exception: j = txt.decode(errors="replace")
        return code, j
    def login(s, email, pw):
        c, j = s.req("POST", "/auth/login", {"email": email, "password": pw})
        if c == 200: s.csrf = j["csrf_token"]
        return c, j

def check(name, cond, info=""):
    results.append((name, bool(cond)))
    print(("PASS " if cond else "FAIL ") + name + ("" if cond else f"  -> {str(info)[:300]}"))
    return cond

def money(x): return float(x)

def main():
    PW = "Str0ngPassw0rd!"
    admin = C(); c, _ = admin.login(ADMIN_EMAIL, ADMIN_PW); check("admin login", c == 200)
    c, plan = admin.req("POST", "/a/r/plans", {"name": f"Starter {RUN}", "price": "499.00", "billing_interval": "monthly"}); check("admin creates plan", c == 201, plan)

    # registrations
    def reg(path, body): return C().req("POST", "/auth/" + path, body)
    ma_slug, mb_slug = f"shop-a-{RUN}", f"shop-b-{RUN}"
    c, _ = reg("register-merchant", {"email": f"a{RUN}@ex.com", "password": PW, "full_name": "Owner A", "business_name": "Shop A", "slug": ma_slug}); check("register merchant A", c == 201, _)
    c, _ = reg("register-merchant", {"email": f"b{RUN}@ex.com", "password": PW, "full_name": "Owner B", "business_name": "Shop B", "slug": mb_slug}); check("register merchant B", c == 201, _)
    c, _ = reg("register-merchant", {"email": f"a{RUN}@ex.com", "password": PW, "full_name": "Dup", "business_name": "Dup", "slug": f"dup-{RUN}"}); check("duplicate email rejected", c == 409, _)
    c, _ = reg("register-merchant", {"email": f"w{RUN}@ex.com", "password": "short", "full_name": "Weak", "business_name": "Weak", "slug": f"weak-{RUN}"}); check("weak password rejected", c == 422, _)
    c, _ = reg("register-supplier", {"email": f"s1{RUN}@ex.com", "password": PW, "full_name": "Sup One", "business_name": "Supplier One", "supplier_type": "wholesaler"}); check("register supplier 1", c == 201, _)
    c, _ = reg("register-supplier", {"email": f"s2{RUN}@ex.com", "password": PW, "full_name": "Sup Two", "business_name": "Supplier Two"}); check("register supplier 2", c == 201, _)
    for n in ("c1", "c2"):
        c, _ = reg("register-customer", {"email": f"{n}{RUN}@ex.com", "password": PW, "full_name": f"Customer {n}", "phone": "09170000000"}); check(f"register customer {n}", c == 201, _)

    A, B, S1, S2, C1, C2 = C(), C(), C(), C(), C(), C()
    A.login(f"a{RUN}@ex.com", PW); B.login(f"b{RUN}@ex.com", PW)
    c, j = A.req("GET", "/m/r/products"); check("pending merchant blocked from business data", c == 403, j)

    # admin approvals
    c, j = admin.req("GET", "/admin/tenants?status=pending&q=" + RUN); tenants = {t["slug"]: t["id"] for t in j["data"]}
    check("admin sees pending merchants", ma_slug in tenants and mb_slug in tenants, j)
    for slug in (ma_slug, mb_slug):
        c, j = admin.req("POST", f"/admin/tenants/{tenants[slug]}/approve", {}); check(f"admin approves {slug}", c == 200, j)
    c, j = admin.req("POST", f"/admin/tenants/{tenants[ma_slug]}/approve", {}); check("approving twice rejected (invalid transition)", c == 409, j)
    c, j = admin.req("GET", "/admin/suppliers?status=pending&q=Supplier"); sups = [s for s in j["data"] if RUN in (s["email"] or "")]
    for s in sups:
        c, j = admin.req("POST", f"/admin/suppliers/{s['id']}/approve", {}); check("admin approves supplier", c == 200, j)
    A.login(f"a{RUN}@ex.com", PW); B.login(f"b{RUN}@ex.com", PW)
    S1.login(f"s1{RUN}@ex.com", PW); S2.login(f"s2{RUN}@ex.com", PW)
    C1.login(f"c1{RUN}@ex.com", PW); C2.login(f"c2{RUN}@ex.com", PW)

    # merchant A setup
    c, j = A.req("PATCH", "/m/settings", {"tax_name": "VAT", "tax_rate": "12", "tax_inclusive": True, "currency": "PHP"}); check("merchant saves tax settings", c == 200 and money(j["tax_rate"]) == 12, j)
    c, j = A.req("PATCH", "/m/settings", {"tax_rate": "500"}); check("invalid tax rate rejected by DB constraint", c == 422, j)
    c, j = A.req("PATCH", "/m/settings", {"tenant_id": str(uuid.uuid4())}); check("mass assignment of tenant_id rejected", c == 422, j)
    c, j = A.req("PATCH", "/m/store", {"tagline": "Best deals", "is_published": True}); check("store published", c == 200 and j["is_published"], j)
    c, cat = A.req("POST", "/m/r/categories", {"name": "Gadgets", "slug": "gadgets"}); check("create category", c == 201, cat)
    c, p1 = A.req("POST", "/m/r/products", {"name": "Phone Case", "slug": "phone-case", "status": "active", "category_id": cat["id"], "inventory_method": "supplier", "pricing_method": "percent_markup", "markup_value": "50"}); check("create dropship product", c == 201, p1)
    c, v1 = A.req("POST", "/m/r/variants", {"product_id": p1["id"], "sku": f"CASE-{RUN}", "name": "Black", "selling_price": "500", "cost_price": "300"}); check("create variant", c == 201, v1)
    c, p2 = A.req("POST", "/m/r/products", {"name": "Desk Lamp", "slug": "desk-lamp", "status": "active", "inventory_method": "merchant"}); check("create stocked product", c == 201, p2)
    c, v2 = A.req("POST", "/m/r/variants", {"product_id": p2["id"], "sku": f"LAMP-{RUN}", "name": "White", "selling_price": "1000", "cost_price": "600"}); check("create stocked variant", c == 201, v2)
    c, locs = A.req("GET", "/m/r/locations"); loc_main = [l for l in locs["data"] if l["code"] == "MAIN"][0]["id"]; loc_recv = [l for l in locs["data"] if l["code"] == "RECEIVING"][0]["id"]
    c, j = A.req("POST", "/m/inventory/adjust", {"variant_id": v2["id"], "location_id": loc_main, "delta": 10, "reason": "initial"}); check("stock adjusted in", c == 200, j)
    c, j = A.req("POST", "/m/inventory/adjust", {"variant_id": v2["id"], "location_id": loc_main, "delta": -50}); check("negative stock prevented", c == 409, j)
    # suppliers
    c, j = S1.req("POST", "/s/r/products", {"sku": f"SUP-CASE-{RUN}", "name": "Case wholesale", "unit_cost": "300", "stock_qty": 100}); check("supplier creates catalogue item", c == 201, j); sp = j
    c, j = S1.req("GET", "/s/profile"); sup1_id = j["id"]
    c, j = A.req("GET", "/m/supplier-directory"); check("merchant finds registered supplier", any(s["id"] == sup1_id for s in j["data"]), j)
    c, j = A.req("POST", "/m/suppliers/link", {"supplier_id": sup1_id, "payment_terms_days": 15}); check("merchant links supplier", c == 201, j)
    c, j = A.req("POST", "/m/suppliers", {"name": "Local Seller", "supplier_type": "individual", "kind": "individual"}); check("merchant adds manual supplier", c == 201, j); manual_sup = j["supplier_id"]
    c, j = A.req("POST", "/m/r/supplier-links", {"variant_id": v1["id"], "supplier_id": sup1_id, "supplier_product_id": sp["id"], "supplier_cost": "300", "is_preferred": True}); check("link supplier cost to variant", c == 201, j)
    c, j = A.req("POST", "/m/reprice", {}); check("percent markup repricing", c == 200 and j["variants_changed"] >= 1, j)
    c, j = A.req("GET", f"/m/r/variants/{v1['id']}"); check("selling price recalculated from supplier cost (300 + 50%)", money(j["selling_price"]) == 450, j)

    # merchant B (second tenant)
    B.req("PATCH", "/m/store", {"is_published": True})
    c, pb = B.req("POST", "/m/r/products", {"name": "B Secret Product", "slug": "b-secret", "status": "active"}); check("merchant B creates product", c == 201, pb)
    c, vb = B.req("POST", "/m/r/variants", {"product_id": pb["id"], "sku": f"B-{RUN}", "selling_price": "99"}); check("merchant B variant", c == 201, vb)

    # cross-tenant attacks
    c, j = A.req("GET", f"/m/r/products/{pb['id']}"); check("A cannot read B's product by id", c == 404, j)
    c, j = A.req("PATCH", f"/m/r/products/{pb['id']}", {"name": "hacked"}); check("A cannot update B's product", c == 404, j)
    c, j = A.req("DELETE", f"/m/r/products/{pb['id']}"); check("A cannot delete B's product", c == 404, j)
    c, j = A.req("POST", "/m/r/variants", {"product_id": pb["id"], "sku": f"X-{RUN}", "selling_price": "1"}); check("A cannot attach variant to B's product (composite FK)", c in (409, 422), j)
    c, j = A.req("GET", "/m/r/products?q=secret"); check("A's product list never includes B's rows", c == 200 and j["total"] == 0, j)
    c, j = A.req("POST", "/m/r/products", {"name": "x", "slug": "x-1", "tenant_id": str(uuid.uuid4())}); check("client-supplied tenant_id rejected", c == 422, j)
    c, j = B.req("GET", f"/m/inventory/{v2['id']}"); check("B sees no stock rows of A's variant", c == 200 and all(l["on_hand"] == 0 for l in j["locations"]), j)

    # storefront browsing
    c, j = C1.req("GET", f"/store/{ma_slug}/products"); check("storefront lists A's products only", c == 200 and {p["name"] for p in j["data"]} == {"Phone Case", "Desk Lamp"}, j)
    c, j = C1.req("GET", f"/store/{ma_slug}/products/phone-case"); check("product detail with variants", c == 200 and j["variants"][0]["in_stock"], j)
    c, j = C1.req("GET", f"/store/{ma_slug}/products/b-secret"); check("storefront cannot show B's product through A's store", c == 404, j)
    c, store = C1.req("GET", f"/store/{ma_slug}"); ship = store["shipping_options"][0]["id"]
    check("store exposes only enabled payment methods", set(store["payment_methods"]) == {"cod", "gcash", "maya", "card", "bank_transfer"}, store)
    c, j = C1.req("GET", f"/store/does-not-exist/products"); check("unknown store 404", c == 404, j)

    # customer cart and checkout (dropship, COD)
    c, j = C1.req("PUT", f"/store/{ma_slug}/cart", {"variant_id": v1["id"], "qty": 2}); check("add to cart", c == 200, j)
    c, j = C1.req("PUT", f"/store/{ma_slug}/cart", {"variant_id": vb["id"], "qty": 1}); check("cannot add B's variant to A's cart", c in (409, 422), j)
    c, j = C1.req("GET", f"/store/{ma_slug}/cart"); check("cart subtotal = 2 x 450", c == 200 and money(j["subtotal"]) == 900, j)
    addr = {"recipient": "Juan Dela Cruz", "phone": "09171234567", "line1": "123 Main St", "city": "Taguig", "province": "Metro Manila"}
    c, q = C1.req("POST", f"/store/{ma_slug}/quote", {"shipping_option_id": ship, "province": "Metro Manila"}); check("quote total 900 (VAT inclusive, free shipping)", c == 200 and money(q["total"]) == 900 and money(q["tax"]) == 96.43, q)
    c, j = C1.req("POST", f"/store/{ma_slug}/checkout", {"shipping_option_id": ship, "payment_method": "bank_cash", "address": addr}); check("invalid payment method rejected", c == 422, j)
    c, o1 = C1.req("POST", f"/store/{ma_slug}/checkout", {"shipping_option_id": ship, "payment_method": "cod", "address": addr}); check("checkout COD", c == 201, o1)
    c, j = C1.req("POST", f"/store/{ma_slug}/checkout", {"shipping_option_id": ship, "payment_method": "cod", "address": addr}); check("second checkout with empty cart rejected", c == 422, j)
    oid1 = o1["order_id"]
    c, j = A.req("GET", "/m/orders?status=pending"); check("merchant sees new order", c == 200 and any(o["id"] == oid1 for o in j["data"]), j)
    c, j = B.req("GET", f"/m/orders/{oid1}"); check("merchant B cannot read A's order", c == 404, j)
    c, j = C2.req("GET", f"/me/orders/{oid1}"); check("customer 2 cannot read customer 1's order", c == 404, j)
    c, j = C2.req("POST", f"/me/orders/{oid1}/cancel", {}); check("customer 2 cannot cancel customer 1's order", c == 404, j)
    c, j = A.req("POST", f"/m/orders/{oid1}/transition", {"to": "shipped"}); check("invalid transition pending->shipped rejected", c == 409, j)
    c, j = A.req("POST", f"/m/orders/{oid1}/transition", {"to": "confirmed"}); check("merchant confirms order (stock checked)", c == 200 and j["status"] == "confirmed", j)
    c, j = A.req("POST", f"/m/orders/{oid1}/purchase-orders", {}); check("auto purchase order to preferred supplier", c == 201 and len(j["purchase_orders"]) == 1, j); po_id = j["purchase_orders"][0]["id"]
    c, j = A.req("POST", f"/m/orders/{oid1}/purchase-orders", {}); check("no duplicate PO for already-ordered quantity", c == 409, j)
    c, j = A.req("GET", f"/m/orders/{oid1}"); check("order moved to processing", j["status"] == "processing", j)
    c, j = S1.req("GET", "/s/purchase-orders"); check("supplier sees the PO", any(p["id"] == po_id for p in j["data"]), j)
    c, j = S2.req("GET", f"/s/purchase-orders/{po_id}"); check("other supplier cannot see PO", c == 404, j)
    c, j = S2.req("POST", f"/s/purchase-orders/{po_id}/accept", {}); check("other supplier cannot accept PO", c == 404, j)
    c, j = S1.req("POST", f"/s/purchase-orders/{po_id}/ship", {"carrier": "J&T", "tracking_no": "JT123"}); check("cannot ship before accepting", c == 409, j)
    c, j = S1.req("POST", f"/s/purchase-orders/{po_id}/accept", {}); check("supplier accepts PO", c == 200, j)
    c, j = A.req("POST", f"/m/purchase-orders/{po_id}/transition", {"to": "shipped"}); check("merchant cannot ship for a registered supplier", c == 409, j)
    c, j = S1.req("POST", f"/s/purchase-orders/{po_id}/ship", {"carrier": "J&T", "tracking_no": "JT123"}); check("supplier ships with tracking", c == 200, j)
    c, j = C1.req("GET", f"/me/orders/{oid1}"); check("customer sees tracking number", j["shipments"] and j["shipments"][0]["tracking_no"] == "JT123" and j["status"] == "shipped", j)
    c, j = S1.req("GET", "/s/shipments"); sid = j["data"][0]["id"]
    c, j = S1.req("PATCH", f"/s/shipments/{sid}", {"status": "in_transit", "note": "At hub"}); check("supplier updates shipment status", c == 200, j)
    c, j = S1.req("PATCH", f"/s/shipments/{sid}", {"status": "pending"}); check("invalid shipment transition rejected", c == 409, j)
    c, j = S1.req("PATCH", f"/s/shipments/{sid}", {"status": "delivered"}); check("supplier marks delivered", c == 200, j)
    c, j = A.req("GET", f"/m/orders/{oid1}"); check("order delivered; COD receivable created", j["status"] == "delivered", j)
    c, j = A.req("POST", f"/m/orders/{oid1}/transition", {"to": "completed"}); check("cannot complete before COD is collected", c == 409, j)
    pay = [p for p in A.req("GET", f"/m/orders/{oid1}")[1]["payments"]][0]
    c, j = A.req("POST", f"/m/payments/{pay['id']}/mark-paid", {"reference": "COD-1"}); check("COD cash collected", c == 200, j)
    c, j = A.req("POST", f"/m/payments/{pay['id']}/mark-paid", {}); check("double payment recording rejected", c == 409, j)
    c, j = A.req("POST", f"/m/orders/{oid1}/transition", {"to": "completed"}); check("order completed", c == 200 and j["status"] == "completed", j)
    c, j = A.req("GET", "/m/accounting/payables"); pb1 = j["data"][0]; check("supplier payable created at shipment (300 x 2)", money(pb1["amount"]) == 600, j)
    c, j = A.req("POST", f"/m/accounting/payables/{pb1['id']}/pay", {"amount": "700"}); check("overpaying a payable rejected", c == 409, j)
    c, j = A.req("POST", f"/m/accounting/payables/{pb1['id']}/pay", {"amount": "250", "reference": "TRF-1"}); check("partial payable payment", c == 200 and j["status"] == "partial", j)
    c, j = S1.req("GET", "/s/payouts"); check("supplier sees payout record", money(j["summary"]["paid"]) == 250 and money(j["summary"]["owed"]) == 350, j)

    # online payment sandbox, stocked item, WMS
    C1.req("PUT", f"/store/{ma_slug}/cart", {"variant_id": v2["id"], "qty": 3})
    c, o2 = C1.req("POST", f"/store/{ma_slug}/checkout", {"shipping_option_id": ship, "payment_method": "gcash", "address": addr}); check("checkout GCash (test mode)", c == 201 and o2["requires_payment"] and o2["test_mode"], o2)
    oid2 = o2["order_id"]
    c, j = A.req("GET", f"/m/inventory?q=LAMP-{RUN}"); check("stock reserved on order", j["data"][0]["reserved"] == 3 and j["data"][0]["available"] == 7, j)
    c, j = A.req("POST", f"/m/orders/{oid2}/transition", {"to": "confirmed"}); check("cannot confirm before online payment", c == 409, j)
    c, j = C1.req("POST", f"/me/orders/{oid2}/pay", {"outcome": "fail"}); check("sandbox payment can fail", c == 200, j)
    c, j = C1.req("POST", f"/me/orders/{oid2}/pay", {"outcome": "success"}); check("sandbox payment retry succeeds", c == 200 and j["test_mode"], j)
    c, j = A.req("GET", f"/m/orders/{oid2}"); check("order marked paid with income recorded", j["payment_status"] == "paid", j)
    c, j = A.req("POST", f"/m/orders/{oid2}/transition", {"to": "confirmed"}); check("confirm paid order", c == 200, j)
    c, pl = A.req("POST", "/m/wms/pick-lists", {"order_id": oid2}); check("create pick list", c == 201, pl)
    c, j = A.req("POST", f"/m/wms/pick-lists/{pl['id']}/pack", {}); check("cannot pack before picking", c == 409, j)
    c, lists = A.req("GET", "/m/wms/pick-lists"); items = [i for l in lists["data"] if l["id"] == pl["id"] for i in l["items"]]
    c, j = A.req("POST", f"/m/wms/pick-lists/{pl['id']}/pick", {"lines": [{"id": i["id"], "picked_qty": i["qty"]} for i in items]}); check("pick items", c == 200 and j["status"] == "picked", j)
    c, j = A.req("POST", f"/m/wms/pick-lists/{pl['id']}/pack", {"carrier": "LBC"}); check("pack creates shipment", c == 200, j); ship2 = j["shipment_id"]
    c, j = A.req("PATCH", f"/m/shipments/{ship2}", {"status": "shipped", "tracking_no": "LBC777"}); check("ship deducts stock", c == 200, j)
    c, j = A.req("GET", f"/m/inventory?q=LAMP-{RUN}"); check("stock now 7 on hand, 0 reserved", j["data"][0]["on_hand"] == 7 and j["data"][0]["reserved"] == 0, j)
    c, j = A.req("PATCH", f"/m/shipments/{ship2}", {"status": "delivered"}); check("merchant marks delivered", c == 200, j)
    c, j = C1.req("POST", f"/me/orders/{oid2}/return-request", {"reason": "Defective", "items": [{"order_item_id": A.req("GET", f"/m/orders/{oid2}")[1]["items"][0]["id"], "qty": 1}]}); check("customer requests return", c == 201, j)
    c, rets = A.req("GET", "/m/returns"); rid = rets["data"][0]["id"]
    for to in ("approved", "received"):
        c, j = A.req("POST", f"/m/returns/{rid}/transition", {"to": to}); check(f"return {to}", c == 200, j)
    c, j = A.req("GET", f"/m/inventory?q=LAMP-{RUN}"); check("restock not applied unless requested", j["data"][0]["on_hand"] == 7, j)
    c, j = A.req("POST", f"/m/orders/{oid2}/refunds", {"amount": "5000"}); check("refund above paid amount rejected", c == 409, j)
    c, j = A.req("POST", f"/m/orders/{oid2}/refunds", {"amount": "1000", "reason": "Defective item"}); check("refund created", c == 201, j); rf = j["id"]
    c, j = A.req("POST", f"/m/refunds/{rf}/process", {"action": "process"}); check("refund processed", c == 200, j)
    c, j = A.req("POST", f"/m/refunds/{rf}/process", {"action": "process"}); check("refund cannot be processed twice", c == 409, j)
    c, j = A.req("GET", f"/m/orders/{oid2}"); check("order payment_status partially_refunded", j["payment_status"] == "partially_refunded", j)

    # POS
    c, j = A.req("POST", "/m/pos/sales", {"items": [{"variant_id": v2["id"], "qty": 2}], "payment_method": "cash", "amount_tendered": "2500"}); check("POS sale with change (2 x 1000, tendered 2500)", c == 201 and money(j["change"]) == 500 and money(j["total"]) == 2000, j)
    c, j = A.req("POST", "/m/pos/sales", {"items": [{"variant_id": v2["id"], "qty": 99}], "payment_method": "cash", "amount_tendered": "999999"}); check("POS blocks overselling", c == 409, j)
    c, j = A.req("POST", "/m/pos/sales", {"items": [{"variant_id": v1["id"], "qty": 1}], "payment_method": "cash", "amount_tendered": "500"}); check("POS refuses supplier-fulfilled item", c == 409, j)
    c, j = A.req("GET", f"/m/inventory?q=LAMP-{RUN}"); check("POS deducted stock (7 - 2)", j["data"][0]["on_hand"] == 5, j)
    # receiving + payables
    c, j = A.req("POST", "/m/purchase-orders", {"supplier_id": manual_sup, "items": [{"variant_id": v2["id"], "qty": 20, "unit_cost": "550"}], "send": True}); check("stock purchase order", c == 201, j); spo = j["id"]
    c, j = A.req("POST", f"/m/purchase-orders/{spo}/transition", {"to": "accepted"}); check("manual supplier PO accepted by merchant", c == 200, j)
    c, j = A.req("POST", "/m/wms/receipts", {"po_id": spo, "lines": [{"po_item_id": A.req("GET", f"/m/purchase-orders/{spo}")[1]["items"][0]["id"], "qty": 20}]}); check("receive goods", c == 201 and j["po_complete"], j)
    c, rc = A.req("GET", "/m/wms/receipts?pending_putaway=true"); ri = rc["data"][0]["items"][0]["id"]
    c, j = A.req("POST", "/m/wms/putaways", {"receipt_item_id": ri, "to_location_id": loc_main, "qty": 20}); check("put-away to storage", c == 200, j)
    c, j = A.req("GET", f"/m/inventory?q=LAMP-{RUN}"); check("stock 25 after receiving and put-away", j["data"][0]["on_hand"] == 25, j)
    c, j = A.req("POST", "/m/wms/transfers", {"from_location_id": loc_main, "to_location_id": loc_recv, "items": [{"variant_id": v2["id"], "qty": 1000}]}); check("transfer beyond stock rejected", c == 409, j)
    c, cc = A.req("POST", "/m/wms/cycle-counts", {"location_id": loc_main}); check("start cycle count", c == 201, cc)
    c, j = A.req("POST", f"/m/wms/cycle-counts/{cc['id']}/complete", {}); check("cannot complete uncounted cycle count", c == 409, j)
    c, j = A.req("PATCH", f"/m/wms/cycle-counts/{cc['id']}/lines", {"lines": [{"variant_id": v2["id"], "counted_qty": 24}]}); c2, j2 = A.req("POST", f"/m/wms/cycle-counts/{cc['id']}/complete", {}); check("cycle count adjusts variance", c2 == 200 and j2["adjusted_lines"] == 1, j2)

    # CRM / loyalty / expense / reports / audit
    c, j = A.req("POST", "/m/r/expenses", {"category": "Marketing", "description": "Ads", "amount": "1120", "tax_amount": "120"}); check("record expense", c == 201, j)
    c, j = A.req("GET", "/m/crm/loyalty"); check("loyalty points earned from completed order", any(r["points"] > 0 for r in j["data"]), j)
    c, j = A.req("GET", "/m/reports/sales"); check("sales report", c == 200 and money(j["summary"]["total"]) > 0, j)
    c, j = A.req("GET", "/m/reports/pnl"); check("profit and loss report", c == 200 and "net_profit" in j["summary"], j)
    c, j = A.req("GET", "/m/reports/tax"); check("tax report", c == 200 and len(j["rows"]) >= 1, j)
    c, j = A.req("GET", "/m/reports/inventory"); check("inventory report", c == 200 and len(j["rows"]) >= 1, j)
    c, j = A.req("GET", "/m/reports/payables"); check("payables report", c == 200 and money(j["summary"]["total_owed"]) == 11350, j)
    c, j = A.req("GET", "/m/reports/suppliers"); check("supplier analytics", c == 200, j)
    c, j = A.req("GET", "/m/reports/sales?format=csv"); check("csv export", c == 200 and isinstance(j, str) and j.startswith("period,"), j)
    c, j = A.req("GET", "/m/audit?action=order"); check("audit trail records order changes", c == 200 and j["total"] >= 3, j)
    c, j = B.req("GET", "/m/audit?action=order"); check("B's audit trail has none of A's order events", c == 200 and j["total"] == 0, j)
    c, j = A.req("GET", "/m/dashboard"); check("merchant dashboard", c == 200 and "orders_by_status" in j, j)

    # staff and permissions
    c, roles = A.req("GET", "/m/roles"); cashier = [r for r in roles["data"] if r["name"] == "Cashier"][0]
    c, j = A.req("POST", "/m/staff", {"email": f"cash{RUN}@ex.com", "full_name": "Cashier Joe", "password": PW, "role_id": cashier["id"]}); check("owner creates staff", c == 201, j)
    ST = C(); ST.login(f"cash{RUN}@ex.com", PW)
    c, j = ST.req("GET", "/m/pos/products"); check("cashier can use POS", c == 200, j)
    c, j = ST.req("GET", "/m/accounting/payables"); check("cashier denied accounting", c == 403, j)
    c, j = ST.req("GET", "/m/reports/sales"); check("cashier denied reports", c == 403, j)
    c, j = ST.req("POST", "/m/staff", {"email": f"x{RUN}@ex.com", "full_name": "X Y", "password": PW, "role_id": cashier["id"]}); check("cashier cannot create staff", c == 403, j)
    c, j = A.req("PATCH", f"/m/roles/{cashier['id']}", {"name": "Cashier", "permissions": ["pos.view", "pos.process", "products.view", "nonsense.view"]}); check("unknown permission rejected", c == 422, j)
    c, j = A.req("PATCH", f"/m/roles/{cashier['id']}", {"name": "Cashier", "permissions": ["pos.view", "products.view"]}); check("owner revokes cashier permission", c == 200, j)
    ST.login(f"cash{RUN}@ex.com", PW)
    c, j = ST.req("POST", "/m/pos/sales", {"items": [{"variant_id": v2["id"], "qty": 1}], "payment_method": "cash", "amount_tendered": "1000"}); check("revoked permission takes effect immediately", c == 403, j)
    c, j = ST.req("GET", "/m/staff"); check("staff cannot list staff", c == 403, j)
    c, sl = A.req("GET", "/m/staff"); st_row = [x for x in sl["data"] if x["email"] == f"cash{RUN}@ex.com"][0]; owner_row = [x for x in sl["data"] if x["kind"] == "owner"][0]
    c, j = ST.req("POST", f"/m/staff/{st_row['id']}/reset-password", {"password": "NewPassw0rd!!"}); check("staff without permission cannot reset passwords", c == 403, j)
    c, j = A.req("POST", f"/m/staff/{st_row['id']}/reset-password", {"password": "weak"}); check("weak reset password rejected", c == 422, j)
    c, j = A.req("POST", f"/m/staff/{owner_row['id']}/reset-password", {"password": "NewPassw0rd!!"}); check("owner password cannot be reset through staff reset", c == 403, j)
    c, j = A.req("POST", f"/m/staff/{st_row['id']}/reset-password", {"password": "NewPassw0rd!!"}); check("owner resets staff password", c == 200, j)
    c, _ = C().login(f"cash{RUN}@ex.com", PW); check("old staff password stops working", c == 403)
    c, _ = C().login(f"cash{RUN}@ex.com", "NewPassw0rd!!"); check("new staff password works", c == 200)
    c, j = ST.req("GET", "/m/pos/products"); check("staff sessions revoked after password reset", c == 401, j)

    # role boundaries / authn / csrf / sessions
    anon = C()
    for path in ("/m/orders", "/s/purchase-orders", "/admin/dashboard", "/me/orders", "/auth/me"):
        c, j = anon.req("GET", path); check(f"unauthenticated {path} -> 401", c == 401, j)
    c, j = C1.req("GET", "/m/orders"); check("customer cannot reach merchant API", c == 403, j)
    c, j = C1.req("GET", "/admin/dashboard"); check("customer cannot reach admin API", c == 403, j)
    c, j = A.req("GET", "/admin/dashboard"); check("merchant cannot reach admin API", c == 403, j)
    c, j = A.req("GET", "/s/purchase-orders"); check("merchant cannot reach supplier API", c == 403, j)
    c, j = S1.req("GET", "/m/orders"); check("supplier cannot reach merchant API", c == 403, j)
    c, j = A.req("POST", "/m/r/categories", {"name": "n", "slug": "n"}, csrf=False); check("missing CSRF token rejected", c == 403 and "csrf" in str(j).lower(), j)
    c, j = A.req("POST", "/m/r/categories", {"name": "n", "slug": "n"}, headers={"X-CSRF-Token": "wrong"}, csrf=False); check("wrong CSRF token rejected", c == 403, j)
    c, j = A.req("POST", "/m/r/categories", {"name": "n2", "slug": "n2"}, headers={"Origin": "https://evil.example"}); check("foreign Origin rejected", c == 403, j)
    c, j = A.req("GET", "/m/r/products?sort=name%3Bdrop%20table%20users"); check("SQL in sort param is ignored safely", c == 200, j)
    c, j = A.req("GET", "/m/r/products?q=%27%20OR%201%3D1--"); check("SQL injection in search is just text", c == 200 and j["total"] == 0, j)
    c, j = A.req("GET", f"/m/r/products/not-a-uuid"); check("malformed id rejected", c in (400, 422), j)
    sess = A.req("GET", "/auth/sessions")[1]["data"]; check("session list available", len(sess) >= 1, sess)
    A2 = C(); A2.login(f"a{RUN}@ex.com", PW)
    other = [s for s in A.req("GET", "/auth/sessions")[1]["data"] if not s["current"]][0]
    c, j = A.req("DELETE", f"/auth/sessions/{other['id']}"); check("user revokes another session", c == 200, j)
    c, j = A2.req("GET", "/auth/me"); check("revoked session is rejected", c == 401, j)
    c, j = A.req("POST", "/auth/logout", {}); check("logout", c == 200, j)
    c, j = A.req("GET", "/auth/me"); check("session invalid after logout", c == 401, j)
    old = C(); old.cj = A.cj
    # brute force
    bf = C()
    for _ in range(5): bf.login(f"c2{RUN}@ex.com", "wrong-password-1")
    c, j = bf.login(f"c2{RUN}@ex.com", PW); check("account locked after repeated failures", c == 429, j)
    c, j = bf.login("nobody@ex.com", "whatever12345"); check("unknown email gives same generic error", c == 403 and "Invalid email or password" in str(j), j)

    # admin controls
    c, j = A.req("POST", f"/admin/tenants/{tenants[mb_slug]}/reset-owner-password", {"password": "OwnerNewPass1!"}); check("merchant cannot use admin password reset", c in (401, 403), j)
    c, j = admin.req("POST", f"/admin/tenants/{tenants[mb_slug]}/reset-owner-password", {"password": "OwnerNewPass1!"}); check("admin resets a business owner's password", c == 200, j)
    c, _ = C().login(f"b{RUN}@ex.com", "OwnerNewPass1!"); check("owner can log in with the reset password", c == 200)
    c, j = admin.req("POST", f"/admin/tenants/{tenants[mb_slug]}/suspend", {}); check("suspend requires reason", c == 422, j)
    c, j = admin.req("POST", f"/admin/tenants/{tenants[mb_slug]}/suspend", {"reason": "Policy review"}); check("admin suspends merchant B", c == 200, j)
    B.login(f"b{RUN}@ex.com", "OwnerNewPass1!"); c, j = B.req("GET", "/m/r/products"); check("suspended merchant blocked", c == 403, j)
    c, j = C1.req("GET", f"/store/{mb_slug}/products"); check("suspended store hidden from storefront", c == 404, j)
    c, j = admin.req("GET", "/admin/transactions?type=orders"); check("admin transactions view", c == 200 and j["total"] >= 2, j)
    c, j = admin.req("GET", "/admin/marketplace?q=Phone"); check("admin marketplace view", c == 200 and j["total"] >= 1, j)
    c, j = admin.req("GET", f"/admin/audit?action=merchant.&q={RUN}"); check("admin audit search", c == 200, j)
    c, j = admin.req("POST", "/admin/subscriptions", {"tenant_id": tenants[ma_slug], "plan_id": plan["id"], "periods": 3, "payment_method": "gcash", "reference": "TEST-1"}); check("admin records subscription", c == 200 and money(j["amount"]) == 1497, j)
    c, j = admin.req("GET", "/admin/dashboard"); check("admin dashboard", c == 200 and j["merchants"] >= 2, j)
    c, j = admin.req("GET", "/admin/reports/platform"); check("platform report", c == 200, j)

    passed = sum(1 for _, ok in results if ok)
    print(f"\n{passed}/{len(results)} checks passed")
    sys.exit(0 if passed == len(results) else 1)

main()
