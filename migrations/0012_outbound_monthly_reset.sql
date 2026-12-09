ALTER TABLE outbound_traffics ADD COLUMN reset_month TEXT NOT NULL DEFAULT '';
ALTER TABLE outbound_traffics ADD COLUMN quota_disabled INTEGER NOT NULL DEFAULT 0;
