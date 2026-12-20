-- The latest report of each kind a PC sent: its self-test results, and the microphones and speakers
-- it can see (so the family app can offer them in settings). Data is JSON; at is when it arrived.
CREATE TABLE device_reports (
    device_id INTEGER NOT NULL, kind TEXT NOT NULL, data TEXT NOT NULL, at REAL NOT NULL,
    PRIMARY KEY (device_id, kind));
