#!/usr/bin/env python3
"""Feature flows driven through the real UI in headless Firefox: registration and approval, product creation, POS, the full dropship order
(customer -> merchant -> supplier -> customer tracking), password change, staff password reset."""
import os, sys, time, traceback
sys.argv = [sys.argv[0]]
__file__ = os.path.abspath(globals().get("__file__", "scripts/browser_flows.py"))
src = open(os.path.join(os.path.dirname(__file__), "browser_qa.py")).read().split("def run(")[0]
exec(src)
from selenium.webdriver.support.ui import Select as Sel

def step(d, name, fn):
    try:
        fn(); check(name, True)
    except Exception as e:
        check(name, False, f"{type(e).__name__}: {str(e)[:200]} | {body(d)[:200]!r}"); shot(d, "FAIL_" + name.replace(" ", "_")[:40])

def wait_text(d, text, t=10):
    WebDriverWait(d, t).until(lambda x: text.lower() in body(x).lower())

d = driver(1366, 850)
try:
    # 1. register a new business through the form, administrator approves it in the UI
    new_slug = f"ui-{RUN}"
    def reg():
        go(d, "/register?as=merchant")
        fill(d, "business_name", f"UI Shop {RUN}"); fill(d, "slug", new_slug); fill(d, "full_name", "Ui Owner"); fill(d, "email", f"ui{RUN}@qa.test"); fill(d, "password", PW)
        click_text(d, "Create account", "button"); wait_text(d, "You're registered")
    step(d, "register a business through the form", reg)
    def pending():
        login(d, f"ui{RUN}@qa.test", PW); go(d, "/app"); wait_text(d, "pending"); logout(d)
    step(d, "new business sees a pending notice", pending)
    def approve():
        login(d, ADMIN_EMAIL, ADMIN_PW); go(d, "/admin/merchants"); wait_text(d, f"UI Shop {RUN}")
        row = d.find_element(By.XPATH, f"//tr[contains(., 'UI Shop {RUN}')]"); [b for b in row.find_elements(By.TAG_NAME, "button") if b.text.strip() == "Approve"][0].click(); time.sleep(1.2)
        wait_text(d, "active"); logout(d)
    step(d, "administrator approves the business in the UI", approve)

    # 2. merchant creates a product through the form and sees it in the list
    def product():
        login(d, f"m{RUN}@qa.test", PW); go(d, "/app/products"); click_text(d, "Add product", "button")
        fill(d, "name", "UI Created Mug"); fill(d, "slug", "ui-created-mug"); Sel(d.find_element(By.ID, "status")).select_by_value("active")
        click_text(d, "Save", "button"); wait_text(d, "Product created"); time.sleep(0.8); wait_text(d, "UI Created Mug")
    step(d, "merchant creates a product through the form", product)
    def variant():
        click_text(d, "UI Created Mug", "a"); wait_idle(d); click_text(d, "Add variant", "button")
        fill(d, "sku", f"MUG-{RUN}"); fill(d, "selling_price", "250"); fill(d, "cost_price", "120"); click_text(d, "Save", "button"); wait_text(d, f"MUG-{RUN}")
    step(d, "merchant adds a variant with price and cost", variant)
    def invalid():
        go(d, "/app/products"); click_text(d, "Add product", "button"); click_text(d, "Save", "button"); wait_text(d, "required")
    step(d, "empty product form shows validation messages", invalid)
    d.get(ORIGIN + "/app")

    # 3. point of sale through the UI
    def pos():
        go(d, "/app/pos"); d.find_element(By.CSS_SELECTOR, "[aria-label='Search products']").send_keys("Fast"); time.sleep(1.2)
        click_text(d, "Fast Charger", "button"); fill(d, "pt", "1000"); click_text(d, "Charge ₱", "button"); wait_text(d, "Sale complete"); wait_text(d, "Change")
        click_text(d, "New sale", "button")
    step(d, "cash sale at the point of sale shows change", pos)
    def stock():
        go(d, "/app/inventory"); wait_text(d, "Fast Charger"); row = d.find_element(By.XPATH, "//tr[contains(., 'Fast Charger')]"); assert "24" in row.text, row.text
    step(d, "point of sale reduced stock from 25 to 24", stock)
    logout(d)

    # 4. full dropship order through the UI
    def order():
        login(d, f"c{RUN}@qa.test", PW); go(d, f"/s/{slug}/p/phone-case"); click_text(d, "Add to cart", "button"); time.sleep(0.8)
        go(d, f"/s/{slug}/checkout"); wait_text(d, "Order summary")
        for k, v in {"a-recipient": "Juan Dela Cruz", "a-phone": "09171234567", "a-line1": "12 Rizal St", "a-city": "Taguig", "a-province": "Metro Manila"}.items():
            if d.find_elements(By.ID, k): fill(d, k, v)
        click_text(d, "Cash on delivery", "label"); click_text(d, "Place order", "button"); wait_text(d, "Thank you")
    step(d, "customer places a cash-on-delivery order", order)
    logout(d)
    def confirm():
        login(d, f"m{RUN}@qa.test", PW); go(d, "/app/orders?status=pending"); click_text(d, "ORD-", "span"); wait_idle(d)
        click_text(d, "Confirm order", "button"); wait_text(d, "Send to suppliers"); click_text(d, "Send to suppliers", "button"); wait_text(d, "PO-")
    step(d, "merchant confirms the order and sends it to the supplier", confirm)
    logout(d)
    def supplier():
        login(d, f"s{RUN}@qa.test", PW); go(d, "/supplier/purchase-orders"); click_text(d, "PO-", "span"); wait_idle(d)
        click_text(d, "Accept order", "button"); wait_text(d, "Mark shipped"); click_text(d, "Mark shipped", "button")
        fill(d, "sc", "J&T Express"); fill(d, "st", f"JT{RUN}"); click_text(d, "Confirm shipment", "button"); wait_text(d, "shipped")
    step(d, "supplier accepts and ships with a tracking number", supplier)
    logout(d)
    def tracking():
        login(d, f"c{RUN}@qa.test", PW); go(d, "/account/orders"); click_text(d, "ORD-", "span"); wait_idle(d); wait_text(d, f"JT{RUN}")
        assert "Shipped" in body(d) or "shipped" in body(d).lower()
    step(d, "customer sees the tracking number and shipped status", tracking)
    shot(d, "flow_customer_tracking")
    logout(d)
    def payable():
        login(d, f"m{RUN}@qa.test", PW); go(d, "/app/accounting"); click_text(d, "Payables", "button"); wait_text(d, "Mega Wholesale")
        assert "300" in body(d), body(d)[:300]
    step(d, "supplier payable (300) appears in accounting", payable)

    # 5. security page: change password through the UI
    def pwchange():
        go(d, "/security"); wait_text(d, "Change password"); fill(d, "pw-cur", PW); fill(d, "pw-new", "BrandNewPassw0rd!"); fill(d, "pw-conf", "BrandNewPassw0rd!")
        click_text(d, "Change password", "button"); wait_text(d, "Password changed")
    step(d, "user changes password from the security page", pwchange)
    logout(d)
    step(d, "new password works for login", lambda: (login(d, f"m{RUN}@qa.test", "BrandNewPassw0rd!"), wait_text(d, "Dashboard")))
    logout(d)
    def mismatch():
        login(d, f"c{RUN}@qa.test", PW); go(d, "/security"); fill(d, "pw-cur", PW); fill(d, "pw-new", "AnotherPassw0rd!"); fill(d, "pw-conf", "different"); click_text(d, "Change password", "button"); wait_text(d, "do not match")
    step(d, "mismatched new passwords are rejected in the form", mismatch)

    # 6. keyboard reachability of the main action on the login page
    def keyboard():
        logout(d); go(d, "/login"); d.find_element(By.ID, "email").send_keys(f"c{RUN}@qa.test" + "\ue004" + PW + "\ue007"); time.sleep(1.5); wait_idle(d)
        assert "/login" not in d.current_url, d.current_url
    step(d, "login works with the keyboard only (Tab and Enter)", keyboard)
finally:
    d.quit()
passed = sum(1 for _, ok in results if ok); print(f"\n{passed}/{len(results)} UI flow checks passed"); sys.exit(0 if passed == len(results) else 1)
