ALTER TABLE drafts
    ADD COLUMN attempts INT NOT NULL DEFAULT 0,
    ADD COLUMN next_attempt TIMESTAMPTZ NOT NULL DEFAULT NOW();

DROP INDEX drafts_waiting_idx;
CREATE INDEX drafts_waiting_idx ON drafts (next_attempt, id) WHERE state = 'waiting';

-- The token changes whenever a claim is taken over, so the server that lost it can tell.
ALTER TABLE draft_claim ADD COLUMN token BIGINT GENERATED ALWAYS AS IDENTITY;
ALTER TABLE draft_claim RENAME COLUMN claimed TO renewed;
