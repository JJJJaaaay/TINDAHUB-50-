#!/usr/bin/env python3
"""Drives the real UI in headless Firefox at desktop and phone sizes, takes screenshots, and checks that pages render without error text.
Needs: selenium, firefox, geckodriver, a running API serving the built frontend, and an admin account without MFA.
  SHOTS=/tmp/shots ADMIN_PASSWORD=... python3 scripts/browser_qa.py"""
import os, sys, time, json, uuid, re
sys.argv = [sys.argv[0]]
exec(open(os.path.join(os.path.dirname(__file__), "e2e.py")).read().split("def main():")[0])
from selenium import webdriver
from selenium.webdriver.common.by import By
from selenium.webdriver.firefox.options import Options
from selenium.webdriver.firefox.service import Service
from selenium.webdriver.support.ui import WebDriverWait
from selenium.common.exceptions import TimeoutException

SHOTS = os.environ.get("SHOTS", "/tmp/shots"); os.makedirs(SHOTS, exist_ok=True)
ORIGIN = "http://127.0.0.1:8080"
PW = "Str0ngPassw0rd!"
BAD = ["Request failed", "Something went wrong", "Unexpected Application Error", "Cannot read", "undefined is not", "[object Object]", "NaN"]

# ---- seed data through the API
admin = C(); admin.login(ADMIN_EMAIL, ADMIN_PW)
slug = f"qa-{RUN}"
for path, body in [("register-merchant", {"email": f"m{RUN}@qa.test", "password": PW, "full_name": "Maria Santos", "business_name": f"QA Gadgets {RUN}", "slug": slug}),
                   ("register-supplier", {"email": f"s{RUN}@qa.test", "password": PW, "full_name": "Sam Supplier", "business_name": f"Mega Wholesale {RUN}", "supplier_type": "wholesaler"}),
                   ("register-customer", {"email": f"c{RUN}@qa.test", "password": PW, "full_name": "Juan Dela Cruz", "phone": "09171234567"})]:
    C().req("POST", "/auth/" + path, body)
tid = [t["id"] for t in admin.req("GET", f"/admin/tenants?q={slug}")[1]["data"]][0]; admin.req("POST", f"/admin/tenants/{tid}/approve", {})
sid = [s["id"] for s in admin.req("GET", "/admin/suppliers?status=pending")[1]["data"] if RUN in (s["email"] or "")][0]; admin.req("POST", f"/admin/suppliers/{sid}/approve", {})
M = C(); M.login(f"m{RUN}@qa.test", PW); S = C(); S.login(f"s{RUN}@qa.test", PW)
M.req("PATCH", "/m/store", {"is_published": True, "tagline": "Gadgets that just work", "description": "QA demo store", "policies": "7-day returns on unused items."})
M.req("PATCH", "/m/settings", {"tax_name": "VAT", "tax_rate": "12", "tax_inclusive": True})
cat = M.req("POST", "/m/r/categories", {"name": "Phone accessories", "slug": "phone-accessories"})[1]
prods = []
for i, (n, price, cost) in enumerate([("Phone Case", 450, 300), ("Fast Charger", 899, 600), ("Screen Protector", 199, 90), ("Bluetooth Earbuds", 1499, 1000)]):
    p = M.req("POST", "/m/r/products", {"name": n, "slug": n.lower().replace(" ", "-"), "status": "active", "category_id": cat["id"], "description": f"{n} for everyday use.", "is_featured": i < 2, "attributes": {"warranty": "6 months"}})[1]
    v = M.req("POST", "/m/r/variants", {"product_id": p["id"], "sku": f"{n[:3].upper()}-{RUN}", "name": "Black", "selling_price": str(price), "cost_price": str(cost)})[1]
    prods.append((p, v))
