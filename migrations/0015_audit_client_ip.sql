-- Track client source IPs in access audit.
ALTER TABLE audit_domain_daily ADD COLUMN last_client_ip TEXT NOT NULL DEFAULT '';

CREATE TABLE IF NOT EXISTS audit_client_ip_daily (
    day TEXT NOT NULL,
    email TEXT NOT NULL,
    client_ip TEXT NOT NULL,
    hits INTEGER NOT NULL DEFAULT 0,
    last_seen INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, email, client_ip)
);

CREATE INDEX IF NOT EXISTS idx_audit_client_ip_daily_email_day
    ON audit_client_ip_daily(email, day);
