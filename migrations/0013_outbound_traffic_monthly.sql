CREATE TABLE outbound_traffic_monthly (
    tag        TEXT    NOT NULL,
    month      TEXT    NOT NULL,
    up         INTEGER NOT NULL DEFAULT 0,
    down       INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (tag, month)
);
