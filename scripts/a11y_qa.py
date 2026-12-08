#!/usr/bin/env python3
"""Runs axe-core (WCAG 2.0/2.1 A and AA rules) on the main pages of every role in headless Firefox.
Needs the same setup as browser_qa.py plus `npm install` in frontend/ (axe-core)."""
import os, sys, json
sys.argv = [sys.argv[0]]
__file__ = os.path.join(os.path.dirname(os.path.abspath(sys.argv[0] if sys.argv[0] else ".")), "a11y_qa.py") if "__file__" not in globals() else __file__
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "browser_qa.py")).read().split("def run(")[0]
exec(src)
AXE = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "frontend", "node_modules", "axe-core", "axe.min.js")).read()

def audit(d, label):
    d.execute_script(AXE)
    res = d.execute_async_script("const done = arguments[arguments.length - 1]; axe.run(document, { runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'] } }).then(r => done(r.violations.map(v => ({ id: v.id, impact: v.impact, help: v.help, n: v.nodes.length, sample: v.nodes[0].target.join(' ') + ' :: ' + (v.nodes[0].html || '').slice(0, 110) })))).catch(e => done([{ id: 'axe-error', impact: 'n/a', help: String(e), n: 0, sample: '' }]));")
    ok = len(res) == 0
    check(f"a11y {label}", ok, "; ".join(f"{v['id']}({v['impact']}) x{v['n']} {v['sample']}" for v in res))
    return res

d = driver(1366, 850)
try:
    for path in ["/", "/login", "/register", f"/s/{slug}", f"/s/{slug}/p/phone-case"]:
        go(d, path); audit(d, f"public {path}")
    login(d, f"c{RUN}@qa.test", PW)
    for path in [f"/s/{slug}/cart", "/account/orders", "/account/addresses", "/security"]:
        go(d, path); audit(d, f"customer {path}")
    logout(d); login(d, f"m{RUN}@qa.test", PW)
    for path in ["/app", "/app/orders", "/app/products", "/app/inventory", "/app/pos", "/app/warehouse", "/app/crm", "/app/accounting", "/app/reports", "/app/staff", "/app/settings", "/app/audit"]:
        go(d, path); audit(d, f"merchant {path}")
    go(d, "/app/products"); click_text(d, "Add product", "button"); time.sleep(0.6); audit(d, "merchant product dialog")
    d.find_element(By.TAG_NAME, "body").send_keys("\ue00c"); logout(d)
    login(d, f"s{RUN}@qa.test", PW)
    for path in ["/supplier", "/supplier/purchase-orders", "/supplier/catalogue", "/supplier/profile"]:
        go(d, path); audit(d, f"supplier {path}")
    logout(d); login(d, ADMIN_EMAIL, ADMIN_PW)
    for path in ["/admin", "/admin/merchants", "/admin/settings"]:
        go(d, path); audit(d, f"admin {path}")
finally:
    d.quit()
passed = sum(1 for _, ok in results if ok); print(f"\n{passed}/{len(results)} accessibility audits clean"); sys.exit(0 if passed == len(results) else 1)
