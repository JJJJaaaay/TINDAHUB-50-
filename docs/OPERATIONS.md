# Operations: backup and restore

**Create a backup:** Platform administrator > Platform settings > Create backup now. Needs `BACKUP_DATABASE_URL` (an owner-level connection, because row-level security would otherwise hide rows from the dump) and `pg_dump` installed. Files are written to `BACKUP_DIR` and listed in the page.

**Restore** is deliberately a command-line operation, not a button:
```bash
createdb -U postgres tindahub_restore
pg_restore --no-owner --role=tindahub_owner -U postgres -d tindahub_restore backups/tindahub-YYYYMMDD-HHMMSS.dump
# verify, then point DATABASE_URL at it (or rename databases) while the API is stopped
```
Copy backups off the server. Uploaded images live in `UPLOAD_DIR` and are not part of the database dump.
