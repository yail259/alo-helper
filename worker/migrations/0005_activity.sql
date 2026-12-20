-- Daily activity, for retention. One row per (who, day, kind); n counts how often that day.
-- who: 'd:<device id>' (a PC) or 'h:<helper id>' (a family member).
-- kind: 'on'   the PC was running Alo and talked to the server that day
--       'ask'  she asked Alo something (one per question)
--       'open' a family member used the family app
-- Days are YYYY-MM-DD in UTC like everywhere else. Counts only: no questions, answers or pages.
CREATE TABLE activity (
    who TEXT NOT NULL, day TEXT NOT NULL, kind TEXT NOT NULL, n INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (who, day, kind));
CREATE INDEX activity_day ON activity (day);

-- Backfill from what was already kept: every question in the family feed...
INSERT OR IGNORE INTO activity (who, day, kind, n)
    SELECT 'd:' || device_id, strftime('%Y-%m-%d', created, 'unixepoch'), 'ask', COUNT(*)
    FROM events WHERE kind = 'question' AND device_id IS NOT NULL GROUP BY device_id, 2;
-- ...every day a PC used the AI (the scam check runs whenever Alo is on)...
INSERT OR IGNORE INTO activity (who, day, kind, n)
    SELECT 'd:' || device_id, day, 'on', 1 FROM usage WHERE device_id IS NOT NULL GROUP BY device_id, day;
-- ...days she asked something were days Alo was on...
INSERT OR IGNORE INTO activity (who, day, kind, n)
    SELECT who, day, 'on', 1 FROM activity WHERE kind = 'ask';
-- ...and the last day each family PC was seen.
INSERT OR IGNORE INTO activity (who, day, kind, n)
    SELECT 'd:' || id, strftime('%Y-%m-%d', last_seen, 'unixepoch'), 'on', 1
    FROM devices WHERE last_seen IS NOT NULL AND family_id IS NOT NULL;
