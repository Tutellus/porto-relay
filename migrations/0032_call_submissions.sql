-- Keep identities after terminal status, so old signed requests remain idempotent.
-- Deploy with old emitters stopped: older binaries do not honor this admission table.
CREATE TABLE call_submissions (
    bundle_id BYTEA PRIMARY KEY CHECK (octet_length(bundle_id) = 32),
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint) = 32),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
