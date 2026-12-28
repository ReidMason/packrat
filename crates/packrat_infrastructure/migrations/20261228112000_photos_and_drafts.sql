CREATE TABLE photos (
    id BIGSERIAL PRIMARY KEY,
    tenant_id BIGINT NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    media_type TEXT NOT NULL,
    bytes BYTEA NOT NULL,
    created TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX photos_tenant_id_idx ON photos (tenant_id);

-- photo_id is deliberately not unique: several drafts may share one photo later (#59).
CREATE TABLE drafts (
    id BIGSERIAL PRIMARY KEY,
    tenant_id BIGINT NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    photo_id BIGINT NOT NULL REFERENCES photos (id),
    added_by BIGINT NOT NULL REFERENCES users (id),
    created TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX drafts_tenant_id_idx ON drafts (tenant_id);
CREATE INDEX drafts_photo_id_idx ON drafts (photo_id);