sup_id = S.req("GET", "/s/profile")[1]["id"]; M.req("POST", "/m/suppliers/link", {"supplier_id": sup_id})
sp = S.req("POST", "/s/r/products", {"sku": "W-1", "name": "Case wholesale", "unit_cost": "300", "stock_qty": 50})[1]
M.req("POST", "/m/r/supplier-links", {"variant_id": prods[0][1]["id"], "supplier_id": sup_id, "supplier_product_id": sp["id"], "supplier_cost": "300", "is_preferred": True})
M.req("POST", "/m/r/discounts", {"code": "WELCOME10", "name": "Welcome", "kind": "percent", "value": "10"})
locs = M.req("GET", "/m/r/locations")[1]["data"]; main = [l for l in locs if l["code"] == "MAIN"][0]["id"]
M.req("PATCH", f"/m/r/products/{prods[1][0]['id']}", {"inventory_method": "merchant"}); M.req("POST", "/m/inventory/adjust", {"variant_id": prods[1][1]["id"], "location_id": main, "delta": 25})
print("seeded", slug)

# ---- browser
def driver(w, h, scale=None):
    o = Options(); o.add_argument("-headless"); o.add_argument(f"--width={w}"); o.add_argument(f"--height={h}")
    if scale: o.set_preference("layout.css.devPixelsPerPx", str(scale))
    o.binary_location = "/home/claude/tools/mamba/envs/dev/bin/firefox"
    d = webdriver.Firefox(options=o, service=Service("/home/claude/tools/mamba/envs/dev/bin/geckodriver")); d.set_window_size(w, h); d.implicitly_wait(0); return d

def wait_idle(d, t=12):
    end = time.time() + t
    while time.time() < end:
        busy = d.execute_script("return [...document.querySelectorAll('[role=status]')].some(e => /Loading/.test(e.textContent))")
        if not busy and d.execute_script("return document.readyState") == "complete": time.sleep(0.4); return
        time.sleep(0.2)

def body(d): return d.find_element(By.TAG_NAME, "body").text
def go(d, path): d.get(ORIGIN + path); wait_idle(d)
def shot(d, name): d.save_screenshot(f"{SHOTS}/{name}.png")
def click_text(d, text, tag="*", t=8):
    WebDriverWait(d, t).until(lambda x: [e for e in x.find_elements(By.XPATH, f"//{tag}[normalize-space()='{text}' or contains(normalize-space(.), '{text}') and not(.//{tag}[contains(normalize-space(.), '{text}')])]") if e.is_displayed()])
    [e for e in d.find_elements(By.XPATH, f"//{tag}[normalize-space()='{text}' or contains(normalize-space(.), '{text}') and not(.//{tag}[contains(normalize-space(.), '{text}')])]") if e.is_displayed()][0].click(); time.sleep(0.5); wait_idle(d)
def fill(d, id_, value): e = d.find_element(By.ID, id_); e.clear(); e.send_keys(value)
def login(d, email, pw):
    go(d, "/login"); fill(d, "email", email); fill(d, "password", pw); click_text(d, "Log in", "button"); time.sleep(1.2); wait_idle(d)
def logout(d):
    try: click_text(d, "Log out", "button", 3)
    except Exception: d.delete_all_cookies()
    time.sleep(0.5)
def check_page(d, label, expect=None):
    txt = body(d); bad = [b for b in BAD if b in txt]
    ok = not bad and (expect is None or expect.lower() in txt.lower())
    check(f"{label}", ok, f"bad={bad} expect={expect!r} text={txt[:160]!r}")
    shot(d, label.replace(" ", "_").replace("/", "-"))
def horizontal_scroll(d): return d.execute_script("return document.documentElement.scrollWidth > document.documentElement.clientWidth + 2")

