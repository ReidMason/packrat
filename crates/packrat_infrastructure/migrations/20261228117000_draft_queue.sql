-- The default makes drafts from before the queue ready, as nothing will process them.
ALTER TABLE drafts ADD COLUMN state TEXT NOT NULL DEFAULT 'ready';

CREATE INDEX drafts_waiting_idx ON drafts (id) WHERE state = 'waiting';

-- Holds at most one row: the draft being processed. It is separate from drafts because the model
-- may still be working after its draft is approved or discarded.
CREATE TABLE draft_claim (
    only_one BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (only_one),
    draft_id BIGINT NOT NULL,
    claimed TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
