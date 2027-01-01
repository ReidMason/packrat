CREATE TABLE access_tokens (
    id BIGSERIAL PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    token_hash BYTEA NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    permissions TEXT[] NOT NULL
        CHECK (permissions <@ ARRAY['assets.read', 'assets.write']),
    created TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    revoked TIMESTAMPTZ
);

CREATE INDEX access_tokens_user_id_idx ON access_tokens (user_id);
