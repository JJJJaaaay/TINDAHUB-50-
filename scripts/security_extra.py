#!/usr/bin/env python3
"""MFA, session expiry and rate limiting checks.
Run the API with REQUIRE_ADMIN_MFA=true and LOGIN_RATE_PER_MIN=12, e.g.:
  EXTRA_ENV="LOGIN_RATE_PER_MIN=12 REQUIRE_ADMIN_MFA=true" /home/claude/dev.sh python3 scripts/security_extra.py"""
import base64, hashlib, hmac, os, struct, subprocess, sys, time
sys.argv = [sys.argv[0]]
exec(open(os.path.join(os.path.dirname(__file__), "e2e.py")).read().split("def main():")[0])

def totp(secret, offset=0):
    key = base64.b32decode(secret + "=" * (-len(secret) % 8))
    step = int(time.time() // 30) + offset
    h = hmac.new(key, struct.pack(">Q", step), hashlib.sha1).digest()
    o = h[19] & 0xF
    return f"{(struct.unpack('>I', h[o:o + 4])[0] & 0x7FFFFFFF) % 1000000:06d}"

def psql(sql):
    env = dict(os.environ, PATH="/home/claude/tools/mamba/envs/dev/bin:" + os.environ["PATH"])
    return subprocess.run(["psql", "-h", "/tmp", "-U", "postgres", "-d", "tindahub", "-Atc", sql], capture_output=True, text=True, env=env).stdout.strip()

PW = ADMIN_PW
a = C()
c, me = a.login(ADMIN_EMAIL, PW); check("admin login succeeds", c == 200)
check("admin must enroll in two-factor", me["mfa_enrollment_required"] is True, me)
c, j = a.req("GET", "/admin/dashboard"); check("admin API blocked until MFA is enabled", c == 403 and "mfa" in str(j).lower(), j)
c, j = a.req("POST", "/auth/mfa/setup", {}); check("MFA setup returns a secret", c == 200 and "secret" in j, j); secret = j["secret"]
c, j = a.req("POST", "/auth/mfa/enable", {"code": "000000" if totp(secret) != "000000" else "000001"}); check("enrollment rejects a wrong code", c == 422, j)
c, j = a.req("POST", "/auth/mfa/enable", {"code": totp(secret)}); check("enrollment with a valid code", c == 200 and len(j["recovery_codes"]) == 8, j); recovery = j["recovery_codes"]
a.csrf = a.req("GET", "/auth/me")[1]["csrf_token"]
c, j = a.req("GET", "/admin/dashboard"); check("admin API works after enrollment", c == 200, j)
b = C(); c, j = b.login(ADMIN_EMAIL, PW)
check("new login requires the second factor", c == 200 and j["mfa_required"] is True, j)
c, j = b.req("GET", "/admin/dashboard"); check("session without second factor cannot use the API", c == 403, j)
c, j = b.req("POST", "/auth/mfa/verify", {"code": "123456"}); check("wrong second-factor code rejected", c == 403, j)
used = totp(secret, 1)
c, j = b.req("POST", "/auth/mfa/verify", {"code": used}); check("valid TOTP code accepted", c == 200 and j["mfa_required"] is False, j)
b.csrf = j["csrf_token"]
c, j = b.req("GET", "/admin/dashboard"); check("API works after verification", c == 200, j)
d = C(); d.login(ADMIN_EMAIL, PW)
c, j = d.req("POST", "/auth/mfa/verify", {"code": used}); check("the same TOTP code cannot be replayed", c == 403, j)
e = C(); e.login(ADMIN_EMAIL, PW)
c, j = e.req("POST", "/auth/mfa/verify", {"code": recovery[0]}); check("recovery code works once", c == 200, j)
f = C(); f.login(ADMIN_EMAIL, PW)
c, j = f.req("POST", "/auth/mfa/verify", {"code": recovery[0]}); check("recovery code cannot be reused", c == 403, j)
c, j = b.req("POST", "/auth/mfa/disable", {"password": PW, "code": totp(secret)}); check("administrators cannot disable MFA", c == 403, j)

# session handling
old_cookie = [ck.value for ck in b.cj if "sid" in ck.name][0]
psql(f"UPDATE sessions SET expires_at = now() - interval '1 minute' WHERE user_id = (SELECT id FROM users WHERE email = '{ADMIN_EMAIL}')")
c, j = b.req("GET", "/auth/me"); check("expired session rejected", c == 401, j)
g = C(); c, _ = g.login(ADMIN_EMAIL, PW); g.req("POST", "/auth/mfa/verify", {"code": totp(secret, 1)})
psql(f"UPDATE sessions SET last_seen_at = now() - interval '3 hours' WHERE user_id = (SELECT id FROM users WHERE email = '{ADMIN_EMAIL}')")
c, j = g.req("GET", "/auth/me"); check("idle session rejected", c == 401, j)
h = C(); h.login(ADMIN_EMAIL, PW)
psql(f"UPDATE sessions SET rotated_at = now() - interval '20 minutes' WHERE user_id = (SELECT id FROM users WHERE email = '{ADMIN_EMAIL}') AND revoked_at IS NULL AND expires_at > now()")
before = [ck.value for ck in h.cj if "sid" in ck.name][0]
h.req("GET", "/auth/me")
after = [ck.value for ck in h.cj if "sid" in ck.name][0]
check("session identifier is rotated periodically", before != after)
fixed = C(); fixed.login(ADMIN_EMAIL, PW); first = [ck.value for ck in fixed.cj if "sid" in ck.name][0]
fixed.login(ADMIN_EMAIL, PW); second = [ck.value for ck in fixed.cj if "sid" in ck.name][0]
check("login issues a fresh session id (no fixation)", first != second)
cookies = subprocess.run(["curl", "-s", "-D", "-", "-o", "/dev/null", "-X", "POST", "-H", "content-type: application/json", "-d", '{"email":"x@y.zz","password":"nopenopenope"}', "http://127.0.0.1:8080/api/v1/auth/login"], capture_output=True, text=True).stdout.lower()
check("security headers present", all(h in cookies for h in ("x-content-type-options: nosniff", "x-frame-options: deny", "content-security-policy", "referrer-policy")), cookies[:300])
c2 = subprocess.run(["curl", "-s", "-D", "-", "-o", "/dev/null", "-X", "POST", "-H", "content-type: application/json", "-d", f'{{"email":"{ADMIN_EMAIL}","password":"{PW}"}}', "http://127.0.0.1:8080/api/v1/auth/login"], capture_output=True, text=True).stdout.lower()
check("session cookie is HttpOnly and SameSite", "set-cookie:" in c2 and "httponly" in c2 and "samesite=lax" in c2, c2[:400])
# rate limiting (limit set to 12 per minute for this run)
rl = C(); codes = [rl.req("POST", "/auth/login", {"email": f"nobody{i}@x.test", "password": "whatever12345"})[0] for i in range(60)]
check("login rate limit returns 429 after the limit", 429 in codes, codes)
passed = sum(1 for _, ok in results if ok); print(f"\n{passed}/{len(results)} checks passed"); sys.exit(0 if passed == len(results) else 1)
