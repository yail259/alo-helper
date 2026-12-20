-- When the family was last told a PC had gone quiet, so they hear once per quiet spell.
ALTER TABLE devices ADD COLUMN offline_alerted REAL;
