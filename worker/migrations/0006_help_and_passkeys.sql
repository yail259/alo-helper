-- Remote help on demand: RustDesk is off until a family member asks and the person at the PC says yes.
-- One row per visit; its password (made on the PC for that visit) is wiped when the visit ends.
CREATE TABLE help_visits (
    id INTEGER PRIMARY KEY, device_id INTEGER NOT NULL, helper_id INTEGER NOT NULL,
    state TEXT NOT NULL,                       -- asking | open | declined | no_answer | unavailable | failed | ended
    rustdesk_id TEXT, password_enc TEXT, created REAL NOT NULL, updated REAL NOT NULL);
CREATE INDEX help_device ON help_visits (device_id, state);

-- The old permanent passwords: no longer used, so no longer kept.
UPDATE devices SET rustdesk_password_enc=NULL, rustdesk_id=NULL;

-- Passkeys: a second step (fingerprint, face or device PIN) before remote help and changes to who's in the family.
CREATE TABLE passkeys (
    id TEXT PRIMARY KEY, helper_id INTEGER NOT NULL, public_key TEXT NOT NULL, counter INTEGER NOT NULL,
    transports TEXT NOT NULL DEFAULT '[]', created REAL NOT NULL);
CREATE INDEX passkeys_helper ON passkeys (helper_id);
ALTER TABLE sessions ADD COLUMN verified_until REAL NOT NULL DEFAULT 0;
ALTER TABLE sessions ADD COLUMN challenge TEXT;
ALTER TABLE sessions ADD COLUMN challenge_expires REAL NOT NULL DEFAULT 0;
