#!/bin/bash
# Runs every automated test against a local development setup.
# Needs: PostgreSQL running, roles tindahub_owner/tindahub_app, databases tindahub and tindahub_test, a built backend (cargo build).
set -u
cd "$(dirname "$0")/.."
PSQL="${PSQL:-psql -h localhost -U postgres}"
echo "== Rust unit and database tests"; (cd backend && cargo test 2>&1 | grep -E "^test result|FAILED|panicked") || exit 1
reset_admin() { $PSQL -d tindahub -qc "UPDATE users SET mfa_enabled=false, mfa_secret=NULL, mfa_last_step=NULL, failed_logins=0, locked_until=NULL WHERE role='platform_admin'; DELETE FROM mfa_recovery_codes;" >/dev/null; }
echo "== API workflow and access-control tests"; reset_admin
python3 scripts/e2e.py | grep -E "FAIL|checks passed"
echo "== MFA, session and rate-limit tests (server needs REQUIRE_ADMIN_MFA=true LOGIN_RATE_PER_MIN=40)"; reset_admin
python3 scripts/security_extra.py | grep -E "FAIL|checks passed"
reset_admin
echo "== Real-browser suites (skipped when selenium/firefox are not installed)"
if python3 -c "import selenium" 2>/dev/null && command -v firefox >/dev/null; then
  reset_admin; python3 scripts/browser_qa.py | grep -E "FAIL|passed"
  reset_admin; python3 scripts/browser_flows.py | grep -E "FAIL|passed"
  reset_admin; python3 scripts/a11y_qa.py | grep -E "FAIL|clean"
  reset_admin
else echo "selenium or firefox not found, skipped"; fi
