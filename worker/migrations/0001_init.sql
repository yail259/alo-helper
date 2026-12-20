-- Alo's tables. Times are Unix seconds (with fractions); days are YYYY-MM-DD in UTC.
CREATE TABLE families (
    id INTEGER PRIMARY KEY, name TEXT NOT NULL, created REAL NOT NULL);
CREATE TABLE helpers (
    id INTEGER PRIMARY KEY, email TEXT UNIQUE NOT NULL, name TEXT NOT NULL DEFAULT '', created REAL NOT NULL);
CREATE TABLE memberships (
    family_id INTEGER NOT NULL, helper_id INTEGER NOT NULL, role TEXT NOT NULL,
    PRIMARY KEY (family_id, helper_id));
CREATE TABLE invites (
    family_id INTEGER NOT NULL, email TEXT NOT NULL, invited_by INTEGER, created REAL NOT NULL,
    PRIMARY KEY (family_id, email));
CREATE TABLE login_links (
    token_hash TEXT PRIMARY KEY, email TEXT NOT NULL, expires REAL NOT NULL);
CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY, helper_id INTEGER NOT NULL, expires REAL NOT NULL);
CREATE TABLE devices (
    id INTEGER PRIMARY KEY, family_id INTEGER, token_hash TEXT UNIQUE NOT NULL,
    status TEXT NOT NULL,                      -- pending | active | revoked
    match_code TEXT, code_expires REAL,
    computer_name TEXT, person_name TEXT NOT NULL DEFAULT 'Grandma',
    rustdesk_id TEXT, rustdesk_password_enc TEXT,
    daily_cap_usd REAL NOT NULL DEFAULT 3.0, settings TEXT NOT NULL DEFAULT '{}',
    created REAL NOT NULL, last_seen REAL);
CREATE TABLE usage (
    device_id INTEGER, day TEXT, model TEXT, requests INTEGER, input_tokens INTEGER,
    output_tokens INTEGER, cost_usd REAL, PRIMARY KEY (device_id, day, model));
CREATE TABLE events (
    id INTEGER PRIMARY KEY, family_id INTEGER NOT NULL, device_id INTEGER, kind TEXT NOT NULL,
    title TEXT NOT NULL, message TEXT NOT NULL DEFAULT '', urgent INTEGER NOT NULL DEFAULT 0,
    created REAL NOT NULL);
CREATE INDEX events_family ON events (family_id, id);
CREATE TABLE event_reads (
    helper_id INTEGER NOT NULL, family_id INTEGER NOT NULL, last_read_id INTEGER NOT NULL,
    PRIMARY KEY (helper_id, family_id));
CREATE TABLE push_subs (
    endpoint TEXT PRIMARY KEY, helper_id INTEGER NOT NULL, p256dh TEXT NOT NULL, auth TEXT NOT NULL,
    created REAL NOT NULL);
CREATE TABLE waitlist (
    email TEXT PRIMARY KEY, who TEXT NOT NULL, computer TEXT NOT NULL, note TEXT NOT NULL, created REAL NOT NULL);
CREATE TABLE rate (
    key TEXT NOT NULL, time REAL NOT NULL);
CREATE INDEX rate_key ON rate (key, time);
