-- Access audit: daily aggregated per-client visited domains / hosts.
CREATE TABLE IF NOT EXISTS audit_domain_daily (
    day TEXT NOT NULL,
    email TEXT NOT NULL,
    host TEXT NOT NULL,
    root_domain TEXT NOT NULL,
    is_ip INTEGER NOT NULL DEFAULT 0,
    hits INTEGER NOT NULL DEFAULT 0,
    last_seen INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, email, host)
);

CREATE INDEX IF NOT EXISTS idx_audit_domain_daily_email_day
    ON audit_domain_daily(email, day);

CREATE INDEX IF NOT EXISTS idx_audit_domain_daily_host_day
    ON audit_domain_daily(host, day);

CREATE INDEX IF NOT EXISTS idx_audit_domain_daily_root_day
    ON audit_domain_daily(root_domain, day);

CREATE INDEX IF NOT EXISTS idx_audit_domain_daily_last_seen
    ON audit_domain_daily(last_seen);
