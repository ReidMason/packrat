-- Queued like drafts. A row goes once its tags are accepted or dismissed, or if there are none.
CREATE TABLE tag_reviews (
    id BIGSERIAL PRIMARY KEY,
    tenant_id BIGINT NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    asset_id BIGINT NOT NULL UNIQUE REFERENCES assets (id) ON DELETE CASCADE,
    state TEXT NOT NULL DEFAULT 'waiting'
        CHECK (state IN ('waiting', 'processing', 'ready', 'failed')),
    attempts INT NOT NULL DEFAULT 0,
    next_attempt TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    model_problem TEXT CHECK (model_problem IN ('unreachable', 'refused')),
    tags TEXT[] NOT NULL DEFAULT '{}'
);

CREATE INDEX tag_reviews_tenant_id_idx ON tag_reviews (tenant_id);
CREATE INDEX tag_reviews_waiting_idx ON tag_reviews (next_attempt, id) WHERE state = 'waiting';