def run(w, h, tag, scale=None):
    d = driver(w, h, scale)
    try:
        go(d, "/"); check_page(d, f"{tag} landing", "Run your dropshipping business")
        check(f"{tag} landing has no horizontal scroll", not horizontal_scroll(d))
        go(d, "/login"); check_page(d, f"{tag} login", "Welcome back")
        go(d, "/register?as=merchant"); check_page(d, f"{tag} register merchant", "Create your account")
        # storefront as a visitor
        go(d, f"/s/{slug}"); check_page(d, f"{tag} storefront", f"QA Gadgets {RUN}"); check(f"{tag} storefront products visible", "Phone Case" in body(d) and "Fast Charger" in body(d))
        check(f"{tag} storefront no horizontal scroll", not horizontal_scroll(d))
        go(d, f"/s/{slug}/p/phone-case"); check_page(d, f"{tag} product page", "Add to cart")
        # customer journey through the UI
        login(d, f"c{RUN}@qa.test", PW); check(f"{tag} customer logged in", "/account" in d.current_url or "My orders" in body(d) or "Orders" in body(d), d.current_url)
        go(d, f"/s/{slug}/p/fast-charger"); click_text(d, "Add to cart", "button"); time.sleep(0.8)
        go(d, f"/s/{slug}/cart"); check_page(d, f"{tag} cart", "Fast Charger")
        click_text(d, "Checkout", "a"); wait_idle(d)
        for k, v in {"a-recipient": "Juan Dela Cruz", "a-phone": "09171234567", "a-line1": "12 Rizal St", "a-city": "Taguig", "a-province": "Metro Manila"}.items(): fill(d, k, v)
        time.sleep(0.8); check_page(d, f"{tag} checkout", "Order summary")
        click_text(d, "GCash", "label"); click_text(d, "Place order", "button"); time.sleep(1.5); wait_idle(d)
        check_page(d, f"{tag} sandbox payment", "TEST MODE"); click_text(d, "Simulate successful payment", "button"); time.sleep(1.5); wait_idle(d)
        check_page(d, f"{tag} customer order", "Test payment successful")
        check(f"{tag} order shows payment paid", "paid" in body(d).lower())
        go(d, "/account/orders"); check_page(d, f"{tag} customer orders list", "ORD-")
        go(d, "/account/addresses"); check_page(d, f"{tag} customer addresses", "Delivery addresses")
        logout(d)
        # merchant
        login(d, f"m{RUN}@qa.test", PW); wait_idle(d)
        check_page(d, f"{tag} merchant dashboard", "Sales today")
        for path, text in [("/app/orders", "Orders"), ("/app/products", "Phone Case"), ("/app/inventory", "Fast Charger"), ("/app/suppliers", "Mega Wholesale"), ("/app/purchasing", "Purchasing"), ("/app/pos", "Point of sale"), ("/app/warehouse", "Warehouse"), ("/app/crm", "Customers"), ("/app/accounting", "Accounting"), ("/app/reports", "Reports"), ("/app/staff", "Staff"), ("/app/settings", "Settings"), ("/app/audit", "Audit"), ("/app/payments", "Payments"), ("/app/shipments", "Shipments"), ("/app/refunds", "Refunds")]:
            go(d, path); check_page(d, f"{tag} merchant{path.replace('/', '_')}", text)
        go(d, "/app/orders"); click_text(d, "ORD-", "span"); wait_idle(d); check_page(d, f"{tag} merchant order detail", "Items")
        check(f"{tag} order detail has no horizontal scroll", not horizontal_scroll(d) or w > 700)
        go(d, "/app/products"); click_text(d, "Add product", "button"); time.sleep(0.6); shot(d, f"{tag}_new_product_dialog"); d.find_element(By.TAG_NAME, "body").send_keys("\ue00c"); time.sleep(0.3)
        logout(d)
        # supplier
        login(d, f"s{RUN}@qa.test", PW); check_page(d, f"{tag} supplier dashboard", "Dashboard")
        for path, text in [("/supplier/purchase-orders", "Purchase orders"), ("/supplier/catalogue", "Product catalogue"), ("/supplier/payouts", "Payouts"), ("/supplier/profile", "Supplier profile")]:
            go(d, path); check_page(d, f"{tag} supplier{path.replace('/', '_')}", text)
        logout(d)
        login(d, ADMIN_EMAIL, ADMIN_PW); check_page(d, f"{tag} admin overview", "Platform overview")
        for path, text in [("/admin/merchants", "Merchants"), ("/admin/subscriptions", "Subscriptions"), ("/admin/audit", "Audit trail"), ("/admin/settings", "Platform settings")]:
            go(d, path); check_page(d, f"{tag} admin{path.replace('/', '_')}", text)
    finally:
        d.quit()

run(1366, 850, "desktop"); run(500, 900, "phone", 1.35)
passed = sum(1 for _, ok in results if ok); print(f"\n{passed}/{len(results)} browser checks passed"); sys.exit(0 if passed == len(results) else 1)
