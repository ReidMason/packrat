-- Queued like drafts. A row is replaced by drafts once its photo is split.
CREATE TABLE group_photos (
    id BIGSERIAL PRIMARY KEY,
    tenant_id BIGINT NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    photo_id BIGINT NOT NULL REFERENCES photos (id),
    added_by BIGINT NOT NULL REFERENCES users (id),
    location_id BIGINT REFERENCES assets (id),
    created TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    state TEXT NOT NULL DEFAULT 'waiting' CHECK (state IN ('waiting', 'processing', 'failed')),
    attempts INT NOT NULL DEFAULT 0,
    next_attempt TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    model_problem TEXT CHECK (model_problem IN ('unreachable', 'refused'))
);

CREATE INDEX group_photos_tenant_id_idx ON group_photos (tenant_id);
CREATE INDEX group_photos_photo_id_idx ON group_photos (photo_id);
CREATE INDEX group_photos_waiting_idx ON group_photos (next_attempt, id) WHERE state = 'waiting';
